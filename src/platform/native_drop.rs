//! Dragging files from Explorer through the classic Windows mechanism
//! (`WM_DROPFILES`) instead of the OLE one used by winit.
//!
//! Reason: when LogViewer runs as administrator, Windows blocks OLE drags
//! from Explorer (which is not elevated) and there is no way to allow them.
//! The classic one can be allowed by asking Windows to let those messages
//! through (`ChangeWindowMessageFilterEx`), which is what Notepad++ does. The
//! trade-off is that nothing is reported while dragging: only on drop, with
//! the paths and the exact drop point.

use std::path::PathBuf;
use std::sync::Mutex;
#[cfg(windows)]
use std::sync::OnceLock;

/// Dropped files: (paths, point in pixels of the window client area).
pub type DroppedFiles = (Vec<PathBuf>, (f32, f32));

/// Dropped files waiting to be collected.
static DROPS: Mutex<Vec<DroppedFiles>> = Mutex::new(Vec::new());
/// Used to wake the UI up on drop.
#[cfg(windows)]
static CTX: OnceLock<egui::Context> = OnceLock::new();

/// Collects what was dropped since the last frame.
pub fn take() -> Vec<DroppedFiles> {
    DROPS
        .lock()
        .map(|mut d| std::mem::take(&mut *d))
        .unwrap_or_default()
}

/// Enables classic drag & drop on window `hwnd`. Returns whether it worked.
#[cfg(windows)]
pub fn install(hwnd: isize, ctx: &egui::Context) -> bool {
    use windows_sys::Win32::UI::Shell::{DragAcceptFiles, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ChangeWindowMessageFilterEx, MSGFLT_ALLOW, WM_COPYDATA, WM_DROPFILES,
    };
    /// WM_COPYGLOBALDATA: used internally by Windows to pass the paths.
    const WM_COPYGLOBALDATA: u32 = 0x0049;
    let _ = CTX.set(ctx.clone());
    let hwnd = hwnd as windows_sys::Win32::Foundation::HWND;
    // SAFETY: `hwnd` is the main window, alive for the whole app; the
    // subclass procedure is a static `extern "system"` function.
    unsafe {
        // Let them through from Explorer even if the app is elevated.
        for msg in [WM_DROPFILES, WM_COPYDATA, WM_COPYGLOBALDATA] {
            ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, std::ptr::null_mut());
        }
        if SetWindowSubclass(hwnd, Some(subclass_proc), 1, 0) == 0 {
            return false;
        }
        DragAcceptFiles(hwnd, 1);
    }
    true
}

#[cfg(not(windows))]
pub fn install(_hwnd: isize, _ctx: &egui::Context) -> bool {
    false
}

/// Handles `WM_DROPFILES`; every other message follows its normal path.
#[cfg(windows)]
unsafe extern "system" fn subclass_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
    _id: usize,
    _data: usize,
) -> windows_sys::Win32::Foundation::LRESULT {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::Shell::{
        DefSubclassProc, DragFinish, DragQueryFileW, DragQueryPoint, HDROP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_DROPFILES;
    if msg != WM_DROPFILES {
        // SAFETY: the message is forwarded unchanged to the original procedure.
        return unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    }
    let hdrop = wparam as HDROP;
    // SAFETY: `hdrop` is the handle Windows delivers with WM_DROPFILES; the
    // buffers have the size passed in; it is released with DragFinish.
    let (paths, point) = unsafe {
        let count = DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0);
        let mut paths = Vec::with_capacity(count as usize);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, std::ptr::null_mut(), 0);
            let mut buf = vec![0u16; len as usize + 1];
            let got = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), len + 1);
            buf.truncate(got as usize);
            paths.push(PathBuf::from(std::ffi::OsString::from_wide(&buf)));
        }
        let mut pt = POINT { x: 0, y: 0 };
        DragQueryPoint(hdrop, &mut pt);
        DragFinish(hdrop);
        (paths, (pt.x as f32, pt.y as f32))
    };
    if let Ok(mut d) = DROPS.lock() {
        d.push((paths, point));
    }
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
    0
}
