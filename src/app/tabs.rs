//! Tabs: creating, moving and closing them, and the tab strip.

use super::{LogViewerApp, icons, style};
use crate::config::settings;
use crate::i18n::t;
use crate::tab::Tab;

/// Responses of a tab of the strip.
struct TabButton {
    /// The whole tab.
    rect: egui::Rect,
    /// Its name: receives the clicks and drags of the tab.
    name: egui::Response,
    close: egui::Response,
}

/// A tab of the strip, drawn as those of `rust_ui::tabs` (which have no ✕ and
/// can't be dragged). `unseen`: new lines since it was last looked at.
fn tab_button_ui(ui: &mut egui::Ui, tab: &Tab, selected: bool, unseen: bool) -> TabButton {
    let mut title = tab.title();
    if tab.is_filtering() || tab.is_loading() {
        title.push('…');
    }
    if unseen {
        title = format!("{} {title}", icons::DOT);
    }
    let tab_id = ui.id().with(("tab", tab.uid));
    let hovered = ui.ctx().read_response(tab_id).is_some_and(|r| r.hovered());
    let v = ui.visuals().clone();
    let (fill, color) = if selected {
        (v.extreme_bg_color, v.strong_text_color())
    } else if hovered {
        (v.widgets.hovered.weak_bg_fill, v.weak_text_color())
    } else {
        (v.faint_bg_color, v.weak_text_color())
    };
    let rounding = egui::CornerRadius {
        nw: 7,
        ne: 7,
        sw: 0,
        se: 0,
    };
    let frame = egui::Frame::new()
        .fill(fill)
        .corner_radius(rounding)
        .inner_margin(egui::Margin {
            left: 18,
            right: 8,
            top: 2,
            bottom: 2,
        });
    let shown = frame.show(ui, |ui| {
        // Name and ✕ vertically centered and with the same height in every
        // tab (otherwise they inherited the bottom alignment of the strip and
        // didn't match).
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            // The height of the ✕ (the controls'), right from the start: the
            // centering is computed with the row height when placing the name.
            ui.set_min_height(ui.spacing().interact_size.y);
            ui.spacing_mut().item_spacing.x = 4.0;
            let text = egui::RichText::new(title).color(color);
            let name = ui
                .add(
                    egui::Label::new(text)
                        .selectable(false)
                        // Dragging the name reorders.
                        .sense(egui::Sense::click_and_drag()),
                )
                .on_hover_text(match &tab.current_file {
                    Some(p) => p.display().to_string(),
                    None => t("tabs.empty_tip"),
                });
            // Narrow button: little side padding.
            ui.spacing_mut().button_padding.x = 2.0;
            let close = ui
                .add(
                    egui::Button::new("")
                        .frame_when_inactive(false)
                        .min_size(egui::vec2(18.0, 18.0)),
                )
                .on_hover_text(t("tabs.close_tip"));
            // The ✕, at the height of the letters of the name.
            let y = name.rect.center().y + style::letters_offset(ui);
            style::paint_icon(
                ui,
                icons::CLOSE,
                13.0,
                ui.style().interact(&close).text_color(),
                egui::pos2(close.rect.center().x, y),
            );
            (name, close)
        })
        .inner
    });
    let rect = shown.response.rect;
    let (name, close) = shown.inner;
    // For the hover color of the box (next frame).
    ui.interact(rect, tab_id, egui::Sense::hover());
    if selected {
        let border = v.widgets.noninteractive.bg_stroke;
        let sides = (rect.top() + 6.0)..=rect.bottom();
        ui.painter().vline(rect.left(), sides.clone(), border);
        ui.painter().vline(rect.right(), sides, border);
        let bar = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), 3.0));
        ui.painter()
            .rect_filled(bar, rounding, style::theme(ui).accent);
    }
    TabButton { rect, name, close }
}

