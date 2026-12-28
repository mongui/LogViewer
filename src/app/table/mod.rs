//! The log grid of the active tab: rows, columns, selection, bookmarks,
//! zoom, wrapping of the last column and Follow tail.

mod cells;

use std::time::{Duration, Instant};

use egui::Color32;
use egui_extras::{Column, TableBuilder, TableRow};
use regex::Regex;

use super::modal::{cancel_button, modal};
use super::{LogViewerApp, bookmark_colors, file_key, style};
use crate::config::settings;
use crate::i18n::{t, tf};
use crate::log::filter::{self, Severity};
use crate::tab::Tab;
pub(super) use cells::cell_job;
use cells::{CellAction, CellLook, CellMenu, cell_lines, grid_cell};
#[cfg(test)]
pub(super) use cells::{DEFAULT_LOOK, highlighted_job};

/// Padding of the cells.
const CELL_PADDING: egui::Vec2 = egui::vec2(6.0, 4.0);

/// Font metrics and level colors of the grid in a frame.
struct GridStyle {
    font_size: f32,
    family: egui::FontFamily,
    /// Row height.
    row_h: f32,
    /// Height of each extra line of a multiline record.
    line_h: f32,
    error: Color32,
    warn: Color32,
    info: Color32,
    debug: Color32,
}

impl GridStyle {
    fn font(&self) -> egui::FontId {
        egui::FontId::new(self.font_size, self.family.clone())
    }

    /// Color of a level cell (`None` = the grid's text color).
    fn level_color(&self, level: &str) -> Option<Color32> {
        match Severity::of(level) {
            Severity::Error => Some(self.error),
            Severity::Warn => Some(self.warn),
            Severity::Debug => Some(self.debug),
            Severity::Info => Some(self.info),
            Severity::Other => None,
        }
    }
}

/// Interactions with the rows collected while drawing them. They are applied
/// after the table, so the table closures don't need to borrow the app.
#[derive(Default)]
struct GridEvents {
    /// Click on a normal cell: (store index, column).
    clicked: Option<(usize, usize)>,
    /// Line selection through the numbers column: click (visible position
    /// + modifiers), drag start and row under the cursor while dragging.
    line_click: Option<usize>,
    line_press: Option<usize>,
    line_drag_to: Option<usize>,
    line_menu: Option<usize>,
    /// Double click: copy that text.
    copy_now: Option<String>,
    /// Action requested from the context menu of a cell.
    cell_action: Option<CellAction>,
    /// Width of the last column (before the cell takes it), to measure the
    /// wrapping.
    new_last_width: Option<f32>,
    /// First and last visible positions drawn (the rows on screen).
    drawn: Option<(usize, usize)>,
}

/// Everything needed to draw the grid rows of a tab in a frame.
struct RowPainter<'a> {
    tab: &'a Tab,
    /// Visible columns (indices into `compiled.columns`).
    vis: &'a [usize],
    style: &'a GridStyle,
    look: CellLook,
    highlight: Option<&'a Regex>,
    bm_colors: &'a [Color32; 5],
    mods: egui::Modifiers,
    /// Last visible column, wrapped if `wrap`.
    last_col: Option<usize>,
    level_col: Option<usize>,
    wrap: bool,
    has_file: bool,
    npp: bool,
}

