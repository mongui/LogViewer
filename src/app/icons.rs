//! Material Symbols icons of rust-ui, under the names used in this app. The
//! font is embedded in the binary, so it looks the same on Windows and Linux,
//! and icons can be mixed with text in a button.

/// Loads the system UI fonts and, as their fallback, the icon font.
pub use rust_ui::load_fonts as install;
/// Button text with an icon in front.
pub use rust_ui::with_icon as with;

/// Column detector.
pub use rust_ui::icons::AUTO_AWESOME as DETECT;
pub use rust_ui::icons::BAR_CHART as HISTOGRAM;
/// A window with a side panel.
pub use rust_ui::icons::VIEW_SIDEBAR as MINIMAP;
pub use rust_ui::icons::{
    ADD, ALARM, ARROW_DOWNWARD as ARROW_DOWN, ARROW_UPWARD as ARROW_UP, CHEVRON_LEFT,
    CHEVRON_RIGHT, CLEANING_SERVICES as BROOM, CLOSE, CREATE_NEW_FOLDER as NEW_FOLDER, DELETE,
    DELETE_SWEEP as CLEAR_LOG, DOWNLOAD as EXPORT, EXPAND_LESS, EXPAND_MORE,
    FIBER_MANUAL_RECORD as DOT, FILTER_ALT as FILTER, FOLDER_OPEN, LANGUAGE, NOTE_ADD,
    PLAY_ARROW as PLAY, SETTINGS, STAR, VERTICAL_ALIGN_BOTTOM as GO_END, VIEW_COLUMN as COLUMNS,
    WARNING,
};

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
            HISTOGRAM,
            MINIMAP,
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
