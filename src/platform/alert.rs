//! Live alert notification: system sound and taskbar icon flashing until the
//! window is focused again.

/// Main window title (used to find the window when flashing it).
pub fn window_title() -> String {
    format!("LogViewer {}", env!("CARGO_PKG_VERSION"))
}

/// Alert sounds (text key, Windows `MessageBeep` type, freedesktop sound
/// name).
pub const SOUNDS: [(&str, u32, &str); 5] = [
    ("alert.sound_exclamation", 0x30, "dialog-warning"),
    ("alert.sound_asterisk", 0x40, "dialog-information"),
    ("alert.sound_error", 0x10, "dialog-error"),
    ("alert.sound_question", 0x20, "dialog-question"),
    ("alert.sound_beep", 0xFFFF_FFFF, "bell"),
];

/// Signals an alert: `sound` = index into `SOUNDS` (or none); `flash` =
/// flash the taskbar icon.
#[cfg(windows)]
pub fn notify(_ctx: &egui::Context, sound: Option<u8>, flash: bool) {
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FLASHW_ALL, FLASHW_TIMERNOFG, FLASHWINFO, FindWindowW, FlashWindowEx,
    };
    let title: Vec<u16> = window_title().encode_utf16().chain(Some(0)).collect();
    // SAFETY: `title` is a NUL-terminated UTF-16 string that outlives the
    // call; `info` is a valid FLASHWINFO with its size set.
    unsafe {
        if let Some(&(_, kind, _)) = sound.and_then(|s| SOUNDS.get(s as usize)) {
            MessageBeep(kind);
        }
        if !flash {
            return;
        }
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if !hwnd.is_null() {
            let info = FLASHWINFO {
                cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                hwnd,
                // Flash until the window comes to the foreground.
                dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
                uCount: 0,
                dwTimeout: 0,
            };
            FlashWindowEx(&info);
        }
    }
}

/// Signals an alert: `sound` = index into `SOUNDS` (or none); `flash` = ask
/// the window manager for attention (urgency hint / flashing taskbar entry).
/// The sound is played with `canberra-gtk-play` (libcanberra) or, if it is
/// missing, `paplay` with the freedesktop sound theme.
#[cfg(not(windows))]
pub fn notify(ctx: &egui::Context, sound: Option<u8>, flash: bool) {
    use std::process::{Command, Stdio};
    if let Some(&(_, _, name)) = sound.and_then(|s| SOUNDS.get(s as usize)) {
        let quiet = |c: &mut Command| {
            c.stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .is_ok()
        };
        let played = quiet(Command::new("canberra-gtk-play").args(["-i", name]));
        if !played {
            let file = format!("/usr/share/sounds/freedesktop/stereo/{name}.oga");
            let file = if std::path::Path::new(&file).is_file() {
                file
            } else {
                "/usr/share/sounds/freedesktop/stereo/bell.oga".to_string()
            };
            quiet(Command::new("paplay").arg(file));
        }
    }
    if flash {
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
            egui::UserAttentionType::Critical,
        ));
    }
}