impl RowPainter<'_> {
    /// Height of visible row `pos`: multiline records (and wrapped last
    /// cells) are as tall as their lines.
    fn row_height(&self, pos: usize) -> f32 {
        let tab = self.tab;
        let lines = tab
            .visible_row(pos)
            .and_then(|idx| {
                // With wrapping: the lines already split (if not measured
                // yet, the text's).
                let wrapped = tab.view.wrap_lines.get(idx).filter(|_| self.wrap);
                let r = tab.store.row(idx)?;
                let lines = wrapped
                    .map_or(r.line_count(), |&n| (n as usize).max(r.line_count()))
                    // Truncated cells: their lines + the notice line.
                    .min(self.look.max_lines.max(1) + 1);
                // Long lines split by the character limit.
                let split = tab
                    .view
                    .cell_lines
                    .get(idx)
                    .filter(|_| self.look.max_chars > 0);
                Some(split.map_or(lines, |&n| lines.max(n as usize)))
            })
            .unwrap_or(1)
            .max(1);
        self.style.row_h + (lines - 1) as f32 * self.style.line_h
    }

    fn row(&self, mut row: TableRow<'_, '_>, ev: &mut GridEvents) {
        let tab = self.tab;
        let pos = row.index();
        ev.drawn = Some(
            ev.drawn
                .map_or((pos, pos), |(a, b)| (a.min(pos), b.max(pos))),
        );
        let Some((store_idx, r)) = tab
            .visible_row(pos)
            .and_then(|idx| Some((idx, tab.store.row(idx)?)))
        else {
            return;
        };
        let line_sel = tab.selected_lines.contains(&store_idx);
        let bookmark = tab.bookmark_of(store_idx);
        let menu = CellMenu {
            row: store_idx,
            line: r.raw(),
            has_file: self.has_file,
            sel_lines: if line_sel {
                tab.selected_lines.len()
            } else {
                0
            },
            npp: self.npp,
            bookmark,
            colors: self.bm_colors,
        };
        let number = format!("{}", r.line() + 1);
        row.col(|ui| {
            let resp = grid_cell(
                ui,
                line_sel,
                egui::RichText::new(&number).monospace(),
                egui::Sense::click_and_drag(),
                self.style.row_h,
                false,
            );
            // Bookmark: color strip on the left of the number.
            if let Some(color) = bookmark.and_then(|c| self.bm_colors.get(c as usize)) {
                let bar =
                    egui::Rect::from_min_size(resp.rect.min, egui::vec2(4.0, resp.rect.height()));
                ui.painter()
                    .rect_filled(resp.rect, 2.0, color.gamma_multiply(0.25));
                ui.painter().rect_filled(bar, 1.0, *color);
            }
            if resp.clicked() {
                ev.line_click = Some(pos);
            }
            if resp.drag_started() && !self.mods.shift && !self.mods.ctrl {
                ev.line_press = Some(pos);
            }
            // While dragging, the row under the cursor doesn't get hover: its
            // rectangle is checked.
            if tab.line_drag && ui.rect_contains_pointer(resp.rect) {
                ev.line_drag_to = Some(pos);
            }
            if resp.double_clicked() {
                ev.copy_now = Some(r.raw().to_string());
            }
            menu.show(&resp, &number, &mut ev.cell_action);
            if resp.secondary_clicked() && !line_sel {
                ev.line_menu = Some(pos);
            }
        });
        for &ci in self.vis {
            let cell = r.cell(ci);
            row.col(|ui| {
                let level_color = if Some(ci) == self.level_col {
                    self.style.level_color(cell)
                } else {
                    None
                };
                let base = egui::TextFormat {
                    font_id: egui::TextStyle::Button.resolve(ui.style()),
                    // No color of its own: the grid's (or the selection's),
                    // see `grid_cell`.
                    color: level_color.unwrap_or(Color32::PLACEHOLDER),
                    italics: !r.matched,
                    ..Default::default()
                };
                let text = cell_job(cell, base, self.highlight, self.look);
                let wrapped = self.wrap && Some(ci) == self.last_col;
                if wrapped && !ui.is_sizing_pass() {
                    ev.new_last_width = Some(ui.available_width());
                }
                let selected = line_sel || tab.selected_cell == Some((store_idx, ci));
                let resp = grid_cell(
                    ui,
                    selected,
                    text,
                    egui::Sense::click(),
                    self.style.row_h,
                    wrapped,
                );
                if resp.clicked() {
                    ev.clicked = Some((store_idx, ci));
                }
                if resp.double_clicked() {
                    ev.copy_now = Some(cell.to_string());
                }
                menu.show(&resp, cell, &mut ev.cell_action);
                // Right click on a selected line: the selection is kept to
                // copy it.
                if resp.secondary_clicked() && !line_sel {
                    ev.clicked = Some((store_idx, ci));
                }
            });
        }
    }
}

