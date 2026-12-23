//! Operating system integration: single instance, file association, native
//! drag & drop and taskbar alerts. Mostly Windows-specific, with no-op
//! fallbacks elsewhere.

pub mod alert;
pub mod assoc;
pub mod instance;
pub mod native_drop;

/// Is the app running on a Wayland session? (winit picks Wayland when
/// `WAYLAND_DISPLAY` is set, unless `WINIT_UNIX_BACKEND=x11`.) Some window
/// features, like always on top, aren't available there.
pub fn is_wayland() -> bool {
    cfg!(target_os = "linux")
        && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        && std::env::var("WINIT_UNIX_BACKEND").map_or(true, |b| b != "x11")
}
