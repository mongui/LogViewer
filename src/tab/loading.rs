//! Opening, tailing and reloading the tab's file, and the background reads
//! and reparses (see `loader`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, TryRecvError};

use super::Tab;
use crate::i18n::{t, tf};
use crate::log::loader::{self, JobMsg};
use crate::log::store::Probe;
use crate::log::watcher::{FileNotifier, watch_file};

/// Files (and append deltas) from this size on are read in the background.
pub(super) const BG_READ_BYTES: u64 = 8 * 1024 * 1024;
/// From this many rows on, reparsing after a profile change runs in the
/// background.
pub(super) const BG_REPARSE_ROWS: usize = 100_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobKind {
    /// Full load: the rows are replaced when the file is opened.
    Load,
    /// Large delta of an append: the rows are added at the end.
    Append,
    /// Reparse with another profile: the rows already left the store.
    Reparse,
}

/// Background read or reparse (see `loader`).
pub(super) struct Job {
    kind: JobKind,
    rx: Receiver<JobMsg>,
    /// For the progress: bytes to read (reads) or rows (reparse).
    total: u64,
    done: u64,
    /// Did it change the rows already? If it fails afterwards, reread from
    /// scratch.
    applied: bool,
    /// Pending fragment handed to the thread (append), in case it fails
    /// without having applied anything.
    pending_before: Vec<u8>,
    /// It is the load when opening the file (not a reload or an append): the
    /// app shows the progress modal if it takes long.
    opening: bool,
    started: Instant,
}

impl Job {
    fn new(
        kind: JobKind,
        rx: Receiver<JobMsg>,
        total: u64,
        applied: bool,
        pending_before: Vec<u8>,
    ) -> Self {
        Self {
            kind,
            rx,
            total,
            done: 0,
            applied,
            pending_before,
            opening: false,
            started: Instant::now(),
        }
    }

    /// Fraction completed (0..=1).
    fn progress(&self) -> f32 {
        self.done.min(self.total) as f32 / self.total.max(1) as f32
    }
}

impl Tab {
    pub fn open_file(&mut self, path: PathBuf, notifier: &FileNotifier) {
        self.show_histogram = false;
        // A previous read of this tab no longer matters.
        self.job = None;
        let size = match std::fs::File::open(&path).and_then(|f| f.metadata()) {
            Ok(m) => m.len(),
            Err(e) => {
                self.status = tf("status.open_failed", &[&path.display(), &e]);
                return;
            }
        };
        self.prefix_lines = 0;
        if !self.prefix.is_empty() {
            // Rotated series: the rotated files and the current one, on this
            // thread.
            let prefix = self.prefix.clone();
            match self.store.load_files(&prefix, &path, &self.compiled) {
                Ok((len, prefix_lines)) => {
                    self.file_len = len;
                    self.prefix_lines = prefix_lines;
                    self.status = tf(
                        "status.opened_series",
                        &[&path.display(), &prefix.len(), &self.store.len()],
                    );
                    self.on_data_replaced();
                }
                Err(e) => {
                    self.status = tf("status.open_failed", &[&path.display(), &e]);
                    return;
                }
            }
        } else if size >= self.bg_read_bytes {
            // Large: read in the background, the rows arrive in batches.
            self.start_read(&path, JobKind::Load, size);
            if let Some(job) = self.job.as_mut() {
                job.opening = true;
            }
        } else {
            match self.store.load_file(&path, &self.compiled) {
                Ok(len) => {
                    self.file_len = len;
                    self.status = tf("status.opened", &[&path.display(), &self.store.len(), &len]);
                    self.on_data_replaced();
                }
                Err(e) => {
                    self.status = tf("status.open_failed", &[&path.display(), &e]);
                    return;
                }
            }
        }
        // Coming from a favorite, the profile was applied before loading (see
        // `LogViewerApp::open_path`).
        self.current_file = Some(path.clone());
        // (Re)arm the watcher for this tab's file only. Every watcher
        // notifies through the same global channel.
        match watch_file(path, notifier.clone()) {
            Ok(w) => self._watcher = Some(w),
            Err(e) => {
                self.status = tf("status.no_watcher", &[&e]);
            }
        }
        // On open, jump to the end if follow is enabled.
        self.view.scroll_to_bottom_req = true;
    }

