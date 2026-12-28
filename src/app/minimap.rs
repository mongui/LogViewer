//! Minimap of the visible rows to the right of the grid: a thin line per row
//! (or band of rows) with the words of its message, colored by level, the
//! search matches on the right edge, the bookmarks on the left one, the
//! selected row and a frame with the rows on screen. A click goes to that row.

use std::time::Duration;

use egui::{Color32, Mesh, Painter, Rect, Sense, Shape, Stroke, UiBuilder};

use super::{LogViewerApp, bookmark_colors, style};
use crate::config::settings::{self, MINIMAP_WIDTHS};
use crate::tab::{Tab, Tone, frac_of, pos_at};

/// Gap between the grid and the minimap: dragging it changes the width.
const GAP: f32 = 4.0;
/// The minimap takes at most this part of the width (grid + minimap).
const MAX_PART: f32 = 0.25;
/// Width of the search and bookmark marks on the edges.
const EDGE_MARK: f32 = 4.0;
/// Height of a line of the minimap, gap included: with few rows they aren't
/// stretched to fill it, and with many they still can be told apart.
const MIN_LINE: f32 = 2.0;
const MAX_LINE: f32 = 4.0;
/// Thickness of the text of a line, at most.
const MAX_INK: f32 = 2.0;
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
        let (min, max) = (*MINIMAP_WIDTHS.start(), *MINIMAP_WIDTHS.end());
        let width = self.settings.minimap_width.clamp(min, max);
        // Without room for it, the minimap isn't shown.
        if !self.settings.show_minimap || area.width() * MAX_PART < width {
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
        self.minimap_edge_ui(ui, area, split);
    }

    /// Left edge of the minimap (at `split`), dragged to change its width.
    fn minimap_edge_ui(&mut self, ui: &egui::Ui, area: Rect, split: f32) {
        // A little over the minimap too: the gap alone is hard to hit.
        let edge = Rect::from_x_y_ranges(split - GAP..=split + 2.0, area.y_range());
        let resp = ui
            .interact(edge, ui.id().with("minimap_edge"), Sense::drag())
            .on_hover_and_drag_cursor(egui::CursorIcon::ResizeHorizontal);
        if resp.dragged()
            && let Some(p) = resp.interact_pointer_pos()
        {
            // Never so wide that it would be hidden.
            let (min, max) = (*MINIMAP_WIDTHS.start(), *MINIMAP_WIDTHS.end());
            let max = max.min(area.width() * MAX_PART).max(min);
            let width = area.right() - p.x - GAP / 2.0;
            self.settings.minimap_width = width.round().clamp(min, max.floor());
        }
        if resp.drag_stopped() {
            settings::save_settings(&self.settings);
        }
        if resp.hovered() || resp.dragged() {
            let stroke = ui.style().interact(&resp).fg_stroke;
            ui.painter()
                .vline(split - GAP / 2.0, area.y_range(), stroke);
        }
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
        if tab.update_minimap_tones(Duration::from_millis(15)) {
            ctx.request_repaint();
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 2.0, c_bg);
        let n = tab.visible_len();
        if n == 0 {
            return;
        }
        let bands = tab.minimap_bands((rect.height() / MIN_LINE).max(1.0) as usize);
        let line_h = (rect.height() / bands.len().max(1) as f32).min(MAX_LINE);
        // The rows take only the height they need.
        let map = MapGeometry {
            rect: rect.with_max_y(rect.top() + line_h * bands.len() as f32),
            n,
        };
        let inner = rect.shrink2(egui::vec2(EDGE_MARK + 1.0, 0.0));
        let ink = (line_h - 1.0).clamp(1.0, MAX_INK);
        // A single mesh: there may be thousands of words.
        let mut mesh = Mesh::default();
        for (k, band) in bands.iter().enumerate() {
            let color = match band.tone {
                Tone::Error => c_err,
                Tone::Warn => c_warn,
                Tone::Other => c_other,
            };
            let y0 = (rect.top() + k as f32 * line_h).round();
            let mut word = |from: u8, to: u8| {
                let x0 = inner.left() + f32::from(from);
                let x1 = (inner.left() + f32::from(to)).min(inner.right());
                if x0 < x1 {
                    let word = Rect::from_x_y_ranges(x0..=x1, y0..=y0 + ink);
                    mesh.add_colored_rect(word, color);
                }
            };
            for &(from, to) in &band.words {
                word(from, to);
            }
            // An ERROR or WARN without message is also seen.
            if band.words.is_empty() && band.tone != Tone::Other {
                word(0, 3);
            }
        }
        painter.add(Shape::mesh(mesh));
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
            tab.select_pos(pos_at((p.y - map.rect.top()) / map.rect.height(), map.n));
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