/// While a tab is being dragged, a line marks where it will be dropped.
/// Returns that position (index of the tab it will go before).
fn drop_indicator_ui(ui: &egui::Ui, tab_rects: &[egui::Rect], pointer: egui::Pos2) -> usize {
    let to = tab_rects
        .iter()
        .filter(|r| r.center().x < pointer.x)
        .count();
    let x = match tab_rects.get(to) {
        Some(r) => r.left() - 1.0,
        None => tab_rects.last().map_or(0.0, |r| r.right() + 1.0),
    };
    if let Some(first) = tab_rects.first() {
        ui.painter().vline(
            x,
            first.y_range(),
            egui::Stroke::new(3.0, style::theme(ui).accent),
        );
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    to
}

impl LogViewerApp {
    /// Creates an empty tab inheriting the regex of the active one, and
    /// activates it.
    pub(super) fn spawn_tab_like_active(&mut self) {
        let i = self.active;
        let mut nt = Tab::new(self.tabs[i].compiled.clone());
        nt.profile_id = self.tabs[i].profile_id;
        self.tabs.push(nt);
        self.active = self.tabs.len() - 1;
    }

    /// Moves tab `from` so that it ends up before the one now at `to` (`to` =
    /// number of tabs: at the end). The active tab stays active.
    pub(super) fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() {
            return;
        }
        let to = if to > from { to - 1 } else { to }.min(self.tabs.len() - 1);
        if to == from {
            return;
        }
        let active_uid = self.tabs[self.active].uid;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = self.tab_index(active_uid).unwrap_or(0);
    }

    /// Closes tab `idx`. Never leaves zero tabs: closing the last one
    /// replaces it with an empty one.
    pub(super) fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            let (compiled, profile_id) = (self.tabs[0].compiled.clone(), self.tabs[0].profile_id);
            self.tabs[0] = Tab::new(compiled);
            self.tabs[0].profile_id = profile_id;
            self.active = 0;
            return;
        }
        self.tabs.remove(idx);
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        } else if idx < self.active {
            self.active -= 1;
        }
    }

    /// Tab strip, with the Histogram, Filters and Minimap buttons on the right.
    /// The line below separates them from the content, except under the
    /// active tab.
    pub(super) fn tabs_strip_ui(&mut self, ui: &mut egui::Ui) {
        let mut active_x = egui::Rangef::NOTHING;
        // Everything aligned at the bottom: the tabs touch the line.
        let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        let strip =
            ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Max), |ui| {
                // Room on the right for the Histogram, Filters and Minimap buttons.
                let toggle_w = 210.0;
                let mut clicked_tab: Option<usize> = None;
                let mut close_idx: Option<usize> = None;
                let mut open_empty = false;
                // Reordering by dragging: tab rectangles, drag starting and the
                // position where it would be dropped.
                let mut tab_rects: Vec<egui::Rect> = Vec::new();
                let mut drag_start: Option<usize> = None;
                let mut drop_at: Option<usize> = None;
                let pointer = ui.input(|i| i.pointer.hover_pos());
                egui::ScrollArea::horizontal()
                    .max_width((ui.available_width() - toggle_w).max(50.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        // Top (Min), not bottom: with `Max` egui places each tab at
                        // the bottom of the row as it grows, and the first one was
                        // higher. They all have the same height, so aligned at the
                        // top they are aligned at the bottom too.
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            for (i, tab) in self.tabs.iter().enumerate() {
                                let selected = i == self.active;
                                // Dot: new lines since it was last looked at.
                                let unseen = self.settings.show_activity_dot
                                    && !selected
                                    && tab.has_unseen_lines();
                                let b = tab_button_ui(ui, tab, selected, unseen);
                                tab_rects.push(b.rect);
                                if selected {
                                    // Only the part not scrolled out of view.
                                    active_x = b.rect.intersect(ui.clip_rect()).x_range();
                                }
                                if b.name.drag_started() {
                                    drag_start = Some(i);
                                }
                                if b.close.clicked() {
                                    close_idx = Some(i);
                                }
                                if b.name.clicked() {
                                    clicked_tab = Some(i);
                                }
                                // Middle button (wheel) on the name: closes.
                                if b.name.middle_clicked() {
                                    close_idx = Some(i);
                                }
                                if b.name.double_clicked() && tab.current_file.is_none() {
                                    clicked_tab = Some(i);
                                    open_empty = true;
                                }
                                ui.add_space(2.0);
                            }
                            if let (Some(_), Some(pos)) = (self.tab_drag, pointer) {
                                drop_at = Some(drop_indicator_ui(ui, &tab_rects, pos));
                            }
                        });
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.strip_toggles_ui(ui);
                });
                if let Some(i) = clicked_tab {
                    self.active = i;
                }
                if drag_start.is_some() {
                    self.tab_drag = drag_start;
                }
                // On release, the tab moves to its new place.
                if let Some(from) = self.tab_drag
                    && !ui.input(|i| i.pointer.primary_down())
                {
                    self.tab_drag = None;
                    if let Some(to) = drop_at {
                        self.move_tab(from, to);
                    }
                }
                if open_empty {
                    self.open_dialog();
                }
                if let Some(i) = close_idx {
                    self.close_tab(i);
                }
            });
        let y = strip.response.rect.bottom() + 0.5;
        let line = ui.visuals().widgets.noninteractive.bg_stroke;
        let full = ui.max_rect().x_range();
        if active_x.span() > 0.0 {
            ui.painter().hline(full.min..=active_x.min, y, line);
            ui.painter().hline(active_x.max..=full.max, y, line);
        } else {
            ui.painter().hline(full, y, line);
        }
    }

    /// Buttons on the right of the strip: show/hide the minimap, the filters
    /// block and the histogram of the active tab (from right to left). Each one
    /// has its icon and an arrow; the tooltip tells what it is.
    fn strip_toggles_ui(&mut self, ui: &mut egui::Ui) {
        // The minimap is on the right: its arrow points to that side.
        let icon = if self.settings.show_minimap {
            icons::CHEVRON_RIGHT
        } else {
            icons::CHEVRON_LEFT
        };
        if style::icon_arrow_button(ui, icons::MINIMAP, icon)
            .on_hover_text(t("tabs.minimap_tip"))
            .clicked()
        {
            self.settings.show_minimap = !self.settings.show_minimap;
            settings::save_settings(&self.settings);
        }
        let icon = if self.settings.show_controls {
            icons::EXPAND_LESS
        } else {
            icons::EXPAND_MORE
        };
        if style::icon_arrow_button(ui, icons::FILTER, icon)
            .on_hover_text(t("tabs.controls_tip"))
            .clicked()
        {
            self.settings.show_controls = !self.settings.show_controls;
            settings::save_settings(&self.settings);
        }
        let tab = &mut self.tabs[self.active];
        let icon = if tab.show_histogram {
            icons::EXPAND_LESS
        } else {
            icons::EXPAND_MORE
        };
        if style::icon_arrow_button(ui, icons::HISTOGRAM, icon)
            .on_hover_text(t("tabs.histogram_tip"))
            .clicked()
        {
            tab.show_histogram = !tab.show_histogram;
        }
    }
}
