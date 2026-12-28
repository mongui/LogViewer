//! Material Symbols icons of rust-ui, under the names used in this app. The
//! font is embedded in the binary, so it looks the same on Windows and Linux,
//! and icons can be mixed with text in a button.

/// Vertical shift of the icons, as a fraction of their size, to center them
/// with the text next to them. rust-ui uses 0.12, and they looked low.
const SHIFT: f32 = 0.045;
/// The same for the icons without text, centered in their button.
const SHIFT_ALONE: f32 = 0.0;
/// Name of the icon font in rust-ui.
const FONT: &str = "material-symbols";
/// Font family of the icons without text.
const ALONE: &str = "icons-alone";

/// Loads the system UI fonts and, as their fallback, the icon font.
pub fn install(ctx: &egui::Context) {
    // The fonts of rust-ui can't be asked for: they are taken from another
    // context, which has them after its first frame.
    let source = egui::Context::default();
    rust_ui::load_fonts(&source);
    let mut out = source.run_ui(Default::default(), |_| {});
    out.textures_delta.clear();
    let mut fonts = source.fonts(|f| f.definitions().clone());
    if let Some(icons) = fonts.font_data.get_mut(FONT) {
        let icons = std::sync::Arc::make_mut(icons);
        icons.tweak.y_offset_factor = SHIFT;
        let mut alone = icons.clone();
        alone.tweak.y_offset_factor = SHIFT_ALONE;
        fonts.font_data.insert(ALONE.to_owned(), alone.into());
        // As the text family, so the rows are as tall as those of the text.
        let mut family = fonts.families[&egui::FontFamily::Proportional].clone();
        for name in family.iter_mut().filter(|name| *name == FONT) {
            *name = ALONE.to_owned();
        }
        fonts
            .families
            .insert(egui::FontFamily::Name(ALONE.into()), family);
    }
    ctx.set_fonts(fonts);
}

/// Text of a button with only an icon.
pub fn alone(ui: &egui::Ui, icon: &str) -> egui::RichText {
    let family = egui::FontFamily::Name(ALONE.into());
    let text = egui::RichText::new(icon);
    // Without `install` (some tests) the family doesn't exist.
    if ui.fonts(|f| f.definitions().families.contains_key(&family)) {
        text.family(family)
    } else {
        text
    }
}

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

    /// Every icon is centered (within a margin) in its row, and with the
    /// capital letters of the text next to it.
    #[test]
    fn icons_are_aligned() {
        let all = [
            ADD,
            ALARM,
            ARROW_DOWN,
            ARROW_UP,
            BROOM,
            CHEVRON_LEFT,
            CHEVRON_RIGHT,
            CLEAR_LOG,
            CLOSE,
            COLUMNS,
            DELETE,
            DETECT,
            DOT,
            EXPAND_LESS,
            EXPAND_MORE,
            EXPORT,
            FILTER,
            FOLDER_OPEN,
            GO_END,
            HISTOGRAM,
            LANGUAGE,
            MINIMAP,
            NEW_FOLDER,
            NOTE_ADD,
            PLAY,
            SETTINGS,
            STAR,
            WARNING,
        ];
        // The shifts are chosen for the font of Windows; on Linux it depends
        // on the ones installed.
        let margin = if cfg!(windows) { 1.0 } else { 2.0 };
        // Center of what is drawn of the glyph `i` of a one-line text.
        let center = |galley: &egui::Galley, i: usize| {
            let row = &galley.rows[0];
            let glyph = &row.glyphs[i];
            let ink = glyph.uv_rect;
            row.pos.y + glyph.pos.y + ink.offset.y + ink.size.y / 2.0
        };
        let ctx = egui::Context::default();
        install(&ctx);
        for scale in [1.0, 1.25, 1.5] {
            ctx.set_pixels_per_point(scale);
            for _ in 0..2 {
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    let lay = |text: egui::RichText| {
                        let text = egui::WidgetText::from(text.size(14.0));
                        let wrap = Some(egui::TextWrapMode::Extend);
                        text.into_galley(ui, wrap, f32::INFINITY, egui::TextStyle::Button)
                    };
                    for icon in all {
                        let code = icon.escape_unicode();
                        let single = lay(alone(ui, icon));
                        let off = center(&single, 0) - single.size().y / 2.0;
                        assert!(off.abs() <= margin, "{code} x{scale}: {off}");
                        let text = lay(with(icon, "H").into());
                        let last = text.rows[0].glyphs.len() - 1;
                        let off = center(&text, 0) - center(&text, last);
                        assert!(off.abs() <= margin, "{code} x{scale}, with text: {off}");
                    }
                });
                out.textures_delta.clear();
            }
        }
    }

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
