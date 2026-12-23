//! Opening logs: from the dialog, the command line, another instance or
//! dropped files; `.gz` decompression; rotated series; and the progress
//! modal of slow openings.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::LogViewerApp;
use super::modal::{modal_title, movable_modal};
use crate::i18n::{t, tf};
use crate::log::gz;
use crate::platform::{instance, native_drop};

/// Log with rotated files next to it, waiting for the user's answer.
pub(super) struct PendingRotated {
    path: PathBuf,
    fav_id: Option<u64>,
    /// From oldest to newest.
    pub(super) siblings: Vec<PathBuf>,
}

/// Phases of the opening of a `.gz`.
pub(super) enum GzOpen {
    Decompressing {
        job: gz::GzJob,
        since: Instant,
    },
    /// Loading the decompressed copy in tab `uid`.
    Loading {
        uid: u64,
        since: Instant,
    },
}

/// Openings shorter than this don't show the progress modal (avoids
/// flickering with small logs).
pub(super) const GZ_MODAL_DELAY: Duration = Duration::from_millis(300);

impl LogViewerApp {
    /// Requests from other instances (single instance).
    pub(super) fn drain_instance_requests(&mut self, ctx: &egui::Context) {
        let mut focus = false;
        let mut files = Vec::new();
        while let Ok(req) = self.instance_rx.try_recv() {
            focus = true;
            if let instance::Request::Open(p) = req {
                files.push(p);
            }
        }
        if !files.is_empty() {
            self.open_cli_files(files);
        }
        if focus {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    /// Opens the logs received on the command line. If one was already open
    /// (restored session), only its tab is activated.
    pub(super) fn open_cli_files(&mut self, files: Vec<PathBuf>) {
        for path in files {
            // Absolute path: the session and the watcher don't depend on the
            // current directory.
            let path = std::fs::canonicalize(&path)
                .map(|p| strip_verbatim(&p))
                .unwrap_or(path);
            if !path.is_file() {
                self.active_tab_mut().status = tf(
                    "status.open_failed",
                    &[&path.display(), &t("status.cli_missing")],
                );
                continue;
            }
            if let Some(i) = self.tab_with_file(&path) {
                self.active = i;
                continue;
            }
            self.open_any(path);
        }
    }

    /// Tab that already has `path` open.
    fn tab_with_file(&self, path: &Path) -> Option<usize> {
        self.tabs
            .iter()
            .position(|t| t.current_file.as_deref() == Some(path))
    }

    /// No duplicates (Preferences): if `path` is already open, activates its
    /// tab and returns `true`.
    fn focus_if_open(&mut self, path: &Path) -> bool {
        if self.settings.allow_duplicate_tabs {
            return false;
        }
        match self.tab_with_file(path) {
            Some(i) => {
                self.active = i;
                self.tabs[i].status = tf("status.already_open", &[&path.display()]);
                true
            }
            None => false,
        }
    }

    /// Opens any log: `.gz` files are first decompressed in the background
    /// (see `pump_gz_open`).
    pub(super) fn open_any(&mut self, path: PathBuf) {
        // An open .gz is recognized by its decompressed copy (and this way a
        // copy in use isn't rewritten).
        if gz::is_gz(&path)
            && let Some(copy) = gz::copy_path(&path, &self.gz_root())
            && self.focus_if_open(&copy)
        {
            return;
        }
        if !gz::is_gz(&path) {
            self.open_path(path, None);
        } else if self.gz_open.is_some() {
            self.gz_queue.push_back(path);
        } else {
            self.gz_open = Some(GzOpen::Decompressing {
                job: gz::spawn_decompress(path, self.gz_root()),
                since: Instant::now(),
            });
        }
    }

    /// Opens a path: reuses the active tab if it is empty, otherwise creates
    /// a new one inheriting its regex. `fav_id` also applies the favorite's
    /// saved profile.
    pub(super) fn open_path(&mut self, path: PathBuf, fav_id: Option<u64>) {
        if self.focus_if_open(&path) {
            if fav_id.is_some() {
                self.fav.select(fav_id);
            }
            return;
        }
        let (profile_id, pattern) = fav_id
            .and_then(|id| self.favorites.favorite(id))
            .map(|f| (f.profile_id, f.pattern.clone()))
            .unwrap_or_default();
        let reuse = self
            .tabs
            .get(self.active)
            .map(|t| t.is_empty())
            .unwrap_or(true);
        if !reuse {
            self.spawn_tab_like_active();
        }
        let i = self.active;
        self.fav.select(fav_id);
        self.tabs[i].open_fav_id = fav_id;
        self.apply_saved_profile(i, profile_id, &pattern);
        self.prepare_tab(i);
        let notifier = self.notifier.clone();
        self.tabs[i].prefix = std::mem::take(&mut self.next_prefix);
        self.tabs[i].open_file(path, &notifier);
        self.load_hidden_columns(i);
        self.load_bookmarks(i);
    }

    /// Opens a favorite applying the profile saved with it.
    pub(super) fn open_favorite(&mut self, id: u64) {
        let Some(path) = self.favorites.favorite(id).map(|f| f.path_buf()) else {
            return;
        };
        if gz::is_gz(&path) {
            self.fav.select(Some(id));
            self.open_any(path);
        } else {
            self.open_path(path, Some(id));
        }
    }

    pub(super) fn open_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(t("dlg.logs"), &["log", "txt", "out", "err", "gz"])
            .add_filter(t("dlg.gz"), &["gz"])
            .add_filter(t("dlg.all"), &["*"])
            .pick_file()
            && !self.offer_rotated(&path, None)
        {
            self.open_any(path);
        }
    }

    // ---------- rotated series ----------

    /// If `path` has rotated files next to it (`app.log1`, `app.log2.gz`…),
    /// asks before opening it whether to load them too. Returns whether it
    /// did (then the log is opened when answering).
    pub(super) fn offer_rotated(&mut self, path: &Path, fav_id: Option<u64>) -> bool {
        if gz::is_gz(path) || self.pending_rotated.is_some() {
            return false;
        }
        // Preferences: 0 = ask, 1 = always load, 2 = never.
        if self.settings.rotated_mode == 2 {
            return false;
        }
        let siblings = gz::rotated_siblings(path);
        if siblings.is_empty() {
            return false;
        }
        let pending = PendingRotated {
            path: path.to_path_buf(),
            fav_id,
            siblings,
        };
        if self.settings.rotated_mode == 1 {
            self.open_series(pending, true);
        } else {
            self.pending_rotated = Some(pending);
        }
        true
    }

    /// Opens the log of `pending`; with `all`, preceded by its rotated files
    /// (the .gz ones are decompressed right away, as temporary copies).
    pub(super) fn open_series(&mut self, pending: PendingRotated, all: bool) {
        if all {
            let root = self.gz_root();
            let mut failed = 0;
            self.next_prefix = pending
                .siblings
                .iter()
                .filter_map(|p| {
                    if gz::is_gz(p) {
                        gz::decompress_now(p, &root)
                            .inspect_err(|_| failed += 1)
                            .ok()
                    } else {
                        Some(p.clone())
                    }
                })
                .collect();
            if failed > 0 {
                self.active_tab_mut().status = tf("rotated.failed", &[&failed]);
            }
        }
        match pending.fav_id {
            Some(fid) => self.open_favorite(fid),
            None => self.open_path(pending.path, None),
        }
    }

    /// Rotated series modal: load everything in one tab, only the log, or
    /// nothing.
    pub(super) fn rotated_modal_ui(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending_rotated else {
            return;
        };
        let name = pending
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let (mut all, mut only, mut cancel) = (false, false, false);
        let m = movable_modal("rotated_modal").show(ctx, |ui| {
            ui.set_max_width(520.0);
            modal_title(ui, t("rotated.title"));
            ui.add(
                egui::Label::new(tf("rotated.question", &[&pending.siblings.len(), &name])).wrap(),
            );
            egui::Frame::group(ui.style()).show(ui, |ui| {
                for p in pending.siblings.iter().take(8) {
                    ui.monospace(
                        p.file_name()
                            .map(|n| n.to_string_lossy())
                            .unwrap_or_default(),
                    );
                }
                if pending.siblings.len() > 8 {
                    ui.monospace(format!("… (+{})", pending.siblings.len() - 8));
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .button(t("rotated.load_all"))
                    .on_hover_text(t("tip.rotated_load_all"))
                    .clicked()
                {
                    all = true;
                }
                if ui
                    .button(t("rotated.only_this"))
                    .on_hover_text(t("tip.rotated_only_this"))
                    .clicked()
                {
                    only = true;
                }
                if ui
                    .button(t("common.cancel"))
                    .on_hover_text(t("tip.cancel"))
                    .clicked()
                {
                    cancel = true;
                }
            });
        });
        if !(all || only || cancel || m.should_close()) {
            return;
        }
        let Some(pending) = self.pending_rotated.take() else {
            return;
        };
        if cancel || (m.should_close() && !all && !only) {
            return;
        }
        self.open_series(pending, all);
    }

    // ---------- .gz opening and progress ----------

    /// Advances the opening of a `.gz` (and starts the next one in the queue
    /// when it ends). Returns whether it is still in progress.
    pub(super) fn pump_gz_open(&mut self) -> bool {
        let busy = self.pump_gz_step();
        if !busy && let Some(next) = self.gz_queue.pop_front() {
            self.open_any(next);
            return true;
        }
        busy
    }

    fn pump_gz_step(&mut self) -> bool {
        match self.gz_open.take() {
            None => false,
            Some(GzOpen::Decompressing { job, since }) => match job.try_finish() {
                None => {
                    self.gz_open = Some(GzOpen::Decompressing { job, since });
                    true
                }
                Some(Ok(out)) => {
                    self.open_path(out, None);
                    let tab = &self.tabs[self.active];
                    if tab.is_loading() {
                        self.gz_open = Some(GzOpen::Loading {
                            uid: tab.uid,
                            since,
                        });
                    }
                    true
                }
                Some(Err(e)) => {
                    self.active_tab_mut().status =
                        tf("status.gz_failed", &[&job.source.display(), &e]);
                    false
                }
            },
            Some(GzOpen::Loading { uid, since }) => {
                let loading = self
                    .tab_index(uid)
                    .is_some_and(|i| self.tabs[i].is_loading());
                if loading {
                    self.gz_open = Some(GzOpen::Loading { uid, since });
                }
                loading
            }
        }
    }

    /// Modal with a progress bar while a slow `.gz` (or large log) opens. It
    /// opens and closes by itself; its only button cancels.
    pub(super) fn load_modal_ui(&mut self, ctx: &egui::Context) {
        // A .gz has its two phases; otherwise, the background load of a large
        // log when opening it (the first tab doing it).
        let (title, label, progress, loading_tab) = match &self.gz_open {
            Some(GzOpen::Decompressing { job, since }) if since.elapsed() >= GZ_MODAL_DELAY => {
                (t("gz.title"), t("gz.decompressing"), job.progress(), None)
            }
            Some(GzOpen::Loading { uid, since }) if since.elapsed() >= GZ_MODAL_DELAY => {
                let p = self
                    .tab_index(*uid)
                    .and_then(|i| self.tabs[i].job_progress())
                    .unwrap_or(1.0);
                (t("gz.title"), t("gz.loading"), p, None)
            }
            Some(_) => return,
            None => {
                let Some((uid, progress)) = self.tabs.iter().find_map(|t| {
                    t.opening_progress()
                        .filter(|(since, _)| since.elapsed() >= GZ_MODAL_DELAY)
                        .map(|(_, p)| (t.uid, p))
                }) else {
                    return;
                };
                (t("load.title"), t("gz.loading"), progress, Some(uid))
            }
        };
        let mut cancel = false;
        movable_modal("load_progress_modal").show(ctx, |ui| {
            ui.set_width(380.0);
            modal_title(ui, title);
            ui.label(label);
            ui.add(
                egui::ProgressBar::new(progress)
                    .show_percentage()
                    .animate(true),
            );
            ui.add_space(4.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                if ui
                    .button(t("common.cancel"))
                    .on_hover_text(t("tip.cancel"))
                    .clicked()
                {
                    cancel = true;
                }
            });
        });
        if cancel {
            match loading_tab {
                Some(uid) => self.cancel_opening(uid),
                None => self.cancel_gz_open(),
            }
        }
    }

    /// Cancels the load of a large log when opening it: closes its tab (the
    /// read thread stops by itself when its channel is dropped).
    pub(super) fn cancel_opening(&mut self, uid: u64) {
        if let Some(idx) = self.tab_index(uid) {
            self.close_tab(idx);
            self.active_tab_mut().status = t("gz.cancelled");
        }
    }

    /// Cancels the opening of the `.gz`: stops the decompression or, if it
    /// was already loading, closes that tab and deletes the temporary copy.
    fn cancel_gz_open(&mut self) {
        match self.gz_open.take() {
            Some(GzOpen::Decompressing { job, .. }) => job.cancel(),
            Some(GzOpen::Loading { uid, .. }) => {
                if let Some(idx) = self.tab_index(uid) {
                    let copy = self.tabs[idx].current_file.clone();
                    // Dropping the tab drops its channel and the read thread
                    // stops by itself.
                    self.close_tab(idx);
                    if let Some(p) = copy {
                        let _ = std::fs::remove_file(p);
                    }
                }
            }
            None => return,
        }
        self.active_tab_mut().status = t("gz.cancelled");
    }

    // ---------- files dropped from Explorer ----------

    /// Files dropped at `pos`: on the favorites panel they are added to the
    /// list; anywhere else in the window they are opened. Folders are ignored.
    pub(super) fn handle_dropped(&mut self, dropped: Vec<PathBuf>, pos: Option<egui::Pos2>) {
        let on_favs = pos
            .zip(self.fav.panel_rect)
            .is_some_and(|(pos, rect)| rect.contains(pos));
        let files: Vec<PathBuf> = dropped.into_iter().filter(|p| p.is_file()).collect();
        if on_favs {
            self.add_favorites(&files);
        } else {
            for path in files {
                if self.offer_rotated(&path, None) {
                    continue;
                }
                self.open_any(path);
            }
        }
    }

    /// Files dragged from outside: highlights the target area while dragging
    /// and, on drop, adds them to the list on the favorites panel or opens
    /// them anywhere else in the window.
    pub(super) fn external_drop_ui(&mut self, ctx: &egui::Context) {
        // Windows: dropped files arrive through WM_DROPFILES with their exact
        // point.
        let ppp = ctx.pixels_per_point();
        for (files, (x, y)) in native_drop::take() {
            let pos = egui::pos2(x, y) / ppp;
            self.handle_dropped(files, Some(pos));
        }
        let (hovering, dropped) = ctx.input(|i| {
            let dropped: Vec<PathBuf> = i
                .raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect();
            (!i.raw.hovered_files.is_empty(), dropped)
        });
        if !hovering && dropped.is_empty() {
            return;
        }
        let screen = ctx.content_rect();
        let pos = ctx.input(|i| i.pointer.hover_pos());
        let on_favs = pos
            .zip(self.fav.panel_rect)
            .is_some_and(|(pos, rect)| rect.contains(pos));
        if !dropped.is_empty() {
            self.handle_dropped(dropped, pos);
            return;
        }
        // While dragging: winit doesn't report the movements, so repaint to
        // follow the cursor.
        ctx.request_repaint_after(Duration::from_millis(50));
        let (zone, text) = match self.fav.panel_rect {
            Some(rect) if on_favs => (rect, t("drop.add_fav")),
            Some(rect) => (
                egui::Rect::from_min_max(egui::pos2(rect.right(), screen.top()), screen.max),
                t("drop.open"),
            ),
            None => (screen, t("drop.open")),
        };
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("external_drop_overlay"),
        ));
        let accent = ctx.global_style().visuals.selection.bg_fill;
        painter.rect_filled(zone.shrink(2.0), 6.0, accent.gamma_multiply(0.25));
        painter.rect_stroke(
            zone.shrink(2.0),
            6.0,
            egui::Stroke::new(2.0, accent),
            egui::StrokeKind::Inside,
        );
        painter.text(
            zone.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(18.0),
            ctx.global_style().visuals.strong_text_color(),
        );
    }
}

/// `canonicalize` on Windows returns `\\?\C:\...` paths; the prefix is
/// removed to show and save them like the dialog's.
fn strip_verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => p.to_path_buf(),
    }
}
