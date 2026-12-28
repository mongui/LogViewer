//! Global logger: file + subscribed TCP clients + optional echo to the console.
//! Captures everything that goes through the `log` facade (from the app and
//! from its dependencies: eframe, winit, glow, wgpu...) and panics.

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};

use log::{Level, LevelFilter, Log, Metadata, Record};

struct Filter {
    default: LevelFilter,
    rules: Vec<(String, LevelFilter)>,
}

impl Filter {
    fn parse(text: &str) -> Self {
        let mut f = Filter { default: LevelFilter::Debug, rules: Vec::new() };
        for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            match part.split_once('=') {
                Some((t, n)) => {
                    if let Ok(n) = n.trim().parse() {
                        f.rules.push((t.trim().to_string(), n));
                    }
                }
                None => {
                    if let Ok(n) = part.parse() {
                        f.default = n;
                    }
                }
            }
        }
        // The most specific (longest) rule wins.
        f.rules.sort_by_key(|(t, _)| std::cmp::Reverse(t.len()));
        f
    }

    fn level(&self, target: &str) -> LevelFilter {
        self.rules
            .iter()
            .find(|(t, _)| target == t || target.starts_with(&format!("{t}::")) || target.starts_with(&format!("{t}.")))
            .map_or(self.default, |(_, n)| *n)
    }

    fn max(&self) -> LevelFilter {
        self.rules.iter().map(|(_, n)| *n).fold(self.default, |a, b| a.max(b))
    }
}

/// Default: everything at `debug`, except the internal rendering/windowing
/// noise; mouse movement (`ui.input` at `trace`) stays out.
const DEFAULT_FILTER: &str = "debug,wgpu_core=warn,wgpu_hal=warn,naga=warn,glow=info,egui_glow=info,winit=info,calloop=info,sctk=info,arboard=info";

struct Listener {
    id: u64,
    level: LevelFilter,
    tx: mpsc::Sender<String>,
}

pub struct Logger {
    filter: Filter,
    file: Mutex<Option<File>>,
    pub path: Option<PathBuf>,
    listeners: Mutex<Vec<Listener>>,
    /// Echo of the log to the original console (`RUST_TESTING_CONSOLE`).
    #[cfg_attr(not(windows), allow(dead_code))]
    console: LevelFilter,
}

static LOGGER: OnceLock<&'static Logger> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub fn logger() -> Option<&'static Logger> {
    LOGGER.get().copied()
}

pub fn install() {
    let filter = Filter::parse(&std::env::var("RUST_TESTING_LOG").unwrap_or_else(|_| DEFAULT_FILTER.into()));
    let dir = std::env::var_os("RUST_TESTING_LOG_DIR").map(PathBuf::from).unwrap_or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("rust-testing-logs")))
            .unwrap_or_else(|| PathBuf::from("rust-testing-logs"))
    });
    let (file, path) = match fs::create_dir_all(&dir) {
        Ok(()) => {
            let name = format!(
                "{}-{}-{}.log",
                std::env::current_exe()
                    .ok()
                    .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
                    .unwrap_or_else(|| "app".into()),
                timestamp().replace([':', ' '], "").replace('-', "").split('.').next().unwrap_or(""),
                std::process::id()
            );
            let path = dir.join(name);
            match File::create(&path) {
                Ok(f) => (Some(f), Some(path)),
                Err(_) => (None, None),
            }
        }
        Err(_) => (None, None),
    };
    let max = filter.max();
    let logger: &'static Logger = Box::leak(Box::new(Logger {
        filter,
        file: Mutex::new(file),
        path,
        listeners: Mutex::new(Vec::new()),
        console: console_level(std::env::var("RUST_TESTING_CONSOLE").ok().as_deref()),
    }));
    if log::set_logger(logger).is_ok() {
        log::set_max_level(max);
        let _ = LOGGER.set(logger);
    } else {
        // Another logger was already installed: it cannot be replaced, but the
        // TCP listeners still get what rust-testing logs directly.
        let _ = LOGGER.set(logger);
        logger.write_direct(Level::Warn, "rust_testing", "A global logger was already installed; `log` records go to that logger.");
    }
    install_panic_hook();
    if let Some(p) = &logger.path {
        log::info!(target: "rust_testing", "Logging to {}", p.display());
    }
}

fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let trace = std::backtrace::Backtrace::force_capture();
        log::error!(
            target: "panic",
            "Panic in thread '{}': {}\n{}",
            thread.name().unwrap_or("<unnamed>"),
            info,
            trace
        );
        if let Some(l) = logger() {
            l.flush_file();
        }
        previous(info);
    }));
}

impl Logger {
    /// Subscribes a channel to records with level <= `level`.
    pub fn subscribe(&self, level: LevelFilter) -> (u64, mpsc::Receiver<String>) {
        let (tx, rx) = mpsc::channel();
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        self.listeners.lock().unwrap().push(Listener { id, level, tx });
        (id, rx)
    }

    pub fn unsubscribe(&self, id: u64) {
        self.listeners.lock().unwrap().retain(|o| o.id != id);
    }

    fn flush_file(&self) {
        if let Some(f) = self.file.lock().unwrap().as_mut() {
            let _ = f.flush();
        }
    }

    fn write_direct(&self, level: Level, target: &str, msg: &str) {
        let line = format!("{} {:<5} [{}] {}", timestamp(), level, target, msg);
        self.emit(level, target, &line);
    }

    fn emit(&self, level: Level, target: &str, line: &str) {
        if let Some(f) = self.file.lock().unwrap().as_mut() {
            let _ = writeln!(f, "{line}");
        }
        // stdout/stderr already reach the console as they are: not duplicated.
        #[cfg(windows)]
        if level <= self.console && target != "stdout" && target != "stderr" {
            crate::stdio::write_original_console(line);
        }
        #[cfg(not(windows))]
        let _ = target;
        let mut listeners = self.listeners.lock().unwrap();
        listeners.retain(|o| level > o.level || o.tx.send(line.to_string()).is_ok());
    }
}

impl Log for Logger {
    fn enabled(&self, m: &Metadata) -> bool {
        m.level() <= self.filter.level(m.target())
    }

    fn log(&self, r: &Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("?");
        let line = format!("{} {:<5} [{}] ({}) {}", timestamp(), r.level(), r.target(), name, r.args());
        self.emit(r.level(), r.target(), &line);
        if r.level() <= Level::Warn {
            self.flush_file();
        }
    }

    fn flush(&self) {
        self.flush_file();
    }
}

/// Console echo level: no variable, none; `1`/`yes`/`true`, `info`; or a level.
fn console_level(v: Option<&str>) -> LevelFilter {
    match v.map(|s| s.trim().to_lowercase()) {
        None => LevelFilter::Off,
        Some(s) if s.is_empty() || s == "0" || s == "no" || s == "false" => LevelFilter::Off,
        Some(s) if ["1", "yes", "y", "true"].contains(&s.as_str()) => LevelFilter::Info,
        Some(s) => s.parse().unwrap_or(LevelFilter::Info),
    }
}

/// Local date and time `YYYY-MM-DD HH:MM:SS.mmm`.
pub fn timestamp() -> String {
    #[cfg(windows)]
    {
        let mut t = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
        unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        )
    }
    #[cfg(not(windows))]
    {
        // UTC (no time zone dependencies).
        let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let s = d.as_secs();
        let (days, secs) = ((s / 86400) as i64, s % 86400);
        let z = days + 719468;
        let era = z.div_euclid(146097);
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}Z",
            year, month, day, secs / 3600, secs / 60 % 60, secs % 60, d.subsec_millis()
        )
    }
}
