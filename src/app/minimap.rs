//! Minimap of the visible rows to the right of the grid: a stroke per row
//! (or band of rows) as long as its text and colored by level, the search
//! matches on the right edge, the bookmarks on the left one, the selected row
//! and a frame with the rows on screen. A click goes to that row.

use std::time::Duration;

use egui::{Color32, Painter, Rect, Sense, Stroke, UiBuilder};

use super::{LogViewerApp, bookmark_colors, style};
use crate::tab::{MAX_LEN, Tab, Tone, frac_of, pos_at};

/// Gap between the grid and the minimap.
const GAP: f32 = 4.0;
/// Width of the search and bookmark marks on the edges.
const EDGE_MARK: f32 = 4.0;
/// When the frame with the rows on screen is drawn (`Settings::minimap_frame`).
const FRAME_ALWAYS: u8 = 0;
const FRAME_HOVER: u8 = 1;

/// Vertical layout of the minimap: `n` visible rows in `rect`.
struct MapGeometry {
    rect: Rect,
    n: usize,
}

impl MapGeometry {
    /// y where visible row `pos` starts.
    fn y_of(&self, pos: usize) -> f32 {
        self.rect.top() + frac_of(pos, self.n) * self.rect.height()
    }

    /// Strip of visible row `pos` between `x0` and `x1`, at least `min_h` tall.
    fn row_strip(&self, pos: usize, x0: f32, x1: f32, min_h: f32) -> Rect {
        let y0 = self.y_of(pos);
        let y1 = self.y_of(pos + 1).max(y0 + min_h);
        Rect::from_x_y_ranges(x0..=x1, y0..=y1)
    }
}

impl LogViewerApp {
    /// The grid and, if enabled in Preferences, the minimap to its right.
    pub(super) fn grid_area_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let area = ui.available_rect_before_wrap();
        let width = self.settings.minimap_width.clamp(30.0, 200.0);
        // Below this width (grid + minimap) the minimap isn't shown.
        if !self.settings.show_minimap || area.width() < 4.0 * width {
            self.table_ui(ui, ctx);
            return;
        }
        let split = area.right() - width;
        let grid_rect = Rect::from_min_max(area.min, egui::pos2(split - GAP, area.bottom()));
        let map_rect = Rect::from_min_max(egui::pos2(split, area.top()), area.max);
        ui.scope_builder(UiBuilder::new().max_rect(grid_rect), |ui| {
            self.table_ui(ui, ctx);
        });
        // After the grid: the rows it has on screen are those of this frame.
        self.minimap_ui(ui, ctx, map_rect);
    }

    fn minimap_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, rect: Rect) {
        let s = &self.settings;
        let (c_err, c_warn) = (
            style::rgb(s.level_colors.error),
            style::rgb(s.level_colors.warn),
        );
        let c_frame = style::rgb(s.minimap_frame_color);
        let c_selected = style::rgb(s.minimap_selected_color);
        let c_search = style::rgb(s.search_highlight);
        let bm_colors = s.minimap_bookmarks.then(|| bookmark_colors(s));
        let frame_mode = s.minimap_frame;
        let visuals = ui.visuals();
        let (c_bg, c_other) = (visuals.extreme_bg_color, visuals.weak_text_color());
        let resp = ui.interact(rect, ui.id().with("minimap"), Sense::click());
        let tab = &mut self.tabs[self.active];
        if tab.update_minimap_marks(Duration::from_millis(15)) {
            ctx.request_repaint();
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 2.0, c_bg);
        let map = MapGeometry {
            rect,
            n: tab.visible_len(),
        };
        if map.n == 0 {
            return;
        }
        let inner = rect.shrink2(egui::vec2(EDGE_MARK + 1.0, 0.0));
        let bands = tab.minimap_bands(rect.height().max(1.0) as usize);
        let band_h = rect.height() / bands.len().max(1) as f32;
        // With few rows each one is tall: a 1 px gap separates them.
        let gap = if band_h > 3.0 { 1.0 } else { 0.0 };
        for (k, mark) in bands.iter().enumerate() {
            if mark.length() == 0 && mark.tone() == Tone::Other {
                continue;
            }
            let color = match mark.tone() {
                Tone::Error => c_err,
                Tone::Warn => c_warn,
                Tone::Other => c_other,
            };
            let y0 = rect.top() + k as f32 * band_h;
            let w = (inner.width() * f32::from(mark.length()) / f32::from(MAX_LEN)).max(2.0);
            painter.rect_filled(
                Rect::from_min_max(
                    egui::pos2(inner.left(), y0),
                    egui::pos2(inner.left() + w, (y0 + band_h - gap).max(y0 + 1.0)),
                ),
                0.0,
                color,
            );
        }
        search_marks(&painter, &map, tab, c_search);
        if let Some(colors) = bm_colors {
            bookmark_marks(&painter, &map, tab, &colors);
        }
        if let Some(pos) = tab.selected_row().and_then(|idx| tab.visible_pos(idx)) {
            painter.rect_filled(
                map.row_strip(pos, rect.left(), rect.right(), 2.0),
                0.0,
                c_selected,
            );
        }
        // The rows on screen.
        let show_frame =
            frame_mode == FRAME_ALWAYS || (frame_mode == FRAME_HOVER && resp.hovered());
        if show_frame && let Some((first, last)) = tab.view.on_screen {
            let n = map.n;
            let y0 = map.y_of(first.min(n - 1));
            let y1 = map.y_of(last.min(n - 1) + 1).max(y0 + 4.0);
            painter.rect(
                Rect::from_x_y_ranges(rect.x_range(), y0..=y1),
                2.0,
                c_frame.gamma_multiply(0.25),
                Stroke::new(1.5, c_frame),
                egui::StrokeKind::Inside,
            );
        }
        if resp.clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            tab.select_pos(pos_at((p.y - rect.top()) / rect.height(), map.n));
        }
    }
}

/// Search matches on the right edge (one mark per pixel at most).
fn search_marks(painter: &Painter, map: &MapGeometry, tab: &mut Tab, color: Color32) {
    let x1 = map.rect.right();
    let mut last_y = f32::NEG_INFINITY;
    for &pos in tab.search_positions() {
        let strip = map.row_strip(pos, x1 - EDGE_MARK, x1, 2.0);
        if strip.top() - last_y < 1.0 {
            continue;
        }
        last_y = strip.top();
        painter.rect_filled(strip, 0.0, color);
    }
}

/// Bookmarks visible with the filter, with their color on the left edge.
fn bookmark_marks(painter: &Painter, map: &MapGeometry, tab: &Tab, colors: &[Color32; 5]) {
    let x0 = map.rect.left();
    for (&line, &color) in &tab.bookmarks {
        let Some(pos) = tab
            .row_of_line(line + 1)
            .and_then(|idx| tab.visible_pos(idx))
        else {
            continue;
        };
        let color = colors.get(color as usize).copied().unwrap_or(colors[0]);
        painter.rect_filled(map.row_strip(pos, x0, x0 + EDGE_MARK, 3.0), 0.0, color);
    }
}
