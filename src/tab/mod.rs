//! A tab: an open log file with its own row store, profile, filters, file
//! watcher and filter worker.

mod export;
mod file_ops;
mod filtering;
mod histogram;
mod live;
mod loading;
mod minimap;
mod navigation;
mod view;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};

pub use export::TableFormat;
pub use minimap::{MAX_LEN, Tone, frac_of, pos_at};
pub use view::GridView;

use crate::i18n::t;
use crate::log::filter::{CompiledFilter, FilterState, LevelCounts};
use crate::log::filter_worker::{self, WorkerReq, WorkerRes};
use crate::log::profile::{self, CompiledProfile, LogProfile};
use crate::log::store::LogStore;
use histogram::Histogram;
use loading::{BG_READ_BYTES, BG_REPARSE_ROWS, Job};
use minimap::Minimap;
use navigation::SearchHits;

/// Debounce of typing in the filters: avoids recomputing the filter on
/// every key.
pub const FILTER_DEBOUNCE: Duration = Duration::from_millis(150);

static NEXT_TAB_UID: AtomicU64 = AtomicU64::new(1);

/// Visible rows of a tab.
enum Visible {
    /// No filter: all of them (no index vector).
    All,
    /// Indices (in the store) of the rows passing the filter, in order.
    Indices(Vec<usize>),
}

/// Preferences used by the tab (the app keeps them up to date).
#[derive(Debug, Clone, PartialEq)]
pub struct TabOptions {
    /// Levels F4 jumps to.
    pub problem_levels: Vec<String>,
    /// Fixed histogram bucket in minutes (0 = automatic).
    pub histogram_bucket_min: u64,
    /// Window of the lines-per-second average.
    pub rate_window: Duration,
    /// CSV separator.
    pub csv_separator: String,
    /// `\r\n` line endings when exporting (otherwise `\n`).
    pub export_crlf: bool,
    /// With a date range, show the rows without a date.
    pub keep_undated: bool,
}

impl Default for TabOptions {
    fn default() -> Self {
        Self {
            problem_levels: ["ERROR", "FATAL", "WARN", "WARNING"]
                .map(String::from)
                .to_vec(),
            histogram_bucket_min: 0,
            rate_window: Duration::from_secs(5),
            csv_separator: ",".to_string(),
            export_crlf: true,
            keep_undated: false,
        }
    }
}

/// A tab: a log file open with its own store, regex, filters, watcher and
/// filter worker.
pub struct Tab {
    pub store: LogStore,
    pub compiled: CompiledProfile,
    /// Profile in use (id, see `LogProfile::id`); `None` = Custom (own regex,
    /// the one in `custom_pattern` once applied).
    pub profile_id: Option<u64>,
    /// Text of the Regex field (only visible in Custom).
    pub custom_pattern: String,
    pub regex_error: Option<String>,

    pub filter: FilterState,
    pub query_error: Option<String>,
    /// Count per level for the combo (updated in `advance`).
    pub levels: LevelCounts,

