//! Tree of frequent logs: folder and log rows, context menus, inline rename
//! and reordering by drag & drop.

use std::path::{Path, PathBuf};

use super::super::{LogViewerApp, icons, style};
use crate::config::favorites::{self, FavNode};
use crate::i18n::{t, tf};

/// Drag & drop payload of the tree: dragged nodes (one, or all the selected
/// ones), in the order they are shown in the tree.
#[derive(Debug, Clone)]
struct FavDrag {
    ids: Vec<u64>,
}

impl FavDrag {
    /// The dragged nodes except `target` (dropping a node on itself does
    /// nothing).
    fn except(&self, target: u64) -> Vec<u64> {
        self.ids
            .iter()
            .copied()
            .filter(|&id| id != target)
            .collect()
    }
}

/// Vertical fraction (0.0 top, 1.0 bottom) of the drop point inside the
/// target row. Decides before/after/inside.
fn drop_fraction(ctx: &egui::Context, rect: &egui::Rect) -> f32 {
    ctx.pointer_interact_pos()
        .map(|pos| (pos.y - rect.top()) / rect.height().max(1.0))
        .unwrap_or(0.5)
}

/// Marks where the dragged node would land: a line above/below the row
/// (reorder) or a box (inside a folder). No row background.
fn paint_drop_hint(ui: &egui::Ui, rect: egui::Rect, frac: f32, folder: bool) {
    // On a colored panel (`Theme::bar`) the accent wouldn't be visible.
    let theme = style::theme(ui);
    let color = theme.bar.map_or(theme.accent, |bar| bar.text);
    let stroke = egui::Stroke::new(2.0, color);
    let painter = ui.painter();
    if folder && (0.33..=0.66).contains(&frac) {
        painter.rect_stroke(rect, 4.0, stroke, egui::StrokeKind::Inside);
    } else {
        let y = if frac < if folder { 0.33 } else { 0.5 } {
            rect.top()
        } else {
            rect.bottom()
        };
        painter.hline(rect.x_range(), y, stroke);
    }
}

/// Action requested from the context menu or the keyboard on a row.
enum FavAction {
    None,
    Open,
    /// Open every log of a folder.
    OpenAll,
    Rename,
    Remove,
}