    /// Reads only the delta (append) or reloads after a truncate/rotation.
    /// The caller checks the global pause.
    pub fn poll_file_changes(&mut self) {
        // With a background read in progress, wait for it to end: the next
        // poll picks up whatever arrived meanwhile.
        if self.job.is_some() {
            return;
        }
        let Some(path) = self.current_file.clone() else {
            return;
        };
        // Cheap shortcut (without opening the file) for the usual case.
        let Ok(meta) = std::fs::metadata(&path) else {
            self.status = tf("status.gone", &[&path.display()]);
            return;
        };
        if meta.len() == self.file_len {
            return;
        }
        match self.store.probe(&path, self.file_len) {
            Ok(Probe::Unchanged) => {}
            Ok(Probe::Replaced) => self.reload(&path),
            Ok(Probe::Grew(delta)) if delta >= self.bg_read_bytes => {
                self.start_read(&path, JobKind::Append, meta.len());
            }
            Ok(Probe::Grew(_)) => {
                match self
                    .store
                    .append_from_offset(&path, self.file_len, &self.compiled)
                {
                    Ok(nl) => {
                        self.file_len = nl;
                        self.on_rows_merged();
                        self.status = tf("status.lines_bytes", &[&self.store.len(), &nl]);
                    }
                    Err(e) => self.status = tf("status.append_error", &[&e]),
                }
            }
            Err(e) => self.status = tf("status.read_error", &[&path.display(), &e]),
        }
    }

    /// Full reload after a truncate/rotation. If it can't be read, the
    /// current rows are kept and the next poll retries.
    pub(super) fn reload(&mut self, path: &Path) {
        self.job = None;
        // The log rotated or was emptied: the rotated files are no longer
        // its beginning.
        self.prefix.clear();
        self.prefix_lines = 0;
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if size >= self.bg_read_bytes {
            self.start_read(path, JobKind::Load, size);
            return;
        }
        match self.store.load_file(path, &self.compiled) {
            Ok(nl) => {
                self.file_len = nl;
                self.status = tf("status.reloaded", &[&self.store.len()]);
                self.on_data_replaced();
            }
            Err(e) => self.status = tf("status.reload_error", &[&e]),
        }
    }

    // ---------- background reads and reparses ----------

    /// Starts the background read: `Load` reads everything from the start
    /// and replaces the rows when the file is opened; `Append` reads from
    /// `file_len` continuing the pending line.
    fn start_read(&mut self, path: &Path, kind: JobKind, size: u64) {
        let append = kind == JobKind::Append;
        let (from, pending, expect_head) = if append {
            (
                self.file_len,
                self.store.take_pending(),
                Some(self.store.head().to_vec()),
            )
        } else {
            (0, Vec::new(), None)
        };
        let (next_line, continues) = if append {
            (self.store.lines(), !self.store.is_empty())
        } else {
            (0, false)
        };
        let rx = loader::spawn_read(
            path.to_path_buf(),
            from,
            pending.clone(),
            expect_head,
            self.compiled.clone(),
            next_line,
            continues,
        );
        self.job = Some(Job::new(
            kind,
            rx,
            size.saturating_sub(from),
            false,
            pending,
        ));
        self.update_job_status();
    }

    /// Takes the rows out of the store and reparses them in the background
    /// with the current profile.
    pub(super) fn start_reparse(&mut self) {
        let (base, overflow) = self.store.take_rows();
        let total = (base.len() + overflow.len()) as u64;
        let rx = loader::spawn_reparse(base, overflow, self.compiled.clone());
        self.job = Some(Job::new(JobKind::Reparse, rx, total, true, Vec::new()));
        self.update_job_status();
    }

