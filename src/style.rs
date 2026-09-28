//! Estilo de la interfaz: botones y checkboxes más cómodos y legibles, con
//! esquinas redondeadas, más relleno y un color de acento, en tema claro y
//! oscuro.

use egui::{Color32, CornerRadius, Stroke, Theme, Vec2};

/// Azul de acento (selección, foco, checkbox marcado).
const ACCENT: Color32 = Color32::from_rgb(0x3b, 0x82, 0xf6);

pub fn apply(ctx: &egui::Context) {
    for theme in [Theme::Dark, Theme::Light] {
        ctx.style_mut_of(theme, |style| {
            let dark = theme == Theme::Dark;
            let s = &mut style.spacing;
            s.button_padding = Vec2::new(10.0, 4.0);
            s.item_spacing = Vec2::new(8.0, 6.0);
            s.interact_size.y = CONTROL_HEIGHT;
            // Casilla del checkbox más grande y separada de su texto.
            // (egui: cuadro = icon_width, marca = icon_width_inner.)
            s.icon_width = 20.0;
            s.icon_width_inner = 10.0;
            s.icon_spacing = 7.0;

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

/// Alto de botones y campos de texto de una línea.
pub const CONTROL_HEIGHT: f32 = 24.0;

/// Campo de texto de una línea con la misma altura que los botones y el
/// texto centrado en vertical (egui fija la altura por campo, no por estilo).
pub fn input(text: &mut dyn egui::TextBuffer) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text)
        .min_size(Vec2::new(0.0, CONTROL_HEIGHT))
        .vertical_align(egui::Align::Center)
        .margin(egui::Margin::symmetric(6, 2))
}

/// Dibuja un desplegable con la misma altura que botones e inputs. egui
/// calcula su alto con `icon_width` (la flecha), que aquí es mayor para
/// agrandar los checkboxes; dentro del desplegable se usa el tamaño normal.
pub fn combo<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().icon_width = 14.0;
        add(ui)
    })
    .inner
}

#[cfg(test)]
mod tests {
    #[test]
    fn buttons_inputs_and_combos_have_the_same_height() {
        let ctx = egui::Context::default();
        super::apply(&ctx);
        let mut h = (0.0, 0.0, 0.0);
        let mut text = String::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                ui.horizontal(|ui| {
                    h.0 = ui.button("Botón").rect.height();
                    h.1 = ui.add(super::input(&mut text)).rect.height();
                    h.2 = super::combo(ui, |ui| {
                        egui::ComboBox::from_id_salt("c")
                            .selected_text("Combo")
                            .show_ui(ui, |_| {})
                            .response
                            .rect
                            .height()
                    });
                });
            });
            out.textures_delta.clear();
        }
        assert!((h.0 - h.1).abs() < 0.5 && (h.0 - h.2).abs() < 0.5, "{h:?}");
    }
}