impl LogViewerApp {
    /// The tree, filling the available height of the panel.
    pub(super) fn fav_tree_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // More compact rows than the theme's (30 px instead of 42),
                // with most of the space inside the item.
                let spacing = ui.spacing_mut();
                spacing.interact_size.y = 28.0;
                spacing.item_spacing.y = 2.0;
                spacing.button_padding = egui::vec2(10.0, 4.0);
                let root_ids: Vec<u64> = self.favorites.roots.iter().map(|n| n.id()).collect();
                for id in root_ids {
                    self.fav_node_ui(ui, ctx, id);
                }
                // The remaining space down to the bottom: dropping here moves
                // to the root.
                let rest = ui.allocate_response(
                    egui::vec2(ui.available_width(), ui.available_height().max(12.0)),
                    egui::Sense::hover(),
                );
                if rest.dnd_hover_payload::<FavDrag>().is_some() {
                    paint_drop_hint(ui, rest.rect, 0.0, false);
                }
                if let Some(p) = rest.dnd_release_payload::<FavDrag>()
                    && self.favorites.move_many_into(&p.ids, None) > 0
                {
                    self.fav_saved_msg(t("fav.moved_root"));
                }
            });
    }

    /// Draggable tree row with a wide threshold: the dnd payload is only
    /// built after moving the pointer >12px from the press, so click and
    /// double click work even with a shaky hand.
    fn fav_draggable_label(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        id: u64,
        selected: bool,
        label: String,
        tip: String,
    ) -> egui::Response {
        // If the name doesn't fit in the panel width, it is cut with "…"
        // instead of taking several lines (the tooltip shows the full path).
        let resp = ui
            .scope(|ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                ui.selectable_label(selected, label.clone())
            })
            .inner
            .on_hover_text(tip);
        let fav = &mut self.fav;
        // 1. Capture the origin in the first frame of the press on the row.
        let press_started = resp.is_pointer_button_down_on()
            || (resp.hovered() && ctx.input(|i| i.pointer.primary_pressed()));
        if press_started
            && fav.press.is_none()
            && let Some(pos) = ctx.input(|i| i.pointer.hover_pos())
        {
            fav.press = Some((id, pos));
        }
        // 2. If the press started on this row and the cursor already moved
        // >12px away with the button still down, build the drag payload.
        if let Some((press_id, origin)) = fav.press
            && press_id == id
            && ctx.input(|i| i.pointer.primary_down())
        {
            let far_enough = ctx
                .input(|i| i.pointer.hover_pos())
                .is_some_and(|pos| origin.distance(pos) > 12.0);
            if far_enough && fav.dragging != Some(id) {
                fav.dragging = Some(id);
                // Dragging a row of the multiple selection moves all of them.
                fav.drag_ids = if fav.is_selected(id) && !fav.multi.is_empty() {
                    fav.selection_in_order(&self.favorites)
                } else {
                    vec![id]
                };
                fav.drag_label = if fav.drag_ids.len() > 1 {
                    tf("fav.drag_many", &[&fav.drag_ids.len()])
                } else {
                    label
                };
            }
        }
        // 3. Publish the payload every frame while the drag lasts so that the
        // target rows see it and receive it on drop.
        if fav.dragging == Some(id) {
            egui::DragAndDrop::set_payload(
                ctx,
                FavDrag {
                    ids: fav.drag_ids.clone(),
                },
            );
        }
        resp
    }

    /// Draws a tree node by id (without holding borrows of the tree, so it
    /// can be changed by drops and renames during the same frame).
    pub(in crate::app) fn fav_node_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, id: u64) {
        enum Kind {
            Folder {
                name: String,
                collapsed: bool,
                children: Vec<u64>,
            },
            Log {
                alias: String,
                path: PathBuf,
                exists: bool,
            },
        }
        let kind = match self.favorites.find(id) {
            Some(FavNode::Folder {
                name,
                collapsed,
                children,
                ..
            }) => Kind::Folder {
                name: name.clone(),
                collapsed: *collapsed,
                children: children.iter().map(|n| n.id()).collect(),
            },
            Some(FavNode::Log { favorite, .. }) => Kind::Log {
                alias: favorite.display_name().to_string(),
                path: favorite.path_buf(),
                exists: favorite.exists(),
            },
            None => return,
        };
        match kind {
            Kind::Log {
                alias,
                path,
                exists,
            } => self.fav_log_ui(ui, ctx, id, &alias, &path, exists),
            Kind::Folder {
                name,
                collapsed,
                children,
            } => self.fav_folder_ui(ui, ctx, id, &name, collapsed, &children),
        }
    }

    fn fav_log_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        id: u64,
        alias: &str,
        path: &Path,
        exists: bool,
    ) {
        let label = if exists {
            alias.to_string()
        } else {
            format!("{alias}  {}", icons::WARNING)
        };
        let selected = self.fav.is_selected(id);
        let path_tip = path.display().to_string();
        let resp = self.fav_draggable_label(ui, ctx, id, selected, label, path_tip);
        if resp.clicked() {
            let mods = ctx.input(|i| i.modifiers);
            self.fav
                .click_log(&self.favorites, id, mods.command, mods.shift);
            self.fav.renaming = None;
        }
        if resp.double_clicked() {
            self.open_fav_path(id, path);
        }
        match self.fav_menus(&resp, ctx, id, false) {
            FavAction::Open => self.open_fav_path(id, path),
            FavAction::OpenAll => {}
            FavAction::Rename => self.fav_begin_rename(id, alias),
            FavAction::Remove => self.request_remove_favorite(id),
            FavAction::None => {}
        }
        self.fav_rename_ui(ui, ctx, id);
        // Dropping on a log: top half = before, bottom half = after.
        let frac = drop_fraction(ctx, &resp.rect);
        if resp
            .dnd_hover_payload::<FavDrag>()
            .is_some_and(|p| !p.except(id).is_empty())
        {
            paint_drop_hint(ui, resp.rect, frac, false);
        }
        if let Some(p) = resp.dnd_release_payload::<FavDrag>() {
            let ids = p.except(id);
            let moved = if ids.is_empty() {
                0
            } else if frac < 0.5 {
                self.favorites.move_many_before(&ids, id)
            } else {
                self.favorites.move_many_after(&ids, id)
            };
            if moved > 0 {
                self.fav_saved_msg(tf("fav.moved_near", &[&alias]));
            }
        }
    }

    fn fav_folder_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        id: u64,
        name: &str,
        collapsed: bool,
        children: &[u64],
    ) {
        let arrow = if collapsed {
            icons::CHEVRON_RIGHT
        } else {
            icons::EXPAND_MORE
        };
        let selected = self.fav.is_selected(id);
        let count = children.len();
        ui.horizontal(|ui| {
            // Name right next to the arrow (the normal spacing put them far
            // apart).
            ui.spacing_mut().item_spacing.x = 2.0;
            // Square and as tall as the folder name (drawn with the controls'
            // height): without the side padding of normal buttons.
            let toggle =
                style::flat_icon_button(ui, arrow).on_hover_text(t("tip.fav_toggle_folder"));
            if toggle.clicked() {
                self.favorites.set_collapsed(id, !collapsed);
                favorites::save_favorites(&self.favorites);
            }
            let label = format!("{name} ({count})");
            let resp = self.fav_draggable_label(ui, ctx, id, selected, label, t("fav.folder_tip"));
            if resp.clicked() {
                self.fav.selected = Some(id);
                self.fav.multi.clear();
                self.fav.renaming = None;
            }
            if resp.double_clicked() {
                self.favorites.set_collapsed(id, !collapsed);
                favorites::save_favorites(&self.favorites);
            }
            match self.fav_menus(&resp, ctx, id, true) {
                FavAction::Open => {}
                FavAction::OpenAll => self.open_fav_folder(id),
                FavAction::Rename => self.fav_begin_rename(id, name),
                FavAction::Remove => self.request_remove_favorite(id),
                FavAction::None => {}
            }
            // Dropping on a folder: top/bottom thirds = reorder, center =
            // move inside.
            let frac = drop_fraction(ctx, &resp.rect);
            if resp
                .dnd_hover_payload::<FavDrag>()
                .is_some_and(|p| !p.except(id).is_empty())
            {
                paint_drop_hint(ui, resp.rect, frac, true);
            }
            if let Some(p) = resp.dnd_release_payload::<FavDrag>() {
                let ids = p.except(id);
                let (moved, msg) = if ids.is_empty() {
                    (0, String::new())
                } else if frac < 0.33 {
                    (
                        self.favorites.move_many_before(&ids, id),
                        tf("fav.moved_before", &[&name]),
                    )
                } else if frac > 0.66 {
                    (
                        self.favorites.move_many_after(&ids, id),
                        tf("fav.moved_after", &[&name]),
                    )
                } else {
                    (
                        self.favorites.move_many_into(&ids, Some(id)),
                        tf("fav.moved_into", &[&name]),
                    )
                };
                if moved > 0 {
                    self.fav_saved_msg(msg);
                }
            }
        });
        self.fav_rename_ui(ui, ctx, id);
        if !collapsed {
            ui.indent(("favindent", id), |ui| {
                for cid in children {
                    self.fav_node_ui(ui, ctx, *cid);
                }
            });
        }
    }

    /// Context menu + F2/Delete of a row. Returns the requested action (the
    /// caller runs it, avoiding crossed borrows).
    fn fav_menus(
        &mut self,
        resp: &egui::Response,
        ctx: &egui::Context,
        id: u64,
        is_folder: bool,
    ) -> FavAction {
        let mut act = FavAction::None;
        resp.context_menu(|ui| {
            rust_ui::menu_style(ui);
            if !is_folder
                && ui
                    .button(t("fav.menu_open"))
                    .on_hover_text(t("tip.fav_open"))
                    .clicked()
            {
                act = FavAction::Open;
                ui.close();
            }
            if is_folder
                && ui
                    .button(t("fav.menu_open_all"))
                    .on_hover_text(t("tip.fav_open_all"))
                    .clicked()
            {
                act = FavAction::OpenAll;
                ui.close();
            }
            let rename_txt = if is_folder {
                t("fav.menu_rename_folder")
            } else {
                t("fav.menu_rename_alias")
            };
            if ui
                .button(rename_txt)
                .on_hover_text(t("tip.fav_rename"))
                .clicked()
            {
                act = FavAction::Rename;
                ui.close();
            }
            if ui
                .button(t("fav.menu_remove"))
                .on_hover_text(t("tip.fav_remove"))
                .clicked()
            {
                act = FavAction::Remove;
                ui.close();
            }
        });
        // Keyboard only if the row is selected, the last press was inside the
        // panel (Del on the table must not touch the favorites) and no name
        // is being edited (so that typing Del in the editor doesn't delete
        // the node) nor another removal being confirmed.
        if self.fav.selected == Some(id)
            && self.fav.tree_active
            && self.fav.confirm_remove.is_none()
            && self.fav.renaming != Some(id)
            && !ctx.egui_wants_keyboard_input()
            && ctx.input(|inp| inp.key_pressed(egui::Key::F2) || inp.key_pressed(egui::Key::Delete))
        {
            if ctx.input(|inp| inp.key_pressed(egui::Key::F2)) {
                act = FavAction::Rename;
            } else {
                act = FavAction::Remove;
            }
        }
        act
    }

    fn fav_begin_rename(&mut self, id: u64, current: &str) {
        self.fav.select(Some(id));
        self.fav.renaming = Some(id);
        self.fav.name_buf = current.to_string();
    }

    /// Inline name/alias editor (Enter/OK confirms, Esc/X cancels).
    fn fav_rename_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, id: u64) {
        if self.fav.renaming != Some(id) {
            return;
        }
        let mut done = false;
        let mut cancel = false;
        ui.scope(|ui| {
            // The field keeps the normal colors on a colored panel.
            *ui.visuals_mut() = ctx.global_style().visuals.clone();
            ui.add(style::input(&mut self.fav.name_buf).desired_width(f32::INFINITY))
                .on_hover_text(t("tip.fav_rename_input"));
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            done = true;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        ui.horizontal(|ui| {
            if ui
                .small_button(t("fav.ok"))
                .on_hover_text(t("tip.fav_rename_ok"))
                .clicked()
            {
                done = true;
            }
            if ui
                .small_button(t("fav.cancel_x"))
                .on_hover_text(t("tip.fav_rename_cancel"))
                .clicked()
            {
                cancel = true;
            }
        });
        if done {
            let name = self.fav.name_buf.trim().to_string();
            if self.favorites.rename(id, &name) {
                self.fav_saved_msg(tf("fav.renamed", &[&name]));
            }
            self.fav.renaming = None;
        } else if cancel {
            self.fav.renaming = None;
        }
    }
}
