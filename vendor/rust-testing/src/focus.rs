//! Keeps a test run from stealing the keyboard focus (Windows).
//!
//! With `RUST_TESTING_BACKGROUND=1` (set by `scripts/start-app.ps1`), the window
//! that had the focus when the app started gets it back whenever a window of
//! this process takes it during the first seconds. Tests do not need the focus:
//! input is injected inside the app.

use std::time::{Duration, Instant};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, IsWindow, SetForegroundWindow,
};

/// How long after start a stolen focus is given back.
const WATCH: Duration = Duration::from_secs(20);

fn owner(hwnd: isize) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd as _, &mut pid) };
    pid
}

pub fn guard() {
    if !std::env::var("RUST_TESTING_BACKGROUND").is_ok_and(|v| v != "0" && !v.is_empty()) {
        return;
    }
    let me = std::process::id();
    let previous = unsafe { GetForegroundWindow() } as isize;
    if previous == 0 || owner(previous) == me {
        return;
    }
    log::info!(target: "rust_testing", "Background mode: the focus stays on the window that had it");
    let _ = std::thread::Builder::new().name("rust-testing-focus".into()).spawn(move || {
        let end = Instant::now() + WATCH;
        while Instant::now() < end {
            let fg = unsafe { GetForegroundWindow() } as isize;
            if fg != 0 && fg != previous && owner(fg) == me {
                if unsafe { IsWindow(previous as _) } == 0 {
                    return;
                }
                // Allowed: this process is the foreground one right now.
                let ok = unsafe { SetForegroundWindow(previous as _) } != 0;
                log::debug!(target: "ui.window", "Focus given back to the previous window ({})", if ok { "ok" } else { "refused" });
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    });
}
