//! Numeric value widgets: range slider and animated progress bar.

use std::ops::RangeInclusive;

use egui::{Response, Stroke, Ui};

use crate::compat;

use crate::theme;

/// Radius of the slider handle.
const HANDLE_RADIUS: f32 = 7.0;

/// Fraction (0–1) of `range` at which `value` sits. 0 for an empty range.
fn fraction(value: f32, range: &RangeInclusive<f32>) -> f32 {
    let span = range.end() - range.start();
    if span > 0.0 {
        ((value - range.start()) / span).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Range slider: thin rail, accent-coloured filled part and a small handle, followed by an
/// editable number with `suffix` (e.g. `" %"`).
///
/// Drag or click the rail, use the arrow keys when it has the focus (1 % of the range per
/// step), or type in the number. The returned response reports `changed()` for all three.
pub fn slider(ui: &mut Ui, value: &mut f32, range: RangeInclusive<f32>, suffix: &str) -> Response {
    let (min, max) = (*range.start(), *range.end());
    let size = egui::vec2(ui.spacing().slider_width, ui.spacing().interact_size.y);
    ui.horizontal(|ui| {
        let (rect, mut rail) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        let (x0, x1) = (rect.left() + HANDLE_RADIUS, rect.right() - HANDLE_RADIUS);
        let old = *value;
        if let Some(p) = rail.interact_pointer_pos() {
            let t = if x1 > x0 {
                ((p.x - x0) / (x1 - x0)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            *value = min + t * (max - min);
        }
        if rail.has_focus() {
            // Keep left/right for the slider instead of moving the focus to another widget.
            let filter = egui::EventFilter {
                horizontal_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|m| m.set_focus_lock_filter(rail.id, filter));
            let step = (max - min) / 100.0;
            let delta = ui.input(|i| {
                i.num_presses(egui::Key::ArrowRight) as f32
                    - i.num_presses(egui::Key::ArrowLeft) as f32
            });
            *value = (*value + delta * step).clamp(min, max);
        }
        if *value != old {
            rail.mark_changed();
        }
        // No widget info on the rail: the number next to it already exposes the value, and
        // tools that look widgets up by position (screen readers, rust-testing) find that one.

        if ui.is_rect_visible(rect) {
            let theme = theme::current(ui.ctx());
            let x = egui::lerp(x0..=x1, fraction(*value, &range));
            let cy = rect.center().y;
            let track =
                egui::Rect::from_min_max(egui::pos2(x0, cy - 2.0), egui::pos2(x1, cy + 2.0));
            let painter = ui.painter();
            painter.rect_filled(track, 2.0, ui.visuals().widgets.inactive.bg_fill);
            painter.rect_filled(
                egui::Rect::from_min_max(track.min, egui::pos2(x, track.max.y)),
                2.0,
                theme.accent,
            );
            let active = rail.hovered() || rail.dragged() || rail.has_focus();
            let radius = if active {
                HANDLE_RADIUS + 1.0
            } else {
                HANDLE_RADIUS
            };
            painter.circle(
                egui::pos2(x, cy),
                radius,
                theme.on_color,
                Stroke::new(2.0_f32, theme.accent),
            );
        }

        let speed = ((max - min) / 200.0).max(f32::EPSILON);
        let number = ui.add(
            compat::drag_range(egui::DragValue::new(value), min..=max)
                .speed(speed)
                .max_decimals(1)
                .suffix(suffix),
        );
        rail | number
    })
    .inner
}

/// Progress bar for a value from 0.0 to 1.0 that glides smoothly to each new value and shows
/// the percentage. `id_salt` identifies its animation: make it unique per bar.
pub fn progress_bar(ui: &mut Ui, id_salt: impl compat::IdSource, value: f32) -> Response {
    let value = value.clamp(0.0, 1.0);
    let shown = ui.ctx().animate_value_with_time(
        compat::id(id_salt).with("rust_ui::progress"),
        value,
        0.35,
    );
    let theme = theme::current(ui.ctx());
    let bar = egui::ProgressBar::new(shown)
        .text(egui::RichText::new(format!("{:.0} %", shown * 100.0)).color(theme.on_color))
        .fill(theme.accent);
    ui.add(crate::compat::progress_radius(
        bar,
        crate::compat::radius(6.0),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fraction_is_clamped_and_handles_empty_ranges() {
        assert_eq!(fraction(5.0, &(0.0..=10.0)), 0.5);
        assert_eq!(fraction(-3.0, &(0.0..=10.0)), 0.0);
        assert_eq!(fraction(30.0, &(0.0..=10.0)), 1.0);
        assert_eq!(fraction(4.0, &(4.0..=4.0)), 0.0);
    }

    #[test]
    fn slider_and_progress_render() {
        crate::test_ui(|ui| {
            let mut v = 42.0;
            let r = slider(ui, &mut v, 0.0..=100.0, " %");
            assert!(!r.changed());
            let mut w = 1.0;
            slider(ui, &mut w, 1.0..=1.0, "");
            progress_bar(ui, "p", 1.7);
        });
    }
}
