//! TCP server (127.0.0.1 only by default). Line-based text protocol: each
//! line is a command (`click "Save"`) and each reply is one JSON line
//! `{"ok":true,...}` / `{"ok":false,"error":"..."}`. A client that subscribes
//! with `logs` also receives `{"log":"..."}` lines.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;

use log::LevelFilter;
use serde_json::{Value, json};

/// Request the server hands to the integration's handler (e.g. egui).
#[cfg_attr(not(rt_egui), allow(dead_code))]
pub struct Request {
    pub args: Vec<String>,
    pub resp: mpsc::Sender<Value>,
}

#[cfg_attr(not(rt_egui), allow(dead_code))]
impl Request {
    pub fn reply(&self, v: Value) {
        let _ = self.resp.send(v);
    }
}

pub type Handler = Arc<dyn Fn(Request) + Send + Sync>;

/// Extra help text provided by the integration.
pub type Help = &'static str;

/// App command, run on the connection's thread.
pub type GlobalCommand = Arc<dyn Fn(&[String]) -> Result<Value, String> + Send + Sync>;

static COMMANDS: Mutex<Vec<(String, String, GlobalCommand)>> = Mutex::new(Vec::new());
/// Help of commands registered by the integration (e.g. egui commands with access to the app).
static EXTRA_HELP: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

pub fn register_command(name: &str, help: &str, f: GlobalCommand) {
    let name = name.to_lowercase();
    let mut c = COMMANDS.lock().unwrap();
    c.retain(|(n, _, _)| *n != name);
    c.push((name, help.to_string(), f));
}

#[cfg_attr(not(rt_egui), allow(dead_code))]
pub fn register_help(name: &str, help: &str) {
    EXTRA_HELP.lock().unwrap().push((name.to_lowercase(), help.to_string()));
}

fn app_help() -> String {
    let mut l: Vec<(String, String)> =
        COMMANDS.lock().unwrap().iter().map(|(n, a, _)| (n.clone(), a.clone())).collect();
    l.extend(EXTRA_HELP.lock().unwrap().iter().cloned());
    if l.is_empty() {
        return String::new();
    }
    let mut s = String::from("\nApplication commands:\n");
    for (n, a) in l {
        s += &format!("  {n:<26} {a}\n");
    }
    s
}

static HANDLER: Mutex<Option<(Handler, Help)>> = Mutex::new(None);
static ADDRESS: OnceLock<SocketAddr> = OnceLock::new();

const GENERAL_HELP: &str = "\
General commands:
  help                       This help.
  ping                       Checks the connection.
  info                       Process, log file and address.
  logs [level|off]           Receive the log on this connection (trace|debug|info|warn|error).
  log <level> <text>         Writes a line to the app's log (test markers).
  quit                       Closes this connection.";

#[cfg_attr(not(rt_egui), allow(dead_code))]
pub fn register_handler(h: Handler, help: Help) {
    *HANDLER.lock().unwrap() = Some((h, help));
}

pub fn address() -> Option<SocketAddr> {
    ADDRESS.get().copied()
}

pub fn start() {
    let base = std::env::var("RUST_TESTING_ADDR").unwrap_or_else(|_| "127.0.0.1:7878".into());
    let Ok(base): Result<SocketAddr, _> = base.parse() else {
        log::error!(target: "rust_testing", "Invalid RUST_TESTING_ADDR: {base}");
        return;
    };
    // If the port is taken (another app in debug), try the next ones.
    let listener = (0..20u16).find_map(|i| {
        let mut d = base;
        d.set_port(base.port().saturating_add(i));
        TcpListener::bind(d).ok()
    });
    let Some(listener) = listener else {
        log::error!(target: "rust_testing", "Could not open any port starting at {base}");
        return;
    };
    let addr = listener.local_addr().unwrap_or(base);
    let _ = ADDRESS.set(addr);
    log::info!(target: "rust_testing", "Control server listening on {addr}");
    let _ = std::thread::Builder::new().name("rust-testing-server".into()).spawn(move || {
        for conn in listener.incoming() {
            match conn {
                Ok(s) => {
                    let _ = std::thread::Builder::new().name("rust-testing-conn".into()).spawn(move || serve(s));
                }
                Err(e) => log::warn!(target: "rust_testing", "Error accepting a connection: {e}"),
            }
        }
    });
}

fn send(out: &Arc<Mutex<TcpStream>>, v: &Value) -> bool {
    let mut s = out.lock().unwrap();
    writeln!(s, "{v}").and_then(|_| s.flush()).is_ok()
}

