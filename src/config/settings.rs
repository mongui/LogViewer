//! User preferences and session (`settings.json`).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{default_true, paths};
use crate::log::profile;

const FILE: &str = "settings.json";

/// A tab that was open when the app closed: it is reopened on startup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedTab {
    pub path: String,
    /// Tab profile (id, see `LogProfile::id`); `None` = Custom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<u64>,
    /// Own regex: only when the tab is in Custom.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pattern: String,
    #[serde(default)]
    pub fav_id: Option<u64>,
    /// Alert pattern of the tab (empty = no alert).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub alert: String,
}

/// Preferences and session (`settings.json`, next to the rest of the config).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub tabs: Vec<SavedTab>,
    #[serde(default)]
    pub active_tab: usize,
    /// Profile/regex/filters block visible.
    #[serde(default = "default_true")]
    pub show_controls: bool,
    /// Frequent logs panel visible.
    #[serde(default = "default_true")]
    pub show_favorites: bool,
    /// Width of the frequent logs panel (px).
    #[serde(default = "default_favorites_width")]
    pub favorites_width: f32,
    /// Built-in profiles deleted by the user: they are not added back.
    #[serde(default)]
    pub deleted_builtins: Vec<String>,
    /// Profile (by name) applied to logs opened without their own regex
    /// (favorites and the saved session carry their own).
    #[serde(default)]
    pub default_profile: Option<String>,
    /// Hidden grid columns per file: path → column names.
    #[serde(default)]
    pub hidden_columns: BTreeMap<String, BTreeSet<String>>,

    // ---- Preferences ----
    /// Theme: "system", "light", "dark" or "corporate".
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Grid font size (pt).
    #[serde(default = "default_grid_font_size")]
    pub grid_font_size: f32,
    /// Grid with a monospace font.
    #[serde(default)]
    pub grid_monospace: bool,
    /// Colors of the level column.
    #[serde(default)]
    pub level_colors: LevelColors,
    /// Follow tail enabled when a log is opened.
    #[serde(default = "default_true")]
    pub follow_on_open: bool,
    /// How often logs are checked for changes (ms).
    #[serde(default = "default_poll_ms")]
    pub poll_ms: u64,
    /// Reopen the tabs of the last session on startup.
    #[serde(default = "default_true")]
    pub restore_tabs: bool,
    /// Size (MB) from which a log is read in the background, in batches.
    #[serde(default = "default_bg_read_mb")]
    pub bg_read_mb: u64,
    /// Base folder for the .gz copies (`None` = system temp folder).
    #[serde(default)]
    pub gz_temp_dir: Option<String>,
    /// Delete the .gz copies on exit.
    #[serde(default)]
    pub gz_clean_on_exit: bool,
    /// Open logs in the already open window instead of a new one.
    #[serde(default)]
    pub single_instance: bool,
    /// Allow opening the same log in several tabs.
    #[serde(default = "default_true")]
    pub allow_duplicate_tabs: bool,
    /// Path to notepad++.exe (empty = no such option in the grid menu).
    #[serde(default)]
    pub notepadpp_path: String,
    /// Arguments of the external editor: `{line}` and `{file}` are replaced
    /// (Notepad++: `-n{line} {file}`, gedit: `+{line} {file}`).
    #[serde(default = "default_editor_args")]
    pub editor_args: String,
    /// Latest filter searches (most recent first).
    #[serde(default)]
    pub search_history: Vec<SearchEntry>,
    /// Bookmarks per file: path → (physical line 0.., color 0..).
    #[serde(default)]
    pub bookmarks: BTreeMap<String, BTreeMap<u64, u8>>,
    /// When a log is opened, autofit the width of the visible columns.
    #[serde(default = "default_true")]
    pub autofit_on_open: bool,
    /// Minimap of the log to the right of the grid.
    #[serde(default = "default_true")]
    pub show_minimap: bool,
    /// Jumps of the grid (Follow tail, End, minimap, go to line, F3…) scroll
    /// with an animation instead of moving at once.
    #[serde(default)]
    pub animated_scroll: bool,
    /// Width of the minimap (px).
    #[serde(default = "default_minimap_width")]
    pub minimap_width: f32,
    /// When the frame with the rows on screen is shown: 0 always, 1 with the
    /// mouse over the minimap, 2 never.
    #[serde(default)]
    pub minimap_frame: u8,
    #[serde(default = "default_minimap_frame_color")]
    pub minimap_frame_color: [u8; 3],
    #[serde(default = "default_minimap_selected_color")]
    pub minimap_selected_color: [u8; 3],
    /// Bookmarks drawn on the minimap.
    #[serde(default = "default_true")]
    pub minimap_bookmarks: bool,
    /// Window always on top of the others.
    #[serde(default)]
    pub always_on_top: bool,
    /// Wrap (split into several lines) the text of the last grid column
    /// instead of clipping it on the right.
    #[serde(default)]
    pub wrap_last_col: bool,

    // ---- Search ----
    /// New tabs open with "Highlight only" enabled.
    #[serde(default)]
    pub search_only_default: bool,
    /// Background of the text matching the search.
    #[serde(default = "default_search_highlight")]
    pub search_highlight: [u8; 3],
    /// Number of searches kept in the history.
    #[serde(default = "default_search_history_max")]
    pub search_history_max: usize,
    /// Levels F4 jumps to (comma separated).
    #[serde(default = "default_f4_levels")]
    pub f4_levels: String,

    // ---- Bookmarks ----
    #[serde(default = "default_bookmark_colors")]
    pub bookmark_colors: [[u8; 3]; 5],
    /// Color (0..5) set by Ctrl+F2.
    #[serde(default)]
    pub bookmark_default: u8,

    // ---- Grid ----
    /// Maximum lines drawn in a multiline cell.
    #[serde(default = "default_max_cell_lines")]
    pub max_cell_lines: usize,
    /// Maximum characters per line of a cell: longer lines are split on
    /// screen (0 = no limit).
    #[serde(default = "default_max_cell_chars")]
    pub max_cell_chars: usize,
    /// Maximum lines of a multiline record.
    #[serde(default = "default_max_record_lines")]
    pub max_record_lines: usize,
    /// Grid zoom with Ctrl+wheel.
    #[serde(default = "default_true")]
    pub wheel_zoom: bool,
    /// Range of the grid font size (control and zoom).
    #[serde(default = "default_font_min")]
    pub font_min: f32,
    #[serde(default = "default_font_max")]
    pub font_max: f32,

    // ---- Histogram ----
    #[serde(default = "default_histogram_height")]
    pub histogram_height: f32,
    /// Fixed bucket in minutes (0 = automatic).
    #[serde(default)]
    pub histogram_bucket_min: u64,

    // ---- Dates ----
    /// Date shortcuts count from the current time (otherwise from the last
    /// date in the log).
    #[serde(default)]
    pub dates_from_now: bool,
    /// Date shortcuts, in minutes (comma separated).
    #[serde(default = "default_date_shortcuts")]
    pub date_shortcuts: String,
    /// With a date range, also show the rows without a date.
    #[serde(default)]
    pub date_keep_undated: bool,

    // ---- Live tailing ----
    #[serde(default = "default_true")]
    pub alert_sound: bool,
    #[serde(default = "default_true")]
    pub alert_flash: bool,
    /// Alert sound (see `alert::SOUNDS`).
    #[serde(default)]
    pub alert_sound_kind: u8,
    #[serde(default = "default_true")]
    pub show_activity_dot: bool,
    #[serde(default = "default_true")]
    pub show_rate: bool,
    /// Window of the lines-per-second average (s).
    #[serde(default = "default_rate_window")]
    pub rate_window_secs: u64,

    // ---- Rotated series ----
    /// When opening a log with rotated files: 0 = ask, 1 = always load the
    /// series, 2 = never load it.
    #[serde(default)]
    pub rotated_mode: u8,

    // ---- Export and copy ----
    /// CSV separator when copying as a table.
    #[serde(default = "default_csv_separator")]
    pub csv_separator: String,
    /// Windows line endings (`\r\n`) when exporting; otherwise `\n`.
    #[serde(default = "default_true")]
    pub export_crlf: bool,
    /// Suffix of the proposed file name when exporting (empty = the one of
    /// the current language).
    #[serde(default)]
    pub export_suffix: String,
}

