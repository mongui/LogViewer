//! Iconos de Material Symbols (Google, Apache 2.0). La fuente va incrustada
//! en el binario, así se ve igual en Windows y Linux. Se añade como respaldo
//! de la fuente normal: los iconos se pueden mezclar con texto en un botón.
//! Códigos en `assets/MaterialSymbolsOutlined.codepoints`.

pub const CHEVRON_LEFT: &str = "\u{e5cb}";
pub const CHEVRON_RIGHT: &str = "\u{e5cc}";
pub const FOLDER_OPEN: &str = "\u{e2c8}";
pub const GO_END: &str = "\u{e258}";
pub const EXPORT: &str = "\u{f090}";
pub const SETTINGS: &str = "\u{e8b8}";
pub const EXPAND_LESS: &str = "\u{e5ce}";
pub const EXPAND_MORE: &str = "\u{e5cf}";
pub const LANGUAGE: &str = "\u{ea07}";
pub const CLOSE: &str = "\u{e5cd}";
pub const PLAY: &str = "\u{e037}";
pub const NOTE_ADD: &str = "\u{e89c}";
pub const NEW_FOLDER: &str = "\u{e2cc}";
pub const DELETE: &str = "\u{e92e}";
pub const WARNING: &str = "\u{f083}";
pub const ADD: &str = "\u{e145}";
pub const STAR: &str = "\u{f09a}";
pub const ARROW_UP: &str = "\u{e5d8}";
pub const ARROW_DOWN: &str = "\u{e5db}";
pub const CLEAR_LOG: &str = "\u{e16c}";
pub const COLUMNS: &str = "\u{e8ec}";
pub const DETECT: &str = "\u{e65f}"; // detector de columnas

/// Registra la fuente de iconos como respaldo de las familias de texto.
pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "material_symbols".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/MaterialSymbolsOutlined.ttf"
        ))),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .push("material_symbols".to_owned());
    }
    ctx.set_fonts(fonts);
}

/// Texto de botón con icono delante.
pub fn with(icon: &str, text: &str) -> String {
    format!("{icon} {text}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn font_loads_and_has_the_icons() {
        let ctx = egui::Context::default();
        super::install(&ctx);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            ui.label(super::with(super::FOLDER_OPEN, "Abrir"));
        });
        out.textures_delta.clear();
        let font = egui::FontId::proportional(14.0);
        for icon in [super::FOLDER_OPEN, super::SETTINGS, super::CLOSE, super::WARNING] {
            let c = icon.chars().next().unwrap();
            assert!(ctx.fonts_mut(|f| f.has_glyph(&font, c)), "falta {:x}", c as u32);
        }
        // Las texturas que genere la consulta tampoco se usan.
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
    }
}
