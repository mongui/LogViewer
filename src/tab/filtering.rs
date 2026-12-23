//! Filtering of the tab's rows: debounced recompilation, full recomputation
//! (on the worker thread for large logs) and incremental filtering of the
//! rows that keep arriving.

use std::time::{Duration, Instant};

use crossbeam_channel::TryRecvError;

use super::{FILTER_DEBOUNCE, Tab, Visible};
use crate::log::filter::CompiledFilter;
use crate::log::filter_worker::WorkerReq;

/// Up to this many rows the filter is recomputed right away on the UI;
/// with more the worker does it and the UI stays responsive.
pub(super) const SYNC_FILTER_ROWS: usize = 50_000;
/// Rows processed between checks of the time budget.
const ADVANCE_CHUNK: usize = 4096;

impl Tab {
    /// Call after every filter edit (typing, combo, checkbox). Debounced:
    /// the actual recomputation happens 150 ms after the last key.
    pub fn mark_filter_changed(&mut self) {
        self.filter_rev += 1;
        self.filter_edit_at = Some(Instant::now());
    }

    /// Clears every filter (search, level, columns and dates).
    pub fn clear_filters(&mut self) {
        let f = &mut self.filter;
        f.query.clear();
        f.level = None;
        for c in f.column_filters.iter_mut() {
            c.clear();
        }
        f.date_from.clear();
        f.date_to.clear();
        self.mark_filter_changed();
    }

    /// Applies the pending filter if the debounce elapsed. Returns true if a
    /// later wake-up is needed to apply it.
    pub fn flush_filter_debounce(&mut self) -> bool {
        if self.filter_rev == self.applied_filter_rev {
            return false;
        }
        let due = self
            .filter_edit_at
            .map(|t| t.elapsed() >= FILTER_DEBOUNCE)
            .unwrap_or(true);
        if due {
            self.recompile_filter();
            self.restart_filter();
            false
        } else {
            true
        }
    }

    /// Debounce time left (to schedule the repaint).
    pub fn debounce_remaining(&self) -> Option<Duration> {
        if self.filter_rev == self.applied_filter_rev {
            return None;
        }
        self.filter_edit_at
            .map(|t| FILTER_DEBOUNCE.saturating_sub(t.elapsed()))
    }

    /// Compiles the edited filter; the search regex error, if any, goes to
    /// `query_error`.
    pub(super) fn recompile_filter(&mut self) {
        let (active, error) = CompiledFilter::new(&self.filter, self.compiled.level_column());
        let active = active.with_time_range(
            &self.filter,
            self.compiled.time_column(),
            self.opts.keep_undated,
        );
        self.active = active;
        self.query_error = error;
        self.applied_filter_rev = self.filter_rev;
        self.filter_edit_at = None;
    }

    /// The rows were replaced (load, reload, reparse): the previous indices
    /// are no longer valid. Resets selection, levels and filter.
    pub(super) fn on_data_replaced(&mut self) {
        self.rate_samples.clear();
        // What was already there when opening or reloading doesn't alert.
        self.alert_checked = self.store.len();
        // Loading or reloading isn't new activity.
        self.seen_lines = self.store.lines();
        self.selected_cell = None;
        self.clear_line_selection();
        self.levels.clear();
        self.levels_upto = 0;
        self.clamp_pending = true;
        self.visible = Visible::Indices(Vec::new());
        self.restart_filter();
    }

    /// Rebuilds `visible` from scratch with the current filter. With many
    /// rows the worker computes it without copying them or blocking the UI
    /// (meanwhile the previous result is still shown); with few rows it is
    /// done right away.
    fn restart_filter(&mut self) {
        self.in_flight = None;
        if self.active.is_empty() {
            self.visible = Visible::All;
            self.filter_upto = self.store.len();
            return;
        }
        self.filter_upto = 0;
        if self.store.len() > SYNC_FILTER_ROWS && !self.worker_dead {
            let req = WorkerReq {
                rows: self.store.snapshot(),
                epoch: self.store.epoch,
                filter_rev: self.applied_filter_rev,
                filter: self.active.clone(),
            };
            if self.fw_tx.send(req).is_ok() {
                self.in_flight = Some((self.store.epoch, self.applied_filter_rev));
                return;
            }
            // The worker died: filter in chunks on the UI (`advance`).
            self.worker_dead = true;
        }
        self.visible = Visible::Indices(Vec::new());
        if self.store.len() <= SYNC_FILTER_ROWS {
            self.advance_filter(Instant::now(), Duration::MAX);
        }
    }