    /// Background load when opening the file, if in progress: since when
    /// and progress (0..=1).
    pub fn opening_progress(&self) -> Option<(Instant, f32)> {
        let job = self.job.as_ref().filter(|j| j.opening)?;
        Some((job.started, job.progress()))
    }

    /// Progress (0..=1) of the read/reparse in progress, if any.
    pub fn job_progress(&self) -> Option<f32> {
        self.job.as_ref().map(Job::progress)
    }

    /// Is a background read or reparse in progress?
    pub fn is_loading(&self) -> bool {
        self.job.is_some()
    }

    /// Collects whatever the read/reparse thread produced, until `budget`
    /// runs out. Returns whether it is still in progress.
    pub fn pump_job(&mut self, budget: Duration) -> bool {
        let start = Instant::now();
        while let Some(job) = &self.job {
            let msg = match job.rx.try_recv() {
                Ok(msg) => msg,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => JobMsg::Failed(t("status.loader_died")),
            };
            self.on_job_msg(msg);
            if start.elapsed() >= budget {
                break;
            }
        }
        if self.job.is_some() {
            self.update_job_status();
            true
        } else {
            false
        }
    }

    fn on_job_msg(&mut self, msg: JobMsg) {
        let Some(kind) = self.job.as_ref().map(|j| j.kind) else {
            return;
        };
        match msg {
            JobMsg::Opened { head } => {
                if kind == JobKind::Load {
                    if let Some(job) = self.job.as_mut() {
                        job.applied = true;
                    }
                    self.store.reset_for_load(head);
                    self.on_data_replaced();
                } else {
                    self.store.refresh_head(head);
                }
            }
            JobMsg::Batch { rows, done } => {
                self.store.extend(rows, &self.compiled);
                self.on_rows_merged();
                if let Some(job) = self.job.as_mut() {
                    job.done = done;
                    job.applied = true;
                }
            }
            JobMsg::Done {
                offset,
                pending,
                lines,
            } => {
                self.job = None;
                if kind != JobKind::Reparse {
                    self.file_len = offset;
                    self.store.set_pending(pending);
                    self.store.set_lines(lines);
                }
                if kind == JobKind::Load {
                    self.seen_lines = lines;
                    self.alert_checked = self.store.len();
                }
                self.status = match kind {
                    JobKind::Load => {
                        let path = self
                            .current_file
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default();
                        tf("status.opened", &[&path, &self.store.len(), &offset])
                    }
                    JobKind::Append => tf("status.lines_bytes", &[&self.store.len(), &offset]),
                    JobKind::Reparse => tf("status.profile_applied", &[&self.store.len()]),
                };
            }
            JobMsg::Replaced => {
                // The append found another file (rotated): full reload.
                self.job = None;
                if let Some(path) = self.current_file.clone() {
                    self.reload(&path);
                }
            }
            JobMsg::Failed(e) => {
                self.status = tf("status.job_error", &[&e]);
                match self.job.take() {
                    Some(job) if job.applied => {
                        // Rows touched halfway: start from scratch and the
                        // next poll rereads the whole file.
                        self.store.clear();
                        self.file_len = 0;
                        self.on_data_replaced();
                    }
                    Some(job) if job.kind == JobKind::Append => {
                        self.store.set_pending(job.pending_before);
                    }
                    _ => {}
                }
            }
        }
    }

    fn update_job_status(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        let pct = job.done.min(job.total) * 100 / job.total.max(1);
        let what = match job.kind {
            JobKind::Load => t("status.job_loading"),
            JobKind::Append => t("status.job_append"),
            JobKind::Reparse => t("status.job_reparse"),
        };
        self.status = tf("status.progress", &[&what, &pct, &self.store.len()]);
    }
}