/// Grid columns: `#`, then the visible ones. `autosize`: column (table
/// index, `usize::MAX` = every column) to autosize this frame.
fn add_columns<'a>(
    mut builder: TableBuilder<'a>,
    tab: &Tab,
    vis: &[usize],
    wrap: bool,
    autosize: Option<usize>,
) -> TableBuilder<'a> {
    let auto_all = autosize == Some(usize::MAX);
    builder = builder.column(Column::auto().auto_size_this_frame(auto_all || autosize == Some(0)));
    for (k, &c) in vis.iter().enumerate() {
        let col = &tab.compiled.columns[c];
        let last = k + 1 == vis.len();
        let column = if last && wrap {
            // With wrapping: it takes the remaining width and the text is
            // split instead of widening the column.
            Column::remainder().at_least(220.0).clip(true)
        } else if last {
            // Last visible: as wide as its content (horizontal scroll) and at
            // least 220px.
            Column::auto_with_initial_suggestion(600.0)
                .at_least(220.0)
                .resizable(true)
        } else {
            let w = if col.eq_ignore_ascii_case("timestamp") {
                160.0
            } else {
                110.0
            };
            Column::initial(w).resizable(true).clip(true)
        };
        builder = builder.column(column.auto_size_this_frame(auto_all || autosize == Some(k + 1)));
    }
    builder
}