    /// Collects the worker's results; only accepts the expected
    /// recomputation.
    pub fn drain_worker_results(&mut self) {
        loop {
            match self.fw_rx.try_recv() {
                Ok(res) => {
                    if self.in_flight == Some((res.epoch, res.filter_rev)) {
                        self.in_flight = None;
                        self.visible = Visible::Indices(res.indices);
                        // Rows arriving later are filtered by `advance`.
                        self.filter_upto = res.covered;
                    }
                    // Otherwise it is stale: another recomputation was
                    // already requested.
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    // The worker died: filter in chunks on the UI.
                    self.worker_dead = true;
                    if self.in_flight.take().is_some() {
                        self.visible = Visible::Indices(Vec::new());
                        self.filter_upto = 0;
                    }
                    break;
                }
            }
        }
        // If the worker released the rows, those that arrived meanwhile go
        // back to the shared Vec.
        self.store.compact();
    }

    /// Incremental work per frame on the rows not processed yet (appends,
    /// batches of a load or what was left after a worker recomputation):
    /// counts levels and applies the current filter until `budget` runs
    /// out. Returns whether work is left.
    pub fn advance(&mut self, budget: Duration) -> bool {
        let start = Instant::now();
        let len = self.store.len();
        // 1. Levels (they don't depend on the filter).
        let level_col = self.compiled.level_column();
        while self.levels_upto < len && start.elapsed() < budget {
            let end = (self.levels_upto + ADVANCE_CHUNK).min(len);
            if let Some(col) = level_col {
                for i in self.levels_upto..end {
                    if let Some(row) = self.store.row(i) {
                        self.levels.add(row.cell(col));
                    }
                }
            }
            self.levels_upto = end;
        }
        if self.clamp_pending && self.levels_upto == len && self.job.is_none() {
            self.clamp_pending = false;
            self.clamp_level_filter();
        }
        // 2. Filter.
        self.advance_filter(start, budget);
        self.levels_upto < self.store.len() || self.filter_pending()
    }

    /// Applies the current filter to the rows from `filter_upto` until the
    /// budget runs out (unless a worker recomputation is expected).
    fn advance_filter(&mut self, start: Instant, budget: Duration) {
        if self.in_flight.is_some() {
            return;
        }
        let len = self.store.len();
        match &mut self.visible {
            Visible::All => self.filter_upto = len,
            Visible::Indices(indices) => {
                while self.filter_upto < len && start.elapsed() < budget {
                    let end = (self.filter_upto + ADVANCE_CHUNK).min(len);
                    for i in self.filter_upto..end {
                        if self.store.row(i).is_some_and(|r| self.active.matches(r)) {
                            indices.push(i);
                        }
                    }
                    self.filter_upto = end;
                }
            }
        }
    }

    /// An append joined lines to an already filtered row (a multiline record
    /// still arriving): evaluate again from it.
    pub(super) fn on_rows_merged(&mut self) {
        let Some(idx) = self.store.take_merged() else {
            return;
        };
        if self.in_flight.is_some() {
            // The worker may be filtering the previous version of the row.
            self.restart_filter();
            return;
        }
        if let Visible::Indices(v) = &mut self.visible
            && self.filter_upto > idx
        {
            while v.last().is_some_and(|&i| i >= idx) {
                v.pop();
            }
            self.filter_upto = idx;
        }
    }

    fn filter_pending(&self) -> bool {
        self.in_flight.is_none()
            && matches!(self.visible, Visible::Indices(_))
            && self.filter_upto < self.store.len()
    }

    /// If the chosen level no longer exists in the data (e.g. after changing
    /// profile), clears it. Only when counting ends after replacing data.
    fn clamp_level_filter(&mut self) {
        if let Some(lvl) = &self.filter.level
            && !self.levels.contains(lvl)
        {
            self.filter.level = None;
            self.filter_rev += 1;
            self.recompile_filter();
            self.restart_filter();
        }
    }

    /// Is filtering pending? To show "Filtering…" and repaint.
    pub fn is_filtering(&self) -> bool {
        self.in_flight.is_some()
            || self.filter_rev != self.applied_filter_rev
            || self.filter_pending()
    }

    /// Number of visible rows (all of them without a filter).
    pub fn visible_len(&self) -> usize {
        match &self.visible {
            Visible::All => self.store.len(),
            Visible::Indices(v) => v.len(),
        }
    }

    /// Visible position of store row `idx` (`None` if the filter hides it).
    /// The filtered indices are in increasing order.
    pub fn visible_pos(&self, idx: usize) -> Option<usize> {
        match &self.visible {
            Visible::All => (idx < self.store.len()).then_some(idx),
            Visible::Indices(v) => v.binary_search(&idx).ok(),
        }
    }

    /// Store index of visible row `i`.
    pub fn visible_row(&self, i: usize) -> Option<usize> {
        match &self.visible {
            Visible::All => (i < self.store.len()).then_some(i),
            Visible::Indices(v) => v.get(i).copied(),
        }
    }
}
