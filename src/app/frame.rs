//! The frame loop (`eframe::App`): background work, keyboard shortcuts,
//! periodic saving and the layout of panels and modals.

use std::time::{Duration, Instant};

use super::LogViewerApp;
use crate::config::window_state;
use crate::i18n::{t, tf};
use crate::log::gz;
use crate::platform::{alert, native_drop};

impl eframe::App for LogViewerApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.settings.gz_clean_on_exit {
            gz::clean_temp(&self.gz_root(), &[]);
        }
        // Stops listening and deletes the single instance lock.
        self.instance = None;
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        self.install_native_drop(ctx, frame);
        self.drain_instance_requests(ctx);
        let poll_every = self.background_work(ctx);
        self.handle_shortcuts(ctx);
        self.schedule_repaint(ctx, poll_every);
        self.periodic_save(ctx);
        self.fav.track_pointer(ctx);

        self.favorites_side_panel_ui(ui, ctx);
        // Files dragged from Explorer (needs this frame's rectangle of the
        // favorites panel).
        self.external_drop_ui(ctx);
        self.fav.drag_preview_ui(ctx);
        self.modals_ui(ctx);
        egui::Panel::top("top_bar").show(ui, |ui| self.top_bar_ui(ui));
        let rate = self.update_tabs(ctx);
        self.status_bar_ui(ui, rate);
        self.central_panel_ui(ui, ctx);
    }
}

impl LogViewerApp {
    /// Windows: classic file drag & drop (once, when the window exists).
    fn install_native_drop(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.native_drop_ready {
            return;
        }
        self.native_drop_ready = true;
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(h) = frame.window_handle()
            && let RawWindowHandle::Win32(w) = h.as_raw()
        {
            native_drop::install(w.hwnd.get(), ctx);
        }
    }

