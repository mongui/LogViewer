//! Colours of the native title bar. Only Windows 11 lets an app choose them; elsewhere the title
//! bar just follows the light or dark mode.

use crate::theme::BarColors;

/// Paints the title bar of every window of the current thread (the one that runs the user
/// interface), or gives it back its default colours.
#[cfg(windows)]
pub fn set_colors(colors: Option<BarColors>) {
    use std::ffi::c_void;

    type Window = *mut c_void;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;
    const DWMWA_COLOR_DEFAULT: u32 = 0xFFFF_FFFF;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumThreadWindows(
            thread: u32,
            callback: unsafe extern "system" fn(Window, isize) -> i32,
            data: isize,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        safe fn GetCurrentThreadId() -> u32;
    }
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(w: Window, attribute: u32, value: *const c_void, size: u32)
        -> i32;
    }

    /// Windows writes colours as 0x00BBGGRR.
    fn color_ref(c: egui::Color32) -> u32 {
        u32::from_le_bytes([c.r(), c.g(), c.b(), 0])
    }

    unsafe extern "system" fn paint(window: Window, data: isize) -> i32 {
        // SAFETY: `data` is the address of the array below, alive during the enumeration.
        let values = unsafe { &*(data as *const [(u32, u32); 2]) };
        for (attribute, value) in values {
            // SAFETY: `window` is valid (Windows just gave it) and `value` is a 4-byte colour.
            // The error of versions before Windows 11 is ignored: the title bar stays as it was.
            unsafe {
                DwmSetWindowAttribute(window, *attribute, (&raw const *value).cast(), 4);
            }
        }
        1 // go on with the next window
    }

    let (fill, text) = colors.map_or((DWMWA_COLOR_DEFAULT, DWMWA_COLOR_DEFAULT), |c| {
        (color_ref(c.fill), color_ref(c.text))
    });
    let values = [(DWMWA_CAPTION_COLOR, fill), (DWMWA_TEXT_COLOR, text)];
    // SAFETY: `paint` has the signature Windows expects and only uses `values` during the call.
    unsafe {
        EnumThreadWindows(GetCurrentThreadId(), paint, (&raw const values) as isize);
    }
}

/// Not supported on this system.
#[cfg(not(windows))]
pub fn set_colors(_: Option<BarColors>) {}
