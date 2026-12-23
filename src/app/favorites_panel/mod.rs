//! Frequent logs panel: state, adding and removing nodes, selection, and the
//! panel itself with its modals. The tree rows and their drag & drop are in
//! `tree`.

mod tree;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::modal::{Confirm, ConfirmModal, modal_title, movable_modal};
use super::{LogViewerApp, icons, style};
use crate::config::favorites::{self, FavNode, Favorite, FavoritesFile};
use crate::config::settings;
use crate::i18n::{t, tf};

/// State of the frequent logs panel: selection, inline rename, drag & drop
/// and pending confirmations.
#[derive(Default)]
pub(super) struct FavPanel {
    /// Selected tree node (id). Valid for logs and folders.
    pub(super) selected: Option<u64>,
    /// Logs selected besides `selected` (Ctrl+click / Shift+click).
    multi: BTreeSet<u64>,
    /// Node being renamed inline.
    renaming: Option<u64>,
    /// Text of the inline rename editor and of the "New folder" modal.
    pub(super) name_buf: String,
    /// "New folder" modal visible.
    pub(super) show_folder_modal: bool,
    /// Drag in progress in the tree (id) and label for the preview. The
    /// payload is only built after moving >12px: this way a double click
    /// doesn't become a drag because of mouse jitter.
    dragging: Option<u64>,
    drag_label: String,
    /// Nodes being dragged (see `tree::FavDrag`).
    drag_ids: Vec<u64>,
    /// Press in progress on a row: (id, initial position).
    press: Option<(u64, egui::Pos2)>,
    /// Rectangle of the panel in the last frame (`None` if hidden) and
    /// whether the last press fell inside it: F2/Del only act on the tree in
    /// that case (not when pressed with the focus on the table).
    pub(super) panel_rect: Option<egui::Rect>,
    pub(super) tree_active: bool,
    /// Node waiting for confirmation in the "Remove from favorites" modal.
    confirm_remove: Option<u64>,
}

fn is_log(favorites: &FavoritesFile, id: u64) -> bool {
    matches!(favorites.find(id), Some(FavNode::Log { .. }))
}

impl FavPanel {
    /// Selects `id` as the main node. If it was already part of the multiple
    /// selection, that one is kept; otherwise it is the only selected one.
    pub(super) fn select(&mut self, id: Option<u64>) {
        if !id.is_some_and(|id| self.is_selected(id)) {
            self.multi.clear();
        }
        if let Some(prev) = self.selected
            && id.is_some_and(|id| self.multi.remove(&id))
        {
            self.multi.insert(prev);
        }
        self.selected = id;
    }

    /// Is the node selected (the main one or one of the multiple
    /// selection)?
    pub(super) fn is_selected(&self, id: u64) -> bool {
        self.selected == Some(id) || self.multi.contains(&id)
    }

    /// Whole selection in tree order.
    pub(super) fn selection_in_order(&self, favorites: &FavoritesFile) -> Vec<u64> {
        favorites
            .visible_order()
            .into_iter()
            .filter(|&id| self.is_selected(id))
            .collect()
    }

    /// Click on a log: alone, Ctrl (adds/removes) or Shift (range of visible
    /// logs from the selected one).
    pub(super) fn click_log(
        &mut self,
        favorites: &FavoritesFile,
        id: u64,
        ctrl: bool,
        shift: bool,
    ) {
        let anchor = self.selected.filter(|&a| is_log(favorites, a));
        if shift && let Some(anchor) = anchor {
            let order = favorites.visible_order();
            let (Some(a), Some(b)) = (
                order.iter().position(|&x| x == anchor),
                order.iter().position(|&x| x == id),
            ) else {
                return;
            };
            let (from, to) = (a.min(b), a.max(b));
            let range: Vec<u64> = order[from..=to]
                .iter()
                .copied()
                .filter(|&x| is_log(favorites, x))
                .collect();
            if !ctrl {
                self.multi.clear();
            }
            self.multi
                .extend(range.into_iter().filter(|&x| x != anchor));
        } else if ctrl && anchor.is_some() {
            let mut all = self.selection_in_order(favorites);
            if let Some(pos) = all.iter().position(|&x| x == id) {
                all.remove(pos);
                self.selected = all.first().copied();
            } else {
                all.push(id);
                self.selected = Some(id);
            }
            self.multi = all
                .into_iter()
                .filter(|&x| Some(x) != self.selected)
                .collect();
        } else {
            self.selected = Some(id);
            self.multi.clear();
        }
    }