    pub current_file: Option<PathBuf>,
    pub file_len: u64,
    pub follow_tail: bool,
    /// Grid view state (scroll, column sizes, wrapping).
    pub view: GridView,
    /// Visible rows matching the search (for F3 and the counter).
    search_hits: Option<SearchHits>,
    /// Time histogram of the visible rows (see `histogram`).
    histogram: Option<Histogram>,
    /// Minimap of the visible rows (see `minimap`).
    minimap: Minimap,
    /// Histogram shown in this tab. Not saved: it starts hidden when a file
    /// is loaded.
    pub show_histogram: bool,
    /// Rotated files (already decompressed), from oldest to newest, read
    /// before the log when it is opened (rotated series).
    pub prefix: Vec<PathBuf>,
    /// Physical lines coming from `prefix` (not from the file on disk: they
    /// can't be deleted or opened in Notepad++).
    pub prefix_lines: u64,
    /// Preferences (see `TabOptions`).
    pub opts: TabOptions,
    /// Live alert: regex (case-insensitive) that, when it matches an
    /// arriving line, alerts with a sound and flashing.
    pub alert_pattern: String,
    alert_regex: Option<regex::Regex>,
    /// Rows already checked for the alert.
    alert_checked: usize,
    /// Physical lines there were the last time the tab was looked at: if
    /// more arrive while it is in the background, its title is marked.
    pub seen_lines: u64,
    /// Bookmarks: physical line (0..) where the row starts → color.
    pub bookmarks: BTreeMap<u64, u8>,
    pub selected_cell: Option<(usize, usize)>,
    /// Lines selected (store indices) by clicking the line number;
    /// `line_anchor` is the reference one for Shift+click and dragging.
    pub selected_lines: BTreeSet<usize>,
    pub line_anchor: Option<usize>,
    /// Drag in progress over the numbers column.
    pub line_drag: bool,
    pub open_fav_id: Option<u64>,
    pub status: String,
    /// Unique identifier: gives each tab its own egui table state (scroll
    /// and column widths).
    pub uid: u64,
    /// Grid columns hidden for this file (by column name).
    pub hidden_columns: BTreeSet<String>,
    /// Samples (instant, physical lines read) of the last seconds for the
    /// lines-per-second rate (see `lines_per_sec`).
    rate_samples: VecDeque<(Instant, u64)>,

    /// Visible rows with the current filter; evaluated up to `filter_upto`.
    visible: Visible,
    filter_upto: usize,
    /// Rows already counted in `levels`.
    levels_upto: usize,
    /// After replacing the data: when level counting ends, clear the level
    /// filter if that level no longer exists (e.g. after changing profile).
    clamp_pending: bool,
    /// Current compiled filter: the one of `applied_filter_rev`.
    active: CompiledFilter,
    filter_rev: u64,
    applied_filter_rev: u64,
    filter_edit_at: Option<Instant>,

    fw_tx: Sender<WorkerReq>,
    fw_rx: Receiver<WorkerRes>,
    /// Worker recomputation being waited for: `(epoch, filter_rev)`.
    in_flight: Option<(u64, u64)>,
    worker_dead: bool,

    job: Option<Job>,
    /// Background thresholds (the constants; tests lower them).
    pub bg_read_bytes: u64,
    bg_reparse_rows: usize,

    _watcher: Option<notify::RecommendedWatcher>,
}

impl Tab {
    pub fn new(compiled: CompiledProfile) -> Self {
        let (fw_req_tx, fw_req_rx) = crossbeam_channel::unbounded();
        let (fw_res_tx, fw_res_rx) = crossbeam_channel::unbounded();
        std::thread::Builder::new()
            .name("filter-worker".to_string())
            .spawn(move || filter_worker::worker_loop(fw_req_rx, fw_res_tx))
            .expect("failed to spawn the filter-worker thread");
        let mut tab = Self {
            store: LogStore::new(),
            custom_pattern: String::new(),
            compiled,
            profile_id: None,
            regex_error: None,
            filter: FilterState::default(),
            query_error: None,
            levels: LevelCounts::default(),
            current_file: None,
            file_len: 0,
            follow_tail: true,
            view: GridView::default(),
            search_hits: None,
            histogram: None,
            minimap: Minimap::default(),
            show_histogram: false,
            prefix: Vec::new(),
            prefix_lines: 0,
            opts: TabOptions::default(),
            alert_pattern: String::new(),
            alert_regex: None,
            alert_checked: 0,
            seen_lines: 0,
            bookmarks: BTreeMap::new(),
            selected_cell: None,
            selected_lines: BTreeSet::new(),
            line_anchor: None,
            line_drag: false,
            open_fav_id: None,
            status: t("status.no_file"),
            uid: NEXT_TAB_UID.fetch_add(1, Ordering::Relaxed),
            hidden_columns: Default::default(),
            rate_samples: VecDeque::new(),
            visible: Visible::All,
            filter_upto: 0,
            levels_upto: 0,
            clamp_pending: false,
            active: CompiledFilter::default(),
            filter_rev: 0,
            applied_filter_rev: 0,
            filter_edit_at: None,
            fw_tx: fw_req_tx,
            fw_rx: fw_res_rx,
            in_flight: None,
            worker_dead: false,
            job: None,
            bg_read_bytes: BG_READ_BYTES,
            bg_reparse_rows: BG_REPARSE_ROWS,
            _watcher: None,
        };
        tab.filter.ensure_columns(tab.compiled.columns.len());
        tab
    }

