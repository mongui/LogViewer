//! # rust-testing
//!
//! Full usage documentation lives in the repository's `docs/` folder
//! (start with `docs/README.md`).
//!
//! Remote control over TCP and full logging of an application, **in debug
//! builds only**. In release builds (`debug_assertions` off) all of this
//! library's code is compiled out: no port is opened, no logger is installed
//! and the public functions do nothing.
//!
//! Minimal use in an eframe app:
//!
//! ```ignore
//! eframe::run_native("My app", options, Box::new(|cc| {
//!     Ok(rust_testing::egui::wrap(cc, MyApp::default()))
//! }))
//! ```
//!
//! Use in any other app (logging and generic commands only):
//!
//! ```ignore
//! rust_testing::init();
//! ```
//!
//! The UI integration supports eframe 0.29 to 0.38: enable the cargo feature
//! that matches the app (`eframe-0-29` … `eframe-0-38`, default `eframe-0-30`),
//! plus `glow` when the app's eframe has its `glow` feature on.
//!
//! Environment variables (debug only):
//! - `RUST_TESTING_ADDR`: listen address (default `127.0.0.1:7878`).
//! - `RUST_TESTING_LOG`: log filter, e.g. `trace` or `debug,wgpu=warn`.
//! - `RUST_TESTING_LOG_DIR`: folder for the log files
//!   (default `rust-testing-logs` next to the executable).
//! - `RUST_TESTING_CONSOLE`: also echo the log to the app's console (`1` or a level).
//! - `RUST_TESTING=0`: disables the library even in debug builds.

/// `true` when the library is compiled in (debug), `false` in release.
pub const ENABLED: bool = cfg!(debug_assertions);

#[cfg(debug_assertions)]
mod logger;
#[cfg(debug_assertions)]
mod server;
#[cfg(all(debug_assertions, windows))]
mod stdio;
#[cfg(all(debug_assertions, windows))]
mod focus;

#[cfg(feature = "eframe-0-29")]
pub(crate) use eframe_0_29 as eframe;
#[cfg(feature = "eframe-0-30")]
pub(crate) use eframe_0_30 as eframe;
#[cfg(feature = "eframe-0-31")]
pub(crate) use eframe_0_31 as eframe;
#[cfg(feature = "eframe-0-32")]
pub(crate) use eframe_0_32 as eframe;
#[cfg(feature = "eframe-0-33")]
pub(crate) use eframe_0_33 as eframe;
#[cfg(feature = "eframe-0-34")]
pub(crate) use eframe_0_34 as eframe;
#[cfg(feature = "eframe-0-35")]
pub(crate) use eframe_0_35 as eframe;
#[cfg(feature = "eframe-0-36")]
pub(crate) use eframe_0_36 as eframe;
#[cfg(feature = "eframe-0-37")]
pub(crate) use eframe_0_37 as eframe;
#[cfg(feature = "eframe-0-38")]
pub(crate) use eframe_0_38 as eframe;

#[cfg(rt_egui)]
pub mod egui;

/// Starts logging (global logger, panics, stdout/stderr) and the TCP server.
/// Idempotent. Does nothing in release builds.
#[inline]
pub fn init() {
    #[cfg(debug_assertions)]
    imp::init();
}

/// Registers an app command, callable over TCP as `<name> arg1 arg2...`.
/// It runs on the connection's thread, so shared state must live in
/// `Arc<Mutex<…>>`, atomics, etc. For egui apps with direct access to the
/// app, see [`egui::wrap_with`].
/// The reply is `{"ok":true,"result":<value>}` or `{"ok":false,"error":…}`.
/// Does nothing in release builds (the closure is not even compiled in).
#[allow(unused_variables)]
pub fn command<F>(name: &str, help: &str, f: F)
where
    F: Fn(&[String]) -> Result<serde_json::Value, String> + Send + Sync + 'static,
{
    #[cfg(debug_assertions)]
    server::register_command(name, help, std::sync::Arc::new(f));
}

/// Re-exported `log` facade: `rust_testing::log::info!(...)`.
pub use log;
/// Re-exported `serde_json`, to build command replies.
pub use serde_json;

/// Address the server listens on, if it is running.
pub fn address() -> Option<std::net::SocketAddr> {
    #[cfg(debug_assertions)]
    {
        server::address()
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

#[cfg(debug_assertions)]
mod imp {
    use std::sync::Once;

    static START: Once = Once::new();

    pub fn init() {
        START.call_once(|| {
            if std::env::var("RUST_TESTING").is_ok_and(|v| v == "0") {
                return;
            }
            crate::logger::install();
            #[cfg(windows)]
            crate::stdio::redirect();
            log::info!(
                target: "rust_testing",
                "Start of {} (pid {}, args {:?})",
                std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default(),
                std::process::id(),
                std::env::args().skip(1).collect::<Vec<_>>()
            );
            crate::server::start();
            #[cfg(windows)]
            crate::focus::guard();
        });
    }

    #[cfg_attr(not(rt_egui), allow(dead_code))]
    pub fn active() -> bool {
        START.is_completed() && crate::server::address().is_some()
    }
}

#[cfg(debug_assertions)]
#[cfg_attr(not(rt_egui), allow(unused_imports))]
pub(crate) use imp::active;