    /// Updates the drag and press state with this frame's pointer input: a
    /// release ends any press or drag of the tree, and a press decides
    /// whether the tree has the keyboard (with the previous frame's panel
    /// rectangle).
    pub(super) fn track_pointer(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.pointer.any_released()) {
            self.dragging = None;
            self.press = None;
        }
        if ctx.input(|i| i.pointer.any_pressed()) {
            let pos = ctx.input(|i| i.pointer.interact_pos());
            self.tree_active = self
                .panel_rect
                .zip(pos)
                .is_some_and(|(rect, pos)| rect.contains(pos));
        }
    }

    /// Floating preview of the dragged node (next to the cursor).
    pub(super) fn drag_preview_ui(&self, ctx: &egui::Context) {
        if let Some(drag_id) = self.dragging
            && let Some(pos) = ctx.pointer_interact_pos()
        {
            egui::Area::new(egui::Id::new(("favdragtip", drag_id)))
                .order(egui::Order::Tooltip)
                .fixed_pos(pos + egui::vec2(14.0, 16.0))
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.label(&self.drag_label);
                    });
                });
        }
    }
}

impl LogViewerApp {
    // ---------- adding ----------

    fn add_favorite_dialog(&mut self) {
        if let Some(paths) = rfd::FileDialog::new().pick_files() {
            self.add_favorites(&paths);
        }
    }

    /// Adds several logs to the favorites (dialog or dropped files).
    pub(super) fn add_favorites(&mut self, paths: &[PathBuf]) {
        let mut added = 0;
        for path in paths {
            let before = self.favorites.count_logs();
            self.add_favorite(path);
            if self.favorites.count_logs() > before {
                added += 1;
            }
        }
        if paths.len() > 1 {
            self.active_tab_mut().status = tf("fav.added_many", &[&added, &paths.len()]);
        }
    }

    /// Target folder for new nodes: the selected folder, or the parent of the
    /// selected log, or the root (`None`).
    fn fav_add_target(&self) -> Option<u64> {
        let sel = self.fav.selected?;
        match self.favorites.find(sel) {
            Some(FavNode::Folder { .. }) => Some(sel),
            Some(FavNode::Log { .. }) => self.favorites.locate(sel)?.0,
            None => None,
        }
    }

    fn add_favorite(&mut self, path: &Path) {
        if self.favorites.contains_path(path) {
            self.active_tab_mut().status = t("fav.already");
            return;
        }
        // No profile assigned: it opens with the default profile until the
        // user chooses one for it (see `sync_fav_profile`).
        let target = self.fav_add_target();
        let id = self.favorites.alloc_id();
        self.favorites.push_into(
            target,
            FavNode::Log {
                id,
                favorite: Favorite::new(path),
            },
        );
        self.fav.select(Some(id));
        favorites::save_favorites(&self.favorites);
        self.active_tab_mut().status = tf("fav.added", &[&path.display()]);
    }

    fn add_folder_named(&mut self, name: &str) {
        let target = self.fav_add_target();
        let id = self.favorites.alloc_id();
        self.favorites.push_into(
            target,
            FavNode::Folder {
                id,
                name: name.to_string(),
                collapsed: false,
                children: Vec::new(),
            },
        );
        self.fav.select(Some(id));
        self.fav.renaming = None;
        favorites::save_favorites(&self.favorites);
        self.active_tab_mut().status = tf("fav.folder_created", &[&name]);
    }

    // ---------- removing ----------

    /// Asks for confirmation before removing the node (see
    /// `confirm_remove_ui`).
    fn request_remove_favorite(&mut self, id: u64) {
        self.fav.select(Some(id));
        self.fav.renaming = None;
        self.fav.confirm_remove = Some(id);
    }

    /// Removes the node (with its whole subtree for a folder). Only after
    /// confirming.
    fn remove_favorite(&mut self, id: u64) {
        if let Some(node) = self.favorites.remove(id) {
            let msg = tf("fav.removed", &[&node.label()]);
            self.active_tab_mut().status = msg;
            // If a tab had that favorite open (or a log of the removed
            // folder), unlink it.
            for tab in &mut self.tabs {
                if tab.open_fav_id.is_some_and(|fid| node.contains(fid)) {
                    tab.open_fav_id = None;
                }
            }
            if self.fav.selected.is_some_and(|sel| node.contains(sel)) {
                self.fav.selected = None;
            }
            self.fav.multi.retain(|&m| !node.contains(m));
        }
        self.fav.renaming = None;
        favorites::save_favorites(&self.favorites);
    }

    /// Saves the favorites and shows `msg` in the status bar of the active
    /// tab.
    fn fav_saved_msg(&mut self, msg: String) {
        favorites::save_favorites(&self.favorites);
        self.active_tab_mut().status = msg;
    }

    // ---------- opening ----------

    /// Opens every log of folder `id` (also those in its subfolders), each
    /// one with its profile. The ones that no longer exist are skipped.
    pub(super) fn open_fav_folder(&mut self, id: u64) {
        let ids = self.favorites.logs_under(id);
        let mut opened = 0;
        for fid in &ids {
            let exists = self
                .favorites
                .favorite(*fid)
                .is_some_and(|f| f.path_buf().is_file());
            if exists {
                self.open_favorite(*fid);
                opened += 1;
            }
        }
        self.active_tab_mut().status = tf("fav.opened_all", &[&opened, &ids.len()]);
    }