/// A search history entry: the text and whether it was a regex.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchEntry {
    pub query: String,
    #[serde(default)]
    pub regex: bool,
}

/// Searches remembered by default.
const SEARCH_HISTORY_MAX: usize = 10;

impl Settings {
    /// Puts a search at the top of the history (without repeating it).
    /// Returns whether it changed.
    pub fn remember_search(&mut self, query: &str, regex: bool) -> bool {
        let query = query.trim();
        if query.is_empty() {
            return false;
        }
        let entry = SearchEntry {
            query: query.to_string(),
            regex,
        };
        if self.search_history.first() == Some(&entry) {
            return false;
        }
        self.search_history.retain(|e| *e != entry);
        self.search_history.insert(0, entry);
        self.search_history.truncate(self.search_history_max.max(1));
        true
    }

    /// Replaces old names of built-in profiles (see
    /// `profile::upgrade_legacy_name`) in the default profile and in the
    /// deleted built-ins list.
    fn upgrade_legacy_profile_names(&mut self) {
        if let Some(name) = &mut self.default_profile
            && let Some(new) = profile::upgrade_legacy_name(name)
        {
            *name = new.to_string();
        }
        for name in &mut self.deleted_builtins {
            if let Some(new) = profile::upgrade_legacy_name(name) {
                *name = new.to_string();
            }
        }
    }
}

