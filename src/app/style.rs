//! UI style: more comfortable and readable buttons and switches, with
//! rounded corners, more padding and an accent color, in light and dark
//! themes.

use egui::{Color32, CornerRadius, Stroke, Theme, Vec2};

/// Accent blue (selection, focus, switch turned on).
const ACCENT: Color32 = Color32::from_rgb(0x3b, 0x82, 0xf6);

/// Height of buttons and single-line text fields.
pub const CONTROL_HEIGHT: f32 = 24.0;

pub fn apply(ctx: &egui::Context) {
    for theme in [Theme::Dark, Theme::Light] {
        ctx.style_mut_of(theme, |style| {
            let dark = theme == Theme::Dark;
            let s = &mut style.spacing;
            s.button_padding = Vec2::new(10.0, 4.0);
            s.item_spacing = Vec2::new(8.0, 6.0);
            s.interact_size.y = CONTROL_HEIGHT;

            let v = &mut style.visuals;
            let radius = CornerRadius::same(6);
            let (base, hover, active, text, border) = if dark {
                (
                    Color32::from_gray(52),
                    Color32::from_gray(66),
                    Color32::from_gray(80),
                    Color32::from_gray(225),
                    Color32::from_gray(72),
                )
            } else {
                (
                    Color32::from_gray(236),
                    Color32::from_gray(222),
                    Color32::from_gray(205),
                    Color32::from_gray(30),
                    Color32::from_gray(190),
                )
            };
            let w = &mut v.widgets;
            w.inactive.corner_radius = radius;
            w.inactive.bg_fill = base;
            w.inactive.weak_bg_fill = base;
            w.inactive.bg_stroke = Stroke::new(1.0, border);
            w.inactive.fg_stroke = Stroke::new(1.0, text);
            w.hovered.corner_radius = radius;
            w.hovered.bg_fill = hover;
            w.hovered.weak_bg_fill = hover;
            w.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
            w.hovered.fg_stroke = Stroke::new(1.5, text);
            w.hovered.expansion = 0.0;
            w.active.corner_radius = radius;
            w.active.bg_fill = active;
            w.active.weak_bg_fill = active;
            w.active.bg_stroke = Stroke::new(1.0, ACCENT);
            w.active.fg_stroke = Stroke::new(1.5, text);
            w.active.expansion = 0.0;
            w.open.corner_radius = radius;
            w.noninteractive.corner_radius = radius;

            v.selection.bg_fill = ACCENT.linear_multiply(if dark { 0.55 } else { 0.35 });
            v.selection.stroke = Stroke::new(1.0, if dark { Color32::WHITE } else { ACCENT });
            v.window_corner_radius = CornerRadius::same(8);
            v.menu_corner_radius = CornerRadius::same(6);
        });
    }
}

/// Color from an RGB triple stored in the settings.
pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Square icon button as tall as the controls, without frame or background
/// unless hovered. Its size is fixed: otherwise it changed width when the
/// frame appeared and moved what was on its right.
pub fn flat_icon_button(ui: &mut egui::Ui, icon: &str) -> egui::Response {
    let h = ui.spacing().interact_size.y;
    ui.scope(|ui| {
        ui.spacing_mut().button_padding.x = 0.0;
        ui.add(
            egui::Button::new(icon)
                .min_size(egui::vec2(h, h))
                .frame_when_inactive(false),
        )
    })
    .inner
}

/// Single-line text field with the same height as the buttons and the text
/// vertically centered (egui sets the height per field, not per style).
pub fn input(text: &mut dyn egui::TextBuffer) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text)
        .min_size(Vec2::new(0.0, CONTROL_HEIGHT))
        .vertical_align(egui::Align::Center)
        .margin(egui::Margin::symmetric(6, 2))
}

/// On/off switch with its text on the right, as a single widget: clicking
/// the text toggles it too, and inside a `horizontal_wrapped` it moves to the
/// next line as a whole when it doesn't fit (the row isn't split or widened).
pub fn toggle_label(
    ui: &mut egui::Ui,
    on: &mut bool,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    let galley = text.into().into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let switch = ui.spacing().interact_size.y * egui::vec2(1.8, 0.8);
    let gap = ui.spacing().item_spacing.x;
    let size = egui::vec2(
        switch.x + gap + galley.size().x,
        ui.spacing().interact_size.y.max(galley.size().y),
    );
    let (rect, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Checkbox,
            ui.is_enabled(),
            *on,
            galley.text(),
        )
    });
    if ui.is_rect_visible(rect) {
        let switch_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left(), rect.center().y - switch.y / 2.0),
            switch,
        );
        let t = ui.ctx().animate_bool_responsive(resp.id, *on);
        let visuals = ui.style().interact_selectable(&resp, *on);
        let radius = 0.5 * switch_rect.height();
        let mut fill = if *on { ACCENT } else { visuals.bg_fill };
        if !ui.is_enabled() {
            fill = fill.gamma_multiply(0.4);
        }
        ui.painter().rect(
            switch_rect,
            radius,
            fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );
        let x = egui::lerp(
            (switch_rect.left() + radius)..=(switch_rect.right() - radius),
            t,
        );
        ui.painter().circle(
            egui::pos2(x, switch_rect.center().y),
            0.75 * radius,
            Color32::WHITE,
            Stroke::NONE,
        );
        let text_pos = egui::pos2(
            switch_rect.right() + gap,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter()
            .galley(text_pos, galley, ui.visuals().text_color());
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_inputs_and_combos_have_the_same_height() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let mut h = (0.0, 0.0, 0.0);
        let mut text = String::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                ui.horizontal(|ui| {
                    h.0 = ui.button("Button").rect.height();
                    h.1 = ui.add(input(&mut text)).rect.height();
                    h.2 = {
                        egui::ComboBox::from_id_salt("c")
                            .selected_text("Combo")
                            .show_ui(ui, |_| {})
                            .response
                            .rect
                            .height()
                    };
                });
            });
            out.textures_delta.clear();
        }
        assert!((h.0 - h.1).abs() < 0.5 && (h.0 - h.2).abs() < 0.5, "{h:?}");
    }

    /// Several switches in a narrow `horizontal_wrapped`: they move to the
    /// next line instead of widening the row.
    #[test]
    fn toggles_wrap_instead_of_widening() {
        let ctx = egui::Context::default();
        apply(&ctx);
        let mut width = 0.0;
        let mut rows = std::collections::BTreeSet::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                ui.allocate_ui(egui::vec2(200.0, 400.0), |ui| {
                    let r = ui.horizontal_wrapped(|ui| {
                        rows.clear();
                        for name in ["timestamp", "session", "ip", "user", "profile", "logger"] {
                            let mut on = true;
                            let resp = toggle_label(ui, &mut on, name);
                            rows.insert(resp.rect.top() as i32);
                        }
                    });
                    width = r.response.rect.width();
                });
            });
            out.textures_delta.clear();
        }
        assert!(width <= 200.5, "the row gets wider: {width}");
        assert!(rows.len() > 1, "they don't wrap");
    }
}