    fn open_fav_path(&mut self, id: u64, path: &Path) {
        if path.is_file() {
            if !self.offer_rotated(path, Some(id)) {
                self.open_favorite(id);
            }
        } else {
            self.active_tab_mut().status = tf("fav.not_found", &[&path.display()]);
        }
    }

    // ---------- panel and modals ----------

    /// Left side panel with the frequent logs (when shown). Saves its width
    /// when resizing ends.
    pub(super) fn favorites_side_panel_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.settings.show_favorites {
            self.fav.panel_rect = None;
            self.fav.tree_active = false;
            return;
        }
        let panel = egui::Panel::left("favorites_panel")
            .resizable(true)
            .default_size(self.settings.favorites_width)
            .show(ui, |ui| self.favorites_panel_ui(ui, ctx));
        self.fav.panel_rect = Some(panel.response.rect);
        // Saves the width when resizing ends (when the mouse is released).
        let width = panel.response.rect.width().round();
        if (width - self.settings.favorites_width).abs() >= 1.0
            && !ctx.input(|i| i.pointer.any_down())
        {
            self.settings.favorites_width = width;
            settings::save_settings(&self.settings);
        }
    }

    fn favorites_panel_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading(t("fav.title"));
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(icons::with(icons::NOTE_ADD, &t("fav.add_log")))
                .on_hover_text(t("tip.fav_add_log"))
                .clicked()
            {
                self.add_favorite_dialog();
            }
            if ui
                .button(icons::with(icons::NEW_FOLDER, &t("fav.add_folder")))
                .on_hover_text(t("tip.fav_add_folder"))
                .clicked()
            {
                self.fav.show_folder_modal = true;
                self.fav.name_buf.clear();
            }
            let remove = egui::Button::new(icons::with(icons::DELETE, &t("fav.remove")));
            if ui
                .add_enabled(self.fav.selected.is_some(), remove)
                .on_hover_text(t("tip.fav_remove_selected"))
                .clicked()
                && let Some(id) = self.fav.selected
            {
                self.request_remove_favorite(id);
            }
        });
        ui.separator();
        if self.favorites.is_empty() {
            ui.label(t("fav.empty"));
        }
        self.fav_tree_ui(ui, ctx);
    }

    /// "New folder" modal.
    pub(super) fn folder_modal_ui(&mut self, ctx: &egui::Context) {
        if !self.fav.show_folder_modal {
            return;
        }
        let mut create = false;
        let mut cancel = false;
        let m = movable_modal("new_folder_modal").show(ctx, |ui| {
            modal_title(ui, t("fav.new_folder_title"));
            ui.label(t("fav.new_folder_label"));
            // Enter is read before drawing the field: the TextEdit consumes
            // it when losing focus and afterwards it no longer shows as
            // pressed.
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let resp = ui
                .add(style::input(&mut self.fav.name_buf))
                .on_hover_text(t("tip.folder_name"));
            if enter && (resp.has_focus() || resp.lost_focus()) {
                create = true;
            }
            resp.request_focus();
            let empty = self.fav.name_buf.trim().is_empty();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!empty, egui::Button::new(t("fav.create")))
                    .on_hover_text(t("tip.folder_create"))
                    .clicked()
                {
                    create = true;
                }
                if ui
                    .button(t("common.cancel"))
                    .on_hover_text(t("tip.cancel"))
                    .clicked()
                {
                    cancel = true;
                }
            });
            if empty {
                ui.small(t("fav.name_needed"));
            }
        });
        if create {
            let name = self.fav.name_buf.trim().to_string();
            if !name.is_empty() {
                self.add_folder_named(&name);
                self.fav.show_folder_modal = false;
            }
        } else if cancel || m.should_close() {
            self.fav.show_folder_modal = false;
        }
    }

    /// "Remove from favorites" confirmation.
    pub(super) fn confirm_remove_ui(&mut self, ctx: &egui::Context) {
        let Some(id) = self.fav.confirm_remove else {
            return;
        };
        let question = match self.favorites.find(id) {
            Some(FavNode::Folder { name, .. }) => tf(
                "fav.remove_folder_q",
                &[name, &self.favorites.count_logs_under(id)],
            ),
            Some(FavNode::Log { favorite, .. }) => {
                tf("fav.remove_log_q", &[&favorite.display_name()])
            }
            None => {
                self.fav.confirm_remove = None;
                return;
            }
        };
        let answer = ConfirmModal {
            id: "confirm_remove_modal",
            title: t("fav.remove_title"),
            confirm: t("fav.remove_confirm"),
            confirm_tip: t("tip.fav_remove_confirm"),
            max_width: None,
        }
        .show(ctx, |ui| {
            ui.label(question);
            ui.small(t("fav.files_kept"));
        });
        match answer {
            Confirm::Yes => {
                self.fav.confirm_remove = None;
                self.remove_favorite(id);
            }
            Confirm::No => self.fav.confirm_remove = None,
            Confirm::Pending => {}
        }
    }
}