/// RGB colors of the levels in the grid.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LevelColors {
    pub error: [u8; 3],
    pub warn: [u8; 3],
    pub info: [u8; 3],
    pub debug: [u8; 3],
}

impl Default for LevelColors {
    fn default() -> Self {
        Self {
            error: [255, 0, 0],
            warn: [255, 255, 0],
            info: [144, 238, 144],
            debug: [160, 160, 160],
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: default_language(),
            tabs: Vec::new(),
            active_tab: 0,
            show_controls: true,
            show_favorites: true,
            favorites_width: default_favorites_width(),
            deleted_builtins: Vec::new(),
            default_profile: None,
            hidden_columns: BTreeMap::new(),
            theme: default_theme(),
            grid_font_size: default_grid_font_size(),
            grid_monospace: false,
            level_colors: LevelColors::default(),
            follow_on_open: true,
            poll_ms: default_poll_ms(),
            restore_tabs: true,
            bg_read_mb: default_bg_read_mb(),
            gz_temp_dir: None,
            gz_clean_on_exit: false,
            single_instance: false,
            allow_duplicate_tabs: true,
            notepadpp_path: String::new(),
            editor_args: default_editor_args(),
            search_history: Vec::new(),
            bookmarks: BTreeMap::new(),
            always_on_top: false,
            autofit_on_open: true,
            show_minimap: true,
            animated_scroll: false,
            minimap_width: default_minimap_width(),
            minimap_frame: 0,
            minimap_frame_color: default_minimap_frame_color(),
            minimap_selected_color: default_minimap_selected_color(),
            minimap_bookmarks: true,
            wrap_last_col: false,
            search_only_default: false,
            search_highlight: default_search_highlight(),
            search_history_max: default_search_history_max(),
            f4_levels: default_f4_levels(),
            bookmark_colors: default_bookmark_colors(),
            bookmark_default: 0,
            max_cell_lines: default_max_cell_lines(),
            max_cell_chars: default_max_cell_chars(),
            max_record_lines: default_max_record_lines(),
            wheel_zoom: true,
            font_min: default_font_min(),
            font_max: default_font_max(),
            histogram_height: default_histogram_height(),
            histogram_bucket_min: 0,
            dates_from_now: false,
            date_shortcuts: default_date_shortcuts(),
            date_keep_undated: false,
            alert_sound: true,
            alert_flash: true,
            alert_sound_kind: 0,
            show_activity_dot: true,
            show_rate: true,
            rate_window_secs: default_rate_window(),
            rotated_mode: 0,
            csv_separator: default_csv_separator(),
            export_crlf: true,
            export_suffix: String::new(),
        }
    }
}

// ---------- serde defaults ----------

fn default_language() -> String {
    crate::i18n::DEFAULT_LANGUAGE.to_string()
}

fn default_favorites_width() -> f32 {
    230.0
}

fn default_theme() -> String {
    "system".to_string()
}

fn default_grid_font_size() -> f32 {
    12.5
}

