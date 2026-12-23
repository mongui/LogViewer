//! Time histogram above the grid.

use super::{LogViewerApp, style};
use crate::i18n::tf;
use crate::log::timestamp;

impl LogViewerApp {
    /// Time histogram of the visible rows above the grid: bars stacked by
    /// level (ERROR, WARN, the rest); clicking one jumps to the first row of
    /// that bucket.
    pub(super) fn histogram_ui(&mut self, ui: &mut egui::Ui) {
        let height = self.settings.histogram_height.clamp(16.0, 400.0);
        let lc = self.settings.level_colors;
        let (c_err, c_warn) = (style::rgb(lc.error), style::rgb(lc.warn));
        let c_other = ui.visuals().selection.bg_fill;
        let tab = &mut self.tabs[self.active];
        let Some(h) = tab.histogram() else {
            return;
        };
        let (rect, resp) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::click(),
        );
        let n = h.buckets.len().max(1);
        let max = h
            .buckets
            .iter()
            .map(|b| b.errors + b.warns + b.others)
            .max()
            .unwrap_or(0)
            .max(1);
        let w = rect.width() / n as f32;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
        for (k, b) in h.buckets.iter().enumerate() {
            let x0 = rect.left() + k as f32 * w;
            let x1 = (x0 + w - 1.0).max(x0 + 1.0);
            let mut y = rect.bottom();
            for (count, color) in [(b.errors, c_err), (b.warns, c_warn), (b.others, c_other)] {
                if count == 0 {
                    continue;
                }
                let bh = (count as f32 / max as f32 * (height - 4.0)).max(1.0);
                painter.rect_filled(
                    egui::Rect::from_min_max(egui::pos2(x0, y - bh), egui::pos2(x1, y)),
                    0.0,
                    color,
                );
                y -= bh;
            }
        }
        let hovered = resp
            .hover_pos()
            .map(|pos| (((pos.x - rect.left()) / w) as usize).min(n - 1));
        let jump = hovered.filter(|_| resp.clicked());
        let tip = hovered.and_then(|k| h.buckets.get(k)).map(|b| {
            tf(
                "hist.tip",
                &[
                    &timestamp::format(b.start),
                    &timestamp::format(b.start + h.bucket_ms - 1),
                    &(b.errors + b.warns + b.others),
                    &b.errors,
                    &b.warns,
                ],
            )
        });
        let target = jump.and_then(|k| h.buckets.get(k)).map(|b| b.first_pos);
        // Tooltip right below the bar under the cursor (egui's is anchored
        // to the start of the histogram, which is a single widget).
        if let (Some(tip), Some(k)) = (tip, hovered) {
            let x = rect.left() + (k as f32 + 0.5) * w;
            egui::Area::new(egui::Id::new("histogram_tip"))
                .order(egui::Order::Tooltip)
                .pivot(egui::Align2::CENTER_TOP)
                .fixed_pos(egui::pos2(x, rect.bottom() + 4.0))
                .constrain(true)
                .interactable(false)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.label(tip);
                    });
                });
        }
        if let Some(pos) = target.filter(|&p| p != usize::MAX) {
            tab.select_pos(pos);
        }
    }
}