impl LogViewerApp {
    pub(super) fn table_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.grid_zoom(ui, ctx);
        let style = self.grid_style(ctx);
        let i = self.active;
        // Wrapping of the last visible column (Preferences).
        let wrap = self.settings.wrap_last_col;
        let last_col = {
            let tab = &self.tabs[i];
            (0..tab.compiled.columns.len())
                .rev()
                .find(|&c| !tab.column_hidden(c))
        };
        if wrap
            && let Some(col) = last_col
            && self.update_wrap_lines(ctx, i, col, style.font(), Duration::from_millis(15))
        {
            ctx.request_repaint();
        }
        let uid = self.tabs[i].uid;
        let vis = self.tabs[i].visible_columns();
        if self.update_cell_lines(i, &vis, Duration::from_millis(15)) {
            ctx.request_repaint();
        }
        // Double click on the right edge of a column: autosize. egui_extras
        // 0.36 tries it but looks for the handle with another id and never
        // detects it, so it is read here with the right id (the table's
        // `state_id`). It lasts two frames: one to measure the content and
        // another one to apply it.
        // Autosize every column when opening (Preferences), as soon as
        // loading has finished and there are rows to measure.
        {
            let tab = &mut self.tabs[i];
            if tab.view.pending_autofit && !tab.is_loading() && tab.visible_len() > 0 {
                tab.view.pending_autofit = false;
                tab.view.autosize = Some((usize::MAX, 2));
            }
        }
        let autosize = self.tabs[i].view.autosize.take();
        let mut next_autosize = autosize
            .filter(|(_, frames)| *frames > 1)
            .map(|(c, f)| (c, f - 1));
        let mods = ctx.input(|inp| inp.modifiers);
        let follow = self.tabs[i].follow_tail;
        // With the mouse button down on the grid (dragging the bar) the view
        // isn't stuck to the end and Follow tail isn't touched: otherwise,
        // near the end egui stuck it to the bottom, the drag unstuck it and
        // the grid "vibrated". Only presses starting on the grid count: a
        // click on the tabs or the top bar isn't a drag.
        let table_rect = ui.max_rect();
        let dragging = ctx.input(|inp| {
            inp.pointer.any_down()
                && inp
                    .pointer
                    .press_origin()
                    .is_some_and(|pos| table_rect.contains(pos))
        });
        // Mouse wheel over the grid: the scroll continuing in the next frames
        // (smooth scrolling) also counts as the user's.
        let wheel = ctx.input(|inp| {
            inp.smooth_scroll_delta.y != 0.0
                && inp
                    .pointer
                    .hover_pos()
                    .is_some_and(|pos| table_rect.contains(pos))
        });
        if wheel {
            self.tabs[i].view.user_scroll_frames = 20;
        }
        let user_scrolling = self.tabs[i].view.user_scroll_frames > 0;
        // With Follow tail, while the view isn't at the bottom (it was just
        // checked or lines arrive) the current last row is targeted every
        // frame: a single jump fell short if lines arrived during the
        // animation.
        let jump = {
            let tab = &self.tabs[i];
            follow
                && tab.visible_len() > 0
                && (tab.view.scroll_to_bottom_req || !tab.view.at_bottom)
                && !dragging
                && !user_scrolling
        };
        // Go to line (Ctrl+L), unless jumping to the end.
        let scroll_to = if jump {
            None
        } else {
            self.tabs[i].view.scroll_to_pos.take()
        };
        let highlight = filter::search_regex(&self.tabs[i].filter);
        let bm_colors = bookmark_colors(&self.settings);
        let painter = RowPainter {
            tab: &self.tabs[i],
            vis: &vis,
            style: &style,
            look: CellLook {
                max_lines: self.settings.max_cell_lines,
                max_chars: self.settings.max_cell_chars,
                highlight: style::rgb(self.settings.search_highlight),
            },
            highlight: highlight.as_ref(),
            bm_colors: &bm_colors,
            mods,
            last_col,
            level_col: self.tabs[i].compiled.level_column(),
            wrap,
            has_file: self.tabs[i].current_file.is_some(),
            npp: !self.settings.notepadpp_path.trim().is_empty(),
        };
        let mut events = GridEvents::default();
        let mut column_change: Option<(String, bool)> = None;
        // Horizontal scroll: the last column grows up to its content and may
        // exceed the window width.
        let out = egui::ScrollArea::horizontal()
            .id_salt(("log_hscroll", uid))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Denser than the rest of the UI: as many rows as possible.
                ui.spacing_mut().interact_size.y = style.row_h;
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.spacing_mut().button_padding = CELL_PADDING;
                // Grid font (Preferences): normal text, buttons (cells) and
                // the line number.
                for (text_style, font) in ui.style_mut().text_styles.iter_mut() {
                    match text_style {
                        egui::TextStyle::Body | egui::TextStyle::Button => {
                            font.size = style.font_size;
                            font.family = style.family.clone();
                        }
                        egui::TextStyle::Monospace => font.size = style.font_size,
                        _ => {}
                    }
                }
                let salt = ("log_table", uid);
                let state_id = ui.id().with(egui::IdSalt::new(salt));
                for c in 0..=vis.len() {
                    let id = state_id.with("resize_column").with(c);
                    if ctx.read_response(id).is_some_and(|r| r.double_clicked()) {
                        next_autosize = Some((c, 2));
                    }
                }
                let builder = TableBuilder::new(ui)
                    // Own state per tab (scroll and column widths): with the
                    // default id every tab shared the same one.
                    .id_salt(salt)
                    .striped(true)
                    .resizable(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .min_scrolled_height(0.0)
                    // Jumps (`scroll_to_row`) animated or at once (Preferences).
                    .animate_scrolling(self.settings.animated_scroll)
                    // Takes the whole width even with narrow columns:
                    // otherwise the wheel didn't scroll over the gap on the
                    // right.
                    .auto_shrink([false, false])
                    // Stuck to the end only while already at the bottom: if
                    // the user scrolls up manually, egui unsticks it and stops
                    // stealing the scroll.
                    .stick_to_bottom(follow && !dragging);
                let mut builder =
                    add_columns(builder, painter.tab, &vis, wrap, autosize.map(|(c, _)| c));
                if jump {
                    builder = builder.scroll_to_row(
                        painter.tab.visible_len().saturating_sub(1),
                        Some(egui::Align::BOTTOM),
                    );
                } else if let Some(pos) = scroll_to {
                    builder = builder.scroll_to_row(pos, Some(egui::Align::Center));
                }
                builder
                    .header(style.row_h + 2.0, |mut header| {
                        let mut names = vec!["#".to_string()];
                        names.extend(vis.iter().map(|&c| painter.tab.compiled.columns[c].clone()));
                        for name in names {
                            let (_, resp) = header.col(|ui| {
                                ui.strong(&name);
                            });
                            // Right click on the header: hide/show columns. It
                            // stays open to change several in a row.
                            let resp = resp.interact(egui::Sense::click());
                            egui::Popup::context_menu(&resp)
                                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                                .show(|ui| {
                                    if let Some(ch) = self.columns_menu_ui(ui) {
                                        column_change = Some(ch);
                                    }
                                });
                        }
                    })
                    .body(|body| {
                        let rows = painter.tab.visible_len();
                        // Multiline records: each row as tall as its lines. If
                        // there are none, fixed rows (cheaper with millions of
                        // rows).
                        let tall = painter.tab.store.has_multiline()
                            || wrap
                            || painter.tab.view.cell_lines_tall;
                        if tall {
                            let heights = (0..rows).map(|p| painter.row_height(p));
                            body.heterogeneous_rows(heights, |row| painter.row(row, &mut events));
                        } else {
                            body.rows(style.row_h, rows, |row| painter.row(row, &mut events));
                        }
                    })
            })
            .inner;
        if let Some(w) = events.new_last_width
            && (w - self.tabs[i].view.last_col_width).abs() > 0.5
        {
            self.tabs[i].view.last_col_width = w;
            ctx.request_repaint();
        }
        self.tabs[i].view.autosize = next_autosize;
        if next_autosize.is_some() {
            ctx.request_repaint();
        }
        if let Some((name, hide)) = column_change {
            self.set_column_hidden(&name, hide);
        }
        self.tabs[i].view.on_screen = events.drawn;
        self.apply_grid_events(ctx, i, &vis, events, mods);
        self.tabs[i].view.scroll_to_bottom_req = false;
        let offset_y = out.state.offset.y;
        let no_need_to_scroll = out.content_size.y <= out.inner_rect.height() + 1.0;
        // Margin of a row and a half: after the last row there is the spacing
        // between rows, so jumping to it doesn't reach the exact edge.
        let at_bottom = no_need_to_scroll
            || offset_y + out.inner_rect.height() >= out.content_size.y - style.row_h * 1.5;
        self.tabs[i].sync_follow_tail(offset_y, at_bottom, user_scrolling, dragging);
    }

    /// Ctrl+wheel over the grid: zoom of its font (the same preference as
    /// the font size in Preferences, and saved the same way).
    fn grid_zoom(&mut self, ui: &egui::Ui, ctx: &egui::Context) {
        let zoom = ctx.input(|i| i.zoom_delta());
        if zoom != 1.0
            && self.settings.wheel_zoom
            && ctx
                .input(|i| i.pointer.hover_pos())
                .is_some_and(|pos| ui.max_rect().contains(pos))
        {
            let (lo, hi) = self.font_range();
            let size = (self.settings.grid_font_size * zoom).clamp(lo, hi);
            if (size - self.settings.grid_font_size).abs() > f32::EPSILON {
                self.settings.grid_font_size = size;
                settings::save_settings(&self.settings);
            }
        }
    }

    fn grid_style(&self, ctx: &egui::Context) -> GridStyle {
        // Grid row height. Cells use the same minimum widget height: if it
        // were bigger (buttons are 24), the table computes the total height
        // wrongly and the scroll "vibrates" when reaching the end.
        let (lo, hi) = self.font_range();
        let font_size = self.settings.grid_font_size.clamp(lo, hi);
        let row_h = (font_size + 7.5).round();
        let family = if self.settings.grid_monospace {
            egui::FontFamily::Monospace
        } else {
            egui::FontFamily::Proportional
        };
        // Height of each extra line of a multiline record: how much the text
        // advances per line with the grid font, measured as is (not rounded:
        // the error would add up once per line).
        let line_h = ctx.fonts_mut(|f| {
            let font = egui::FontId::new(font_size, family.clone());
            let one = f.layout_no_wrap("A".into(), font.clone(), Color32::WHITE);
            let two = f.layout_no_wrap("A\nA".into(), font, Color32::WHITE);
            two.size().y - one.size().y
        });
        let lc = self.settings.level_colors;
        GridStyle {
            font_size,
            family,
            row_h,
            line_h,
            error: style::rgb(lc.error),
            warn: style::rgb(lc.warn),
            info: style::rgb(lc.info),
            debug: style::rgb(lc.debug),
        }
    }

    /// Applies the clicks, selections, copies and menu actions of the grid.
    fn apply_grid_events(
        &mut self,
        ctx: &egui::Context,
        i: usize,
        vis: &[usize],
        ev: GridEvents,
        mods: egui::Modifiers,
    ) {
        let tab = &mut self.tabs[i];
        if let Some(c) = ev.clicked {
            // Click on a normal cell: there are no selected lines any more.
            tab.clear_line_selection();
            tab.selected_cell = Some(c);
        }
        if let Some(pos) = ev.line_click {
            tab.click_line(pos, mods.command, mods.shift);
        }
        if let Some(pos) = ev.line_menu {
            tab.click_line(pos, false, false);
        }
        if let Some(pos) = ev.line_press {
            tab.click_line(pos, false, false);
            tab.line_drag = true;
        }
        if tab.line_drag {
            if let Some(pos) = ev.line_drag_to {
                tab.select_line_range(pos, false);
            }
            if !ctx.input(|inp| inp.pointer.primary_down()) {
                tab.line_drag = false;
            }
        }
        if let Some(text) = ev.copy_now {
            tab.copy_to_clipboard(ctx, text, "status.copied_content");
        }
        match ev.cell_action {
            Some(CellAction::CopyCell(text)) => {
                tab.copy_to_clipboard(ctx, text, "status.copied_cell");
            }
            Some(CellAction::CopyLine(text)) => {
                tab.copy_to_clipboard(ctx, text, "status.copied_line");
            }
            Some(CellAction::CopyLines) => self.copy_selected_lines(ctx),
            Some(CellAction::CopyTable(fmt)) => {
                if let Some((text, n)) = tab.selected_lines_table(vis, fmt) {
                    ctx.copy_text(text);
                    tab.status = tf("status.copied_table", &[&n]);
                }
            }
            Some(CellAction::DeleteLine(row)) => {
                self.confirm_delete_line = Some((tab.uid, row));
            }
            Some(CellAction::OpenInNotepadpp(row)) => self.open_in_notepadpp(row),
            Some(CellAction::Bookmark(row, color)) => self.set_bookmark(row, color),
            None => {}
        }
    }

    /// Wrapping of the last column: measures (with the grid font and the
    /// column width of the previous frame) how many lines each row takes,
    /// for the row heights. Measures at most `budget` per frame; returns
    /// whether work is left.
    fn update_wrap_lines(
        &mut self,
        ctx: &egui::Context,
        i: usize,
        col: usize,
        font: egui::FontId,
        budget: Duration,
    ) -> bool {
        let start = Instant::now();
        let pad = CELL_PADDING.x;
        // Same cell truncation as in the grid (the color doesn't change the
        // height).
        let look = CellLook {
            max_lines: self.settings.max_cell_lines,
            max_chars: self.settings.max_cell_chars,
            highlight: Color32::TRANSPARENT,
        };
        let tab = &mut self.tabs[i];
        let width = (tab.view.last_col_width - 2.0 * pad).max(20.0);
        if tab.view.last_col_width <= 0.0 {
            return false;
        }
        let key = (
            width.round() as u32 ^ ((look.max_chars as u32) << 16),
            font.size.to_bits(),
            matches!(font.family, egui::FontFamily::Monospace),
            tab.store.epoch,
            col,
        );
        if tab.view.wrap_key != Some(key) {
            tab.view.wrap_key = Some(key);
            tab.view.wrap_lines.clear();
        }
        // The last measure is repeated: an append may have joined lines to
        // it.
        tab.view.wrap_lines.pop();
        let base = egui::TextFormat {
            font_id: font,
            ..Default::default()
        };
        while tab.view.wrap_lines.len() < tab.store.len() {
            let Some(r) = tab.store.row(tab.view.wrap_lines.len()) else {
                break;
            };
            let mut job = cell_job(r.cell(col), base.clone(), None, look);
            job.wrap.max_width = width;
            let rows = ctx.fonts_mut(|f| f.layout_job(job)).rows.len();
            tab.view
                .wrap_lines
                .push(rows.clamp(1, u16::MAX as usize) as u16);
            if start.elapsed() >= budget {
                break;
            }
        }
        tab.view.wrap_lines.len() < tab.store.len()
    }

    /// Character limit per line (Preferences): measures how many lines each
    /// row takes once the long lines of its visible cells are split, for the
    /// row heights. Measures at most `budget` per frame; returns whether work
    /// is left.
    fn update_cell_lines(&mut self, i: usize, vis: &[usize], budget: Duration) -> bool {
        let start = Instant::now();
        let look = CellLook {
            max_lines: self.settings.max_cell_lines,
            max_chars: self.settings.max_cell_chars,
            highlight: Color32::TRANSPARENT,
        };
        let tab = &mut self.tabs[i];
        let view = &mut tab.view;
        if look.max_chars == 0 {
            view.cell_lines.clear();
            view.cell_lines_key = None;
            view.cell_lines_tall = false;
            return false;
        }
        let key = (
            tab.store.epoch,
            look.max_chars,
            look.max_lines,
            vis.to_vec(),
        );
        if view.cell_lines_key.as_ref() != Some(&key) {
            view.cell_lines_key = Some(key);
            view.cell_lines.clear();
            view.cell_lines_tall = false;
        }
        // The last measure is repeated: an append may have joined lines to
        // it.
        view.cell_lines.pop();
        while view.cell_lines.len() < tab.store.len() {
            let Some(r) = tab.store.row(view.cell_lines.len()) else {
                break;
            };
            let lines = vis
                .iter()
                .map(|&c| cell_lines(r.cell(c), look))
                .max()
                .unwrap_or(1);
            view.cell_lines_tall |= lines > 1;
            view.cell_lines
                .push(lines.clamp(1, u16::MAX as usize) as u16);
            if start.elapsed() >= budget {
                break;
            }
        }
        view.cell_lines.len() < tab.store.len()
    }

    // ---------- bookmarks ----------

    /// Saved bookmarks of the file of tab `i`.
    pub(super) fn load_bookmarks(&mut self, i: usize) {
        let marks = self.tabs[i]
            .current_file
            .as_ref()
            .and_then(|p| self.settings.bookmarks.get(&file_key(p)))
            .cloned()
            .unwrap_or_default();
        self.tabs[i].bookmarks = marks;
    }

    /// Sets or removes the bookmark of row `row` of the active tab and saves
    /// it (per file) in `settings.json`.
    pub(super) fn set_bookmark(&mut self, row: usize, color: Option<u8>) {
        let tab = &mut self.tabs[self.active];
        tab.set_bookmark(row, color);
        let Some(path) = &tab.current_file else {
            return;
        };
        let key = file_key(path);
        if tab.bookmarks.is_empty() {
            self.settings.bookmarks.remove(&key);
        } else {
            self.settings.bookmarks.insert(key, tab.bookmarks.clone());
        }
        settings::save_settings(&self.settings);
    }

    // ---------- copying and going to a line ----------

    /// Copies the selected lines of the active tab (the ones the filter
    /// leaves visible), one per line.
    pub(super) fn copy_selected_lines(&mut self, ctx: &egui::Context) {
        let tab = self.active_tab_mut();
        if let Some((text, n)) = tab.selected_lines_text() {
            ctx.copy_text(text);
            tab.status = tf("status.copied_lines", &[&n]);
        }
    }

    /// "Go to line" modal: physical line number of the file; Enter or Go
    /// jump to it.
    pub(super) fn goto_line_ui(&mut self, ctx: &egui::Context) {
        let Some(mut text) = self.goto_line.take() else {
            return;
        };
        let (mut go, mut cancel) = (false, false);
        let total = self.active_tab().store.lines();
        let m = modal("goto_line_modal", t("goto.title"), 360.0).show(ctx, |ui| {
            ui.label(tf("goto.label", &[&total]));
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let resp = ui
                .add(style::input(&mut text).desired_width(f32::INFINITY))
                .on_hover_text(t("tip.goto_input"));
            resp.request_focus();
            // Digits only.
            text.retain(|c| c.is_ascii_digit());
            if enter && (resp.has_focus() || resp.lost_focus()) {
                go = true;
            }
            rust_ui::dialog_footer(ui, |ui| {
                if ui
                    .add_enabled_ui(!text.is_empty(), |ui| {
                        rust_ui::primary_button(ui, t("goto.go"))
                    })
                    .inner
                    .on_hover_text(t("tip.goto_go"))
                    .clicked()
                {
                    go = true;
                }
                cancel = cancel_button(ui);
            });
        });
        if go && let Ok(line) = text.parse::<u64>() {
            let tab = self.active_tab_mut();
            tab.status = tab.go_to_line(line);
        } else if !(cancel || m.should_close()) {
            self.goto_line = Some(text);
        }
    }
}