    /// File changes, filter debounce, worker results, background reads and
    /// `.gz` openings of every tab. Returns the poll interval.
    fn background_work(&mut self, ctx: &egui::Context) -> Duration {
        // 1. Watcher events (drains the channel) + periodic fallback poll. A
        // single global channel: any event rechecks every tab, only once per
        // frame even if several events piled up.
        let mut fs_event = false;
        while self.notify_rx.try_recv().is_ok() {
            fs_event = true;
        }
        let poll_every = Duration::from_millis(self.settings.poll_ms.clamp(100, 60_000));
        let poll_due = self.last_poll.elapsed() > poll_every;
        if poll_due {
            self.last_poll = Instant::now();
        }
        if (fs_event || poll_due) && !self.paused {
            for tab in &mut self.tabs {
                tab.poll_file_changes();
            }
        }
        // 2. Filter debounce (also in background tabs: otherwise a filter
        // edited right before switching tabs would stay pending).
        for tab in &mut self.tabs {
            if tab.flush_filter_debounce()
                && let Some(wait) = tab.debounce_remaining()
            {
                ctx.request_repaint_after(wait);
            }
        }
        // 3. Worker results, batches of the background reads and incremental
        // work (levels and filter of the new rows), in every tab and with a
        // time budget per frame so the UI stays smooth with large files.
        let mut busy = false;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let budget = if i == self.active {
                Duration::from_millis(8)
            } else {
                Duration::from_millis(2)
            };
            tab.drain_worker_results();
            busy |= tab.pump_job(budget);
            busy |= tab.advance(budget);
        }
        busy |= self.pump_gz_open();
        if busy {
            ctx.request_repaint();
        }
        poll_every
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // Ctrl+C: copies the selected grid cell, unless a text field has the
        // focus (then it handles its own copy).
        // Ctrl+A: every visible line (with the current filter).
        let wants_copy = ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::C));
        let wants_all = ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::A));
        // F3 / Shift+F3: next / previous search match.
        // F4 / Shift+F4: next / previous ERROR or WARN (without filtering).
        let (f3, f4, shift) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::F3),
                i.key_pressed(egui::Key::F4),
                i.modifiers.shift,
            )
        });
        if f3 {
            let tab = self.active_tab_mut();
            if !tab.goto_search_hit(!shift) {
                tab.status = t("search.none");
            }
        }
        if f4 {
            let tab = self.active_tab_mut();
            if !tab.goto_problem(!shift) {
                tab.status = t("search.no_problems");
            }
        }
        // Bookmarks: Ctrl+F2 sets/removes one on the selected row; F2 /
        // Shift+F2 jump to the next / previous one. (F2 in the favorites tree
        // means rename: only when the focus isn't there.)
        let (f2, ctrl, shift2) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::F2),
                i.modifiers.ctrl,
                i.modifiers.shift,
            )
        });
        if f2 && !self.fav.tree_active && !ctx.egui_wants_keyboard_input() {
            let tab = &mut self.tabs[self.active];
            if ctrl {
                if let Some(row) = tab.selected_row() {
                    let default = self.settings.bookmark_default.min(4);
                    let color = if tab.bookmark_of(row).is_some() {
                        None
                    } else {
                        Some(default)
                    };
                    self.set_bookmark(row, color);
                }
            } else if !tab.goto_bookmark(!shift2) {
                tab.status = t("grid.no_bookmarks");
            }
        }
        // Ctrl+L: go to line.
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::L))
            && self.active_tab().current_file.is_some()
        {
            self.goto_line = Some(String::new());
        }
        if !ctx.egui_wants_keyboard_input() && !self.fav.tree_active {
            if wants_all {
                self.active_tab_mut().select_all_lines();
            }
            if wants_copy {
                if self.active_tab().selected_lines.is_empty() {
                    let tab = self.active_tab_mut();
                    if let Some(text) = tab.selected_text() {
                        tab.copy_to_clipboard(ctx, text, "status.copied_cell");
                    }
                } else {
                    self.copy_selected_lines(ctx);
                }
            }
        }
    }

    /// Repaint while there is computation in flight or active tails.
    fn schedule_repaint(&self, ctx: &egui::Context, poll_every: Duration) {
        if self.tabs.iter().any(|t| t.is_filtering()) {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        // Repaint with open files to see appends in real time.
        if !self.paused && self.tabs.iter().any(|t| t.current_file.is_some()) {
            ctx.request_repaint_after(poll_every);
        }
    }

    /// Saves the window size/maximized state and the session (open tabs)
    /// every 2 s if they changed (covers crashes and kills), and the session
    /// right away when the window is closed.
    fn periodic_save(&mut self, ctx: &egui::Context) {
        if self.last_win_save.elapsed() > Duration::from_secs(2) {
            self.last_win_save = Instant::now();
            let cur = ctx.input(|i| {
                let vp = i.viewport();
                let (w, h) = vp
                    .inner_rect
                    .map(|r| (r.width(), r.height()))
                    .unwrap_or((0.0, 0.0));
                (w, h, vp.maximized.unwrap_or(false))
            });
            if cur.0 > 0.0 && self.saved_win != Some(cur) {
                self.saved_win = Some(cur);
                window_state::save_window_state(&window_state::WindowState {
                    width: cur.0,
                    height: cur.1,
                    maximized: cur.2,
                });
            }
            self.save_session_if_changed();
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.save_session_if_changed();
        }
    }

    /// Every modal. The order matters: later ones are drawn on top.
    fn modals_ui(&mut self, ctx: &egui::Context) {
        self.load_modal_ui(ctx);
        self.rotated_modal_ui(ctx);
        self.goto_line_ui(ctx);
        self.prefs_modal_ui(ctx);
        self.folder_modal_ui(ctx);
        self.confirm_remove_ui(ctx);
        self.confirm_truncate_ui(ctx);
        self.confirm_delete_line_ui(ctx);
        self.profile_manager_ui(ctx);
    }

    /// Per-frame updates of every tab: preferences they use, live alerts and
    /// lines already seen. Returns the lines per second of the active tab
    /// (0 if not shown).
    fn update_tabs(&mut self, ctx: &egui::Context) -> f64 {
        let opts = self.tab_options();
        for tab in &mut self.tabs {
            if tab.opts != opts {
                let refilter = tab.opts.keep_undated != opts.keep_undated;
                tab.opts = opts.clone();
                if refilter {
                    tab.mark_filter_changed();
                }
            }
        }
        let mut alert = false;
        for tab in &mut self.tabs {
            if let Some(line) = tab.check_alert() {
                tab.status = tf("alert.hit", &[&line]);
                alert = true;
            }
        }
        if alert {
            let s = &self.settings;
            alert::notify(
                ctx,
                s.alert_sound.then_some(s.alert_sound_kind),
                s.alert_flash,
            );
        }
        let rate = if self.settings.show_rate {
            self.active_tab_mut().lines_per_sec()
        } else {
            0.0
        };
        // The active tab is being looked at: its lines are no longer new (and
        // if the file was emptied, counting starts again).
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            if i == self.active || tab.store.lines() < tab.seen_lines {
                tab.seen_lines = tab.store.lines();
            }
        }
        rate
    }

    /// Status bar: file, status message, visible / total rows and the rate
    /// at which the log grows.
    fn status_bar_ui(&self, ui: &mut egui::Ui, rate: f64) {
        egui::Panel::bottom("status_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                let tab = self.active_tab();
                if let Some(p) = &tab.current_file {
                    ui.monospace(p.display().to_string());
                    ui.separator();
                }
                ui.label(&tab.status);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let state = if tab.is_loading() {
                        format!(" {}", t("top.loading"))
                    } else if tab.is_filtering() {
                        format!(" {}", t("top.filtering"))
                    } else {
                        String::new()
                    };
                    ui.label(format!(
                        "{}{state}",
                        tf("top.counts", &[&tab.visible_len(), &tab.store.len()])
                    ));
                    ui.separator();
                    if rate > 0.0 {
                        ui.label(tf("status.rate", &[&format!("{rate:.1}")]));
                        ui.separator();
                    }
                });
            });
        });
    }

    /// Central area: tabs, controls and the grid.
    fn central_panel_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ui, |ui| {
            let strip = self.tabs_strip_ui(ui);
            // Line below the tabs, touching them.
            let y = strip.bottom() + 0.5;
            ui.painter().hline(
                ui.max_rect().x_range(),
                y,
                ui.visuals().widgets.noninteractive.bg_stroke,
            );
            if self.settings.show_controls {
                self.controls_ui(ui, ctx);
                ui.separator();
            }
            let tab = self.active_tab();
            if tab.store.is_empty() {
                let msg = if tab.is_loading() {
                    t("central.loading")
                } else {
                    t("central.empty")
                };
                ui.centered_and_justified(|ui| {
                    ui.label(msg);
                });
                return;
            }
            if tab.show_histogram {
                self.histogram_ui(ui);
            }
            self.grid_area_ui(ui, ctx);
        });
    }
}
