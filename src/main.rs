//! LogViewer: desktop log viewer with regex columns, live tail and filters.

// No console window on Windows: it starts as a native GUI app.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod config;
mod i18n;
mod log;
mod platform;
mod tab;
#[cfg(test)]
mod test_util;

use std::path::PathBuf;

use app::LogViewerApp;
use config::{settings, window_state};
use platform::{alert, instance};

/// Window icon (title bar and taskbar), embedded in the binary.
const ICON_PNG: &[u8] = include_bytes!("../icons/logviewer_256x256.png");

fn main() -> eframe::Result<()> {
    // Logs passed on the command line (`logviewer.exe a.log b.log1.gz`), e.g.
    // when opening an associated .log from Explorer.
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    // Single instance: if a window is already open, the logs are handed to it
    // (with absolute paths: it has another current directory) and this one
    // exits.
    if settings::load_settings().single_instance {
        let abs: Vec<_> = files
            .iter()
            .map(|f| std::path::absolute(f).unwrap_or_else(|_| f.clone()))
            .collect();
        if instance::forward(&abs) {
            return Ok(());
        }
    }
    // UI tests (debug builds only): logs from here on. Not before, so an
    // instance that only forwards its files doesn't open the port.
    rust_testing::init();
    // Restores the last size/state of the window.
    let win = window_state::load_window_state();
    let icon = eframe::icon_data::from_png_bytes(ICON_PNG).expect("valid PNG icon");
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(icon)
            // On Linux/Wayland it links the window with logviewer.desktop
            // (icon).
            .with_app_id("logviewer")
            .with_inner_size([win.width, win.height])
            .with_maximized(win.maximized)
            .with_title(alert::window_title())
            // Windows: file drag & drop goes through WM_DROPFILES (see
            // `native_drop`), which works even if the app is elevated.
            .with_drag_and_drop(!cfg!(windows)),
        // Glow (OpenGL) instead of wgpu (DX12): avoids STATUS_ACCESS_VIOLATION
        // on problematic Windows GPUs/drivers. It builds on Linux too.
        renderer: eframe::Renderer::Glow,
        multisampling: 0,
        depth_buffer: 0,
        stencil_buffer: 0,
        ..Default::default()
    };
    eframe::run_native(
        "LogViewer",
        options,
        Box::new(|cc| {
            let app = LogViewerApp::new(cc, files);
            Ok(rust_testing::egui::wrap(cc, app))
        }),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn window_icon_png_decodes() {
        let icon = eframe::icon_data::from_png_bytes(super::ICON_PNG).unwrap();
        assert_eq!((icon.width, icon.height), (256, 256));
    }
}
