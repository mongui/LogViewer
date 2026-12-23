//! Material Symbols icons (Google, Apache 2.0). The font is embedded in the
//! binary, so it looks the same on Windows and Linux. It is added as a
//! fallback of the regular font: icons can be mixed with text in a button.
//! Code points in `assets/MaterialSymbolsOutlined.codepoints`.

pub const CHEVRON_LEFT: &str = "\u{e5cb}";
pub const CHEVRON_RIGHT: &str = "\u{e5cc}";
pub const FOLDER_OPEN: &str = "\u{e2c8}";
pub const GO_END: &str = "\u{e258}";
pub const SETTINGS: &str = "\u{e8b8}";
pub const EXPAND_LESS: &str = "\u{e5ce}";
pub const EXPAND_MORE: &str = "\u{e5cf}";
pub const LANGUAGE: &str = "\u{ea07}";
/// Filter (search drop-down).
pub const FILTER: &str = "\u{ef4f}";
/// Broom (clear filters).
pub const BROOM: &str = "\u{f0ff}";
/// Alarm clock (live alert).
pub const ALARM: &str = "\u{e855}";
/// Activity dot on the tabs.
pub const DOT: &str = "\u{e061}";
pub const EXPORT: &str = "\u{f090}";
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
/// Column detector.
pub const DETECT: &str = "\u{e65f}";

/// Registers the icon font as a fallback of the text families.
pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "material_symbols".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/MaterialSymbolsOutlined.ttf"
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

/// Button text with an icon in front.
pub fn with(icon: &str, text: &str) -> String {
    format!("{icon} {text}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_loads_and_has_the_icons() {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            ui.label(with(FOLDER_OPEN, "Open"));
        });
        out.textures_delta.clear();
        let font = egui::FontId::proportional(14.0);
        for icon in [
            FOLDER_OPEN,
            SETTINGS,
            CLOSE,
            WARNING,
            FILTER,
            DOT,
            BROOM,
            ALARM,
        ] {
            let c = icon.chars().next().unwrap();
            assert!(
                ctx.fonts_mut(|f| f.has_glyph(&font, c)),
                "missing {:x}",
                c as u32
            );
        }
        // The textures created by the query aren't used either.
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
    }
}
