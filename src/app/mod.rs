//! The application: window state, tabs, frequent logs and every panel and
//! modal of the UI. Each submodule adds an `impl LogViewerApp` block for one
//! area of the UI.

mod columns;
mod controls;
mod favorites_panel;
mod file_actions;
mod frame;
mod histogram;
pub mod icons;
mod minimap;
mod modal;
mod open;
mod preferences;
mod profile_manager;
mod profiles;
mod session;
pub mod style;
mod table;
mod tabs;
mod top_bar;

#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};

use crate::config::favorites::{self, FavoritesFile};
use crate::config::settings::{self, Settings};
use crate::i18n::{self, t};
use crate::log::gz;
use crate::log::profile::{self, LogProfile};
use crate::log::store;
use crate::log::watcher::FileNotifier;
use crate::platform::instance;
use crate::tab::{Tab, TabOptions};
use favorites_panel::FavPanel;
use open::{GzOpen, PendingRotated};
use preferences::PrefsState;
use profile_manager::ProfileManager;

pub struct LogViewerApp {
    /// Regex profiles (shared list, persisted in profiles.json).
    profiles: Vec<LogProfile>,

    /// Open tabs and the index of the active one.
    tabs: Vec<Tab>,
    active: usize,

    favorites: FavoritesFile,
    /// State of the frequent logs panel (selection, rename, drag & drop).
    fav: FavPanel,
    /// Rotated series found when opening a log, waiting for the user to
    /// choose whether to load it (see `rotated_modal_ui`).
    pending_rotated: Option<PendingRotated>,
    /// Rotated files (already decompressed) for the next `open_path`.
    next_prefix: Vec<PathBuf>,
    /// Column filters and date range shown (filter bar buttons; not saved).
    show_col_filters: bool,
    show_date_filters: bool,
    /// Tab being dragged to reorder it (index).
    tab_drag: Option<usize>,
    /// The classic Windows drag & drop (`native_drop`) was already set up.
    native_drop_ready: bool,
    /// "Go to line" modal (Ctrl+L) open, and what was typed in it.
    goto_line: Option<String>,
    profile_manager: ProfileManager,
    /// Tab (uid) whose file is about to be emptied, waiting for confirmation.
    confirm_truncate: Option<u64>,
    /// Line to delete from the file, waiting for confirmation: (tab uid,
    /// row).
    confirm_delete_line: Option<(u64, usize)>,

    /// Global pause of every tail.
    paused: bool,
    /// Preferences and session (language, open tabs…); `settings.json`.
    settings: Settings,

    /// Watcher notifications (shared: every watcher writes here).
    notifier: FileNotifier,
    notify_rx: Receiver<()>,
    last_poll: Instant,
    /// Saving of the window size: last instant and last value.
    last_win_save: Instant,
    saved_win: Option<(f32, f32, bool)>,

    /// Opening of a `.gz` in progress: decompression and then the load of
    /// the copy. The progress modal only appears if it takes long (see
    /// `load_modal_ui`).
    gz_open: Option<GzOpen>,
    /// `.gz` files waiting for the previous one to finish (they are opened
    /// one at a time).
    gz_queue: VecDeque<PathBuf>,
    /// Preferences modal.
    prefs: PrefsState,
    /// Theme applied and whether it follows the system. `None` until the
    /// first.
    applied_theme: Option<(rust_ui::Theme, bool)>,

    /// Single instance: active server and requests from other instances.
    instance: Option<instance::Server>,
    instance_tx: Sender<instance::Request>,
    instance_rx: Receiver<instance::Request>,
}

impl LogViewerApp {
    /// `files`: logs passed on the command line; they are opened after
    /// restoring the session.
    pub fn new(cc: &eframe::CreationContext<'_>, files: Vec<PathBuf>) -> Self {
        icons::install(&cc.egui_ctx);
        let settings = settings::load_settings();
        i18n::set_language(&settings.language);
        rust_ui::set_strings(&cc.egui_ctx, i18n::widget_strings(&settings.language));
        let profiles = profile::load_profiles(&settings.deleted_builtins);
        let favorites = favorites::load_favorites();
        let mut app = Self::from_parts(profiles, settings, favorites, cc.egui_ctx.clone());
        app.migrate_patterns_to_profile_ids();
        store::set_max_record_lines(app.settings.max_record_lines);
        app.apply_theme(&cc.egui_ctx);
        app.apply_always_on_top(&cc.egui_ctx);
        if app.settings.single_instance {
            app.instance = instance::Server::start(app.instance_tx.clone(), cc.egui_ctx.clone());
        }
        if app.settings.restore_tabs {
            app.restore_session();
        }
        app.open_cli_files(files);
        app
    }

