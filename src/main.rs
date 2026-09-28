// Sin ventana de consola en Windows: se abre como una app gráfica nativa.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod detect;
mod favorites;
mod filter;
mod filter_worker;
mod i18n;
mod icons;
mod loader;
mod parser;
mod paths;
mod profile;
mod settings;
mod store;
mod style;
mod tab;
mod watcher;
mod window_state;

use app::LogViewerApp;

fn main() -> eframe::Result<()> {
    // Restaura el último tamaño/estado de la ventana.
    let win = window_state::load_window_state();
    // Icono de la ventana (barra de título y de tareas), incrustado en el binario.
    let icon = eframe::icon_data::from_png_bytes(include_bytes!(
        "../icons/documento_lupa_256x256.png"
    ))
    .expect("icono PNG válido");
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(icon)
            // En Linux/Wayland enlaza la ventana con logviewer.desktop (icono).
            .with_app_id("logviewer")
            .with_inner_size([win.width, win.height])
            .with_maximized(win.maximized)
            .with_title(format!("LogViewer {}", env!("CARGO_PKG_VERSION"))),
        // Glow (OpenGL) en vez de wgpu (DX12): evita STATUS_ACCESS_VIOLATION
        // en GPUs/drivers Windows problemáticos. Compila igual en Linux.
        renderer: eframe::Renderer::Glow,
        multisampling: 0,
        depth_buffer: 0,
        stencil_buffer: 0,
        ..Default::default()
    };
    eframe::run_native(
        "LogViewer",
        options,
        Box::new(|cc| Ok(Box::new(LogViewerApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn window_icon_png_decodes() {
        let icon = eframe::icon_data::from_png_bytes(include_bytes!(
            "../icons/documento_lupa_256x256.png"
        ))
        .unwrap();
        assert_eq!((icon.width, icon.height), (256, 256));
    }
}