    pub fn title(&self) -> String {
        match &self.current_file {
            Some(p) => p
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| p.display().to_string()),
            None => t("tabs.untitled"),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.current_file.is_none()
    }

    /// Is grid column `c` (index into `compiled.columns`) hidden?
    pub fn column_hidden(&self, c: usize) -> bool {
        self.compiled
            .columns
            .get(c)
            .is_some_and(|name| self.hidden_columns.contains(name))
    }

    /// Visible grid columns (indices into `compiled.columns`); all of them
    /// if every column is hidden.
    pub fn visible_columns(&self) -> Vec<usize> {
        let n = self.compiled.columns.len();
        let v: Vec<usize> = (0..n).filter(|&c| !self.column_hidden(c)).collect();
        if v.is_empty() { (0..n).collect() } else { v }
    }

    /// Copies `text` and shows `status_key` (a text key) in the status bar.
    pub fn copy_to_clipboard(&mut self, ctx: &egui::Context, text: String, status_key: &str) {
        ctx.copy_text(text);
        self.status = t(status_key);
    }

    // ---------- profiles ----------

    /// Profile in use (index in `profiles`); `None` = Custom.
    pub fn current_profile(&self, profiles: &[LogProfile]) -> Option<usize> {
        let id = self.profile_id?;
        profiles.iter().position(|p| p.id == id)
    }

    /// Is it in Custom (own regex)?
    pub fn is_custom(&self) -> bool {
        self.profile_id.is_none()
    }

    /// Uses profile `p`.
    pub fn apply_profile(&mut self, p: &LogProfile) {
        match profile::compile_profile(p) {
            Ok(c) => {
                self.compiled = c;
                self.profile_id = Some(p.id);
                self.custom_pattern.clear();
                self.regex_error = None;
                self.after_profile_change();
            }
            Err(e) => self.regex_error = Some(e.to_string()),
        }
    }

    /// Switches to Custom with an empty Regex field. The rows keep the
    /// previous regex until one is applied (`apply_custom_pattern`).
    pub fn select_custom(&mut self) {
        self.profile_id = None;
        self.custom_pattern.clear();
        self.regex_error = None;
    }

    /// Applies the regex of the field (Custom). Does nothing with an empty
    /// field.
    pub fn apply_custom_pattern(&mut self) {
        if self.custom_pattern.trim().is_empty() {
            return;
        }
        self.profile_id = None;
        match profile::compile_profile(&LogProfile::new("Custom", self.custom_pattern.clone())) {
            Ok(c) => {
                self.compiled = c;
                self.regex_error = None;
                self.after_profile_change();
            }
            Err(e) => self.regex_error = Some(e.to_string()),
        }
    }

    pub fn after_profile_change(&mut self) {
        self.filter.ensure_columns(self.compiled.columns.len());
        // The columns (and the level one) may have changed: recompile the
        // filter.
        self.recompile_filter();
        if self.job.is_some() {
            // A read or reparse with the previous profile was halfway: drop
            // it and reread the file with the new one.
            self.job = None;
            if let Some(path) = self.current_file.clone() {
                self.reload(&path);
                return;
            }
        }
        if self.store.len() >= self.bg_reparse_rows {
            // Many rows: reparsed in the background, arriving in batches.
            self.start_reparse();
        } else {
            // Reparse without rereading the disk. Keeps the half line
            // (`pending`): emptying the store lost it and its end arrived as
            // a broken row.
            self.store.reparse_with(&self.compiled);
        }
        self.on_data_replaced();
    }
}