fn default_poll_ms() -> u64 {
    500
}

fn default_bg_read_mb() -> u64 {
    8
}

fn default_editor_args() -> String {
    "-n{line} {file}".to_string()
}

/// Widths allowed for the minimap (px).
pub const MINIMAP_WIDTHS: std::ops::RangeInclusive<f32> = 30.0..=200.0;

fn default_minimap_width() -> f32 {
    80.0
}

fn default_minimap_frame_color() -> [u8; 3] {
    [120, 160, 220]
}

fn default_minimap_selected_color() -> [u8; 3] {
    [0x2f, 0x80, 0xed]
}

fn default_search_highlight() -> [u8; 3] {
    [255, 225, 0]
}

fn default_search_history_max() -> usize {
    SEARCH_HISTORY_MAX
}

fn default_f4_levels() -> String {
    "ERROR, FATAL, WARN, WARNING".to_string()
}

pub fn default_bookmark_colors() -> [[u8; 3]; 5] {
    [
        [230, 70, 70],
        [240, 150, 40],
        [70, 180, 90],
        [60, 130, 230],
        [160, 90, 210],
    ]
}

fn default_max_cell_chars() -> usize {
    500
}

fn default_max_cell_lines() -> usize {
    200
}

fn default_max_record_lines() -> usize {
    2000
}

fn default_font_min() -> f32 {
    9.0
}

fn default_font_max() -> f32 {
    24.0
}

fn default_histogram_height() -> f32 {
    46.0
}

fn default_date_shortcuts() -> String {
    "15, 60, 1440".to_string()
}

fn default_rate_window() -> u64 {
    5
}

fn default_csv_separator() -> String {
    ",".to_string()
}

// ---------- persistence ----------

pub fn load_settings() -> Settings {
    let mut settings: Settings = paths::load_json(FILE).unwrap_or_default();
    settings.upgrade_legacy_profile_names();
    settings
}

pub fn save_settings(settings: &Settings) {
    paths::save_json(FILE, settings);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_or_partial_file_gets_defaults() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, Settings::default());
        let s: Settings =
            serde_json::from_str(r#"{"language":"fr","tabs":[{"path":"a.log","pattern":".*"}]}"#)
                .unwrap();
        assert_eq!(s.language, "fr");
        assert_eq!(s.tabs[0].fav_id, None);
        assert!(s.show_controls && s.show_favorites);
    }

    #[test]
    fn search_history_keeps_recent_unique_entries() {
        let mut s = Settings::default();
        assert!(!s.remember_search("  ", false));
        assert!(s.remember_search("error", false));
        assert!(s.remember_search(r"\d+", true));
        assert!(
            !s.remember_search(r"\d+", true),
            "repeated in a row: no change"
        );
        assert!(s.remember_search("error", false));
        let qs: Vec<_> = s.search_history.iter().map(|e| e.query.as_str()).collect();
        assert_eq!(qs, ["error", r"\d+"]);
        for n in 0..30 {
            s.remember_search(&format!("q{n}"), false);
        }
        assert_eq!(s.search_history.len(), SEARCH_HISTORY_MAX);
        assert_eq!(s.search_history[0].query, "q29");
    }

    #[test]
    fn search_history_respects_its_max() {
        let mut s = Settings {
            search_history_max: 3,
            ..Settings::default()
        };
        for n in 0..10 {
            s.remember_search(&format!("q{n}"), false);
        }
        assert_eq!(s.search_history.len(), 3);
        // An old settings.json gets the default values.
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(old.csv_separator, ",");
        assert!(old.alert_sound && old.alert_flash && old.export_crlf);
        assert_eq!(old.max_cell_lines, 200);
    }

    #[test]
    fn legacy_builtin_profile_names_are_upgraded() {
        let mut s: Settings = serde_json::from_str(
            r#"{"default_profile":"Genérico (timestamp level msg)",
                "deleted_builtins":["Syslog","Genérico (timestamp level msg)"]}"#,
        )
        .unwrap();
        s.upgrade_legacy_profile_names();
        assert_eq!(
            s.default_profile.as_deref(),
            Some("Generic (timestamp level msg)")
        );
        assert_eq!(
            s.deleted_builtins,
            ["Syslog", "Generic (timestamp level msg)"]
        );
    }
}