    /// App with an empty tab using the default profile (or the first one).
    fn from_parts(
        profiles: Vec<LogProfile>,
        settings: Settings,
        favorites: FavoritesFile,
        ctx: egui::Context,
    ) -> Self {
        let first = settings
            .default_profile
            .as_ref()
            .and_then(|name| profiles.iter().position(|p| &p.name == name))
            .unwrap_or(0);
        let compiled =
            profile::compile_profile(&profiles[first]).expect("default profile must compile");
        let mut tab = Tab::new(compiled);
        tab.profile_id = Some(profiles[first].id);
        let (notify_tx, notify_rx) = crossbeam_channel::unbounded();
        let (instance_tx, instance_rx) = crossbeam_channel::unbounded();
        Self {
            profiles,
            tabs: vec![tab],
            active: 0,
            favorites,
            fav: FavPanel::default(),
            pending_rotated: None,
            next_prefix: Vec::new(),
            show_col_filters: false,
            show_date_filters: false,
            tab_drag: None,
            native_drop_ready: false,
            goto_line: None,
            profile_manager: ProfileManager::default(),
            confirm_truncate: None,
            confirm_delete_line: None,
            paused: false,
            settings,
            notifier: FileNotifier::new(notify_tx, ctx),
            notify_rx,
            last_poll: Instant::now(),
            last_win_save: Instant::now(),
            saved_win: None,
            gz_open: None,
            gz_queue: VecDeque::new(),
            prefs: PrefsState::default(),
            applied_theme: None,
            instance: None,
            instance_tx,
            instance_rx,
        }
    }

    fn active_tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    fn active_tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    /// Index of the tab with this `uid`, if it is still open.
    fn tab_index(&self, uid: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.uid == uid)
    }

    // ---------- preferences ----------

    /// Applies the theme of the Preferences if it isn't the current one.
    /// Called every frame: rust-ui sets a fixed mode, so when following the
    /// system its changes are detected here.
    fn apply_theme(&mut self, ctx: &egui::Context) {
        use rust_ui::Theme;
        let (theme, system) = match self.settings.theme.as_str() {
            "light" => (Theme::LIGHT, false),
            "dark" => (Theme::DARK, false),
            "corporate" => (Theme::CORPORATE, false),
            _ => {
                let dark = ctx.system_theme() != Some(egui::Theme::Light);
                (Theme::from(dark), true)
            }
        };
        if self.applied_theme == Some((theme, system)) {
            return;
        }
        self.applied_theme = Some((theme, system));
        style::apply(ctx, theme);
        if system {
            // `apply` fixes the mode of the window, and a window with a fixed
            // mode no longer reports the changes of the system.
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(
                egui::SystemTheme::SystemDefault,
            ));
        }
        // What was already drawn in this frame has the previous style.
        ctx.request_repaint();
    }

    /// Window always on top (Preferences).
    fn apply_always_on_top(&self, ctx: &egui::Context) {
        let level = if self.settings.always_on_top {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
    }

    /// Background read threshold (bytes).
    fn bg_read_bytes(&self) -> u64 {
        self.settings.bg_read_mb.max(1) * 1024 * 1024
    }

    /// Root of the decompressed copies of the .gz files.
    fn gz_root(&self) -> PathBuf {
        gz::temp_root(self.settings.gz_temp_dir.as_deref().map(Path::new))
    }

    /// Preferences affecting a tab before opening a log.
    fn prepare_tab(&mut self, i: usize) {
        let bg = self.bg_read_bytes();
        let tab = &mut self.tabs[i];
        tab.follow_tail = self.settings.follow_on_open;
        tab.bg_read_bytes = bg;
        tab.filter.search_only = self.settings.search_only_default;
        tab.view.pending_autofit = self.settings.autofit_on_open;
    }

    /// Preferences for the tabs.
    fn tab_options(&self) -> TabOptions {
        let s = &self.settings;
        TabOptions {
            problem_levels: s
                .f4_levels
                .split(',')
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect(),
            histogram_bucket_min: s.histogram_bucket_min,
            rate_window: Duration::from_secs(s.rate_window_secs.clamp(1, 600)),
            csv_separator: if s.csv_separator.is_empty() {
                ",".to_string()
            } else {
                s.csv_separator.clone()
            },
            export_crlf: s.export_crlf,
            keep_undated: s.date_keep_undated,
        }
    }

    /// Range of the grid font size (Preferences).
    fn font_range(&self) -> (f32, f32) {
        let lo = self.settings.font_min.clamp(4.0, 72.0);
        (lo, self.settings.font_max.clamp(lo, 72.0))
    }

    /// Suffix of the proposed file name when exporting.
    fn export_suffix(&self) -> String {
        let s = self.settings.export_suffix.trim();
        if s.is_empty() {
            t("export.suffix")
        } else {
            s.to_string()
        }
    }

    /// Date shortcuts (minutes) from Preferences.
    fn date_shortcuts(&self) -> Vec<u64> {
        self.settings
            .date_shortcuts
            .split(',')
            .filter_map(|m| m.trim().parse().ok())
            .filter(|&m| m > 0)
            .collect()
    }
}

/// Key of a file in the per-file settings (hidden columns, bookmarks).
fn file_key(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

/// Bookmark colors (from Preferences: `Settings::bookmark_colors`).
fn bookmark_colors(s: &Settings) -> [egui::Color32; 5] {
    s.bookmark_colors.map(style::rgb)
}