fn serve(stream: TcpStream) {
    let peer = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();
    log::info!(target: "rust_testing", "Client connected: {peer}");
    let Ok(input) = stream.try_clone() else { return };
    let out = Arc::new(Mutex::new(stream));
    let mut subscription: Option<u64> = None;

    for line in BufReader::new(input).lines() {
        let Ok(line) = line else { break };
        let line = line.trim().to_string();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        log::info!(target: "ctl.command", "<- {line}");
        let args = split_args(&line);
        let cmd = args.first().map(|s| s.to_lowercase()).unwrap_or_default();
        let reply = match cmd.as_str() {
            "help" => {
                let extra = HANDLER.lock().unwrap().as_ref().map(|(_, a)| *a).unwrap_or("");
                json!({"ok": true, "help": format!("{GENERAL_HELP}\n{extra}{}", app_help())})
            }
            "ping" => json!({"ok": true, "pong": true}),
            "info" => json!({
                "ok": true,
                "pid": std::process::id(),
                "exe": std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default(),
                "address": address().map(|d| d.to_string()),
                "log_file": crate::logger::logger().and_then(|r| r.path.as_ref()).map(|p| p.display().to_string()),
                "integration": HANDLER.lock().unwrap().is_some(),
            }),
            "quit" | "exit" => {
                send(&out, &json!({"ok": true, "bye": true}));
                break;
            }
            "log" => {
                let level = args.get(1).and_then(|n| n.parse::<log::Level>().ok()).unwrap_or(log::Level::Info);
                let text = args.get(2..).map(|a| a.join(" ")).unwrap_or_default();
                log::log!(target: "ctl.mark", level, "{text}");
                json!({"ok": true})
            }
            "logs" => {
                let arg = args.get(1).map(|s| s.to_lowercase()).unwrap_or_else(|| "debug".into());
                if let (Some(id), Some(r)) = (subscription.take(), crate::logger::logger()) {
                    r.unsubscribe(id);
                }
                if arg == "off" {
                    json!({"ok": true, "logs": "off"})
                } else if let (Ok(level), Some(r)) = (arg.parse::<LevelFilter>(), crate::logger::logger()) {
                    let (id, rx) = r.subscribe(level);
                    subscription = Some(id);
                    let out2 = out.clone();
                    let _ = std::thread::Builder::new().name("rust-testing-logs".into()).spawn(move || {
                        for l in rx {
                            if !send(&out2, &json!({ "log": l })) {
                                break;
                            }
                        }
                    });
                    json!({"ok": true, "logs": level.to_string()})
                } else {
                    json!({"ok": false, "error": format!("invalid level: {arg}")})
                }
            }
            _ if COMMANDS.lock().unwrap().iter().any(|(n, _, _)| *n == cmd) => {
                let f = COMMANDS.lock().unwrap().iter().find(|(n, _, _)| *n == cmd).map(|(_, _, f)| f.clone()).unwrap();
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&args[1..]))) {
                    Ok(Ok(v)) => json!({"ok": true, "result": v}),
                    Ok(Err(e)) => json!({"ok": false, "error": e}),
                    Err(_) => json!({"ok": false, "error": format!("command '{cmd}' panicked")}),
                }
            }
            _ => {
                let handler = wait_handler();
                match handler {
                    None => json!({"ok": false, "error": format!("unknown command: {cmd} (no UI integration registered)")}),
                    Some(h) => {
                        // `wait ms=…` may last longer than the general margin.
                        let ms = args.iter().find_map(|a| a.strip_prefix("ms=")?.parse::<u64>().ok()).unwrap_or(0);
                        let (tx, rx) = mpsc::channel();
                        h(Request { args, resp: tx });
                        rx.recv_timeout(Duration::from_secs(120) + Duration::from_millis(ms))
                            .unwrap_or_else(|_| json!({"ok": false, "error": "no response from the application (window blocked or closed?)"}))
                    }
                }
            }
        };
        let ok = reply.get("ok").and_then(Value::as_bool).unwrap_or(false);
        if ok {
            log::debug!(target: "ctl.command", "-> {reply}");
        } else {
            log::warn!(target: "ctl.command", "-> {reply}");
        }
        if !send(&out, &reply) {
            break;
        }
    }
    if let (Some(id), Some(r)) = (subscription, crate::logger::logger()) {
        r.unsubscribe(id);
    }
    log::info!(target: "rust_testing", "Client disconnected: {peer}");
}

/// The UI integration's handler. With an eframe feature, the app may open
/// the port (`init()`) before its window exists: wait for the window a while.
fn wait_handler() -> Option<Handler> {
    let deadline = std::time::Instant::now() + Duration::from_secs(if cfg!(rt_egui) { 30 } else { 0 });
    loop {
        if let Some((h, _)) = HANDLER.lock().unwrap().as_ref() {
            return Some(h.clone());
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Splits a line into arguments, honouring double quotes and `\"`.
pub fn split_args(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut any = false;
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' if in_quotes && matches!(it.peek(), Some('"') | Some('\\')) => {
                current.push(it.next().unwrap());
            }
            '"' => {
                in_quotes = !in_quotes;
                any = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if any || !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                    any = false;
                }
            }
            c => current.push(c),
        }
    }
    if any || !current.is_empty() {
        args.push(current);
    }
    args
}
