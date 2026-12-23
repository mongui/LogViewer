//! Moving around the tab: go to line, search matches (F3), problem levels
//! (F4), bookmarks and the line selection.

use super::Tab;
use crate::i18n::tf;
use crate::log::filter;

/// Search matches among the visible rows, computed incrementally (new rows
/// are checked when they arrive).
pub(super) struct SearchHits {
    /// (search, regex, Aa, store epoch, applied filter): if anything
    /// changes, it is recomputed from scratch.
    key: (String, bool, bool, u64, u64),
    re: Option<regex::Regex>,
    /// Visible rows already checked.
    scanned: usize,
    /// Matching visible positions, in order.
    positions: Vec<usize>,
}

/// Index in `positions` (visible positions in order) of the next (or
/// previous) one after `cur`, wrapping around. `positions` can't be empty.
fn step_index(positions: &[usize], cur: Option<usize>, forward: bool) -> usize {
    let n = positions.len();
    match (forward, cur) {
        (true, Some(c)) => positions.partition_point(|&p| p <= c) % n,
        (true, None) => 0,
        (false, Some(c)) => positions
            .partition_point(|&p| p < c)
            .checked_sub(1)
            .unwrap_or(n - 1),
        (false, None) => n - 1,
    }
}

impl Tab {
    /// Row (store index) containing physical line `line` (1 = first): the one
    /// starting at it or the multiline record including it. `None` if the
    /// file has fewer lines.
    pub fn row_of_line(&self, line: u64) -> Option<usize> {
        let line0 = line.checked_sub(1)?;
        let len = self.store.len();
        // Rows are in line order: the last one starting <= line0.
        let (mut lo, mut hi) = (0, len);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.store.row(mid).is_some_and(|r| r.line() <= line0) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let idx = lo.checked_sub(1)?;
        let r = self.store.row(idx)?;
        (line0 < r.line() + r.line_count() as u64).then_some(idx)
    }

    /// Go to line `line`: selects it and brings the view to it (without
    /// Follow tail). If the filter hides it, goes to the nearest visible one.
    /// Returns the message for the status bar.
    pub fn go_to_line(&mut self, line: u64) -> String {
        let Some(idx) = self.row_of_line(line) else {
            return tf("goto.out_of_range", &[&line, &self.store.lines()]);
        };
        self.follow_tail = false;
        self.selected_cell = None;
        self.selected_lines.clear();
        self.selected_lines.insert(idx);
        self.line_anchor = Some(idx);
        if let Some(pos) = self.visible_pos(idx) {
            self.view.scroll_to_pos = Some(pos);
            return tf("goto.done", &[&line]);
        }
        // Hidden by the filter: the next visible one (or the last one).
        let pos = (0..self.visible_len())
            .find(|&p| self.visible_row(p).is_some_and(|i| i > idx))
            .or_else(|| self.visible_len().checked_sub(1));
        self.view.scroll_to_pos = pos;
        tf("goto.hidden", &[&line])
    }

    // ---------- search matches (F3) and levels (F4) ----------

    /// Updates `search_hits` and returns the visible positions matching the
    /// search.
    pub fn search_positions(&mut self) -> &[usize] {
        let f = &self.filter;
        let key = (
            f.query.trim().to_string(),
            f.use_regex,
            f.case_sensitive,
            self.store.epoch,
            self.applied_filter_rev,
        );
        let mut hits = match self.search_hits.take() {
            Some(h) if h.key == key => h,
            _ => SearchHits {
                re: filter::search_regex(&self.filter),
                key,
                scanned: 0,
                positions: Vec::new(),
            },
        };
        let len = self.visible_len();
        if hits.scanned > len {
            hits.scanned = 0;
            hits.positions.clear();
        }
        // The last row checked is checked again: an append may have joined
        // lines to it (multiline record).
        let from = hits.scanned.saturating_sub(1);
        hits.positions.retain(|&p| p < from);
        if let Some(re) = &hits.re {
            for p in from..len {
                if self
                    .visible_row(p)
                    .and_then(|idx| self.store.row(idx))
                    .is_some_and(|r| re.is_match(r.raw()))
                {
                    hits.positions.push(p);
                }
            }
        }
        hits.scanned = len;
        &self.search_hits.insert(hits).positions
    }

    /// Visible position of the selected row (the reference one).
    fn current_pos(&self) -> Option<usize> {
        self.line_anchor.and_then(|idx| self.visible_pos(idx))
    }

    /// Selects visible row `pos` and brings the view to it.
    pub fn select_pos(&mut self, pos: usize) {
        let Some(idx) = self.visible_row(pos) else {
            return;
        };
        self.follow_tail = false;
        self.selected_cell = None;
        self.selected_lines.clear();
        self.selected_lines.insert(idx);
        self.line_anchor = Some(idx);
        self.view.scroll_to_pos = Some(pos);
    }

    /// Next (or previous) search match from the selected row, wrapping
    /// around. Returns whether there was any.
    pub fn goto_search_hit(&mut self, forward: bool) -> bool {
        let cur = self.current_pos();
        let hits = self.search_positions();
        if hits.is_empty() {
            return false;
        }
        let pos = hits[step_index(hits, cur, forward)];
        self.select_pos(pos);
        true
    }

    /// "Current of total" counter: current = number (1..) of the selected
    /// match, if the selected row is one.
    pub fn search_counter(&mut self) -> (Option<usize>, usize) {
        let cur = self.current_pos();
        let hits = self.search_positions();
        let current = cur.and_then(|c| hits.binary_search(&c).ok()).map(|i| i + 1);
        (current, hits.len())
    }

    /// Next (or previous) visible row with one of the problem levels
    /// (`TabOptions::problem_levels`) from the selected one, wrapping around,
    /// without touching the filter. Returns whether there is one.
    pub fn goto_problem(&mut self, forward: bool) -> bool {
        let Some(col) = self.compiled.level_column() else {
            return false;
        };
        let n = self.visible_len();
        if n == 0 {
            return false;
        }
        let is_problem = |tab: &Self, p: usize| {
            tab.visible_row(p)
                .and_then(|idx| tab.store.row(idx))
                .is_some_and(|r| {
                    let level = r.cell(col);
                    tab.opts
                        .problem_levels
                        .iter()
                        .any(|l| l.eq_ignore_ascii_case(level))
                })
        };
        let start = self.current_pos();
        for k in 1..=n {
            let p = match (forward, start) {
                (true, Some(c)) => (c + k) % n,
                (true, None) => k - 1,
                (false, Some(c)) => (c + n - k % n) % n,
                (false, None) => n - k,
            };
            if is_problem(self, p) {
                self.select_pos(p);
                return true;
            }
        }
        false
    }

    // ---------- bookmarks ----------

    /// Bookmark color of row `idx` (store index), if it has one.
    pub fn bookmark_of(&self, idx: usize) -> Option<u8> {
        let line = self.store.row(idx)?.line();
        self.bookmarks.get(&line).copied()
    }

    /// Sets (with `Some(color)`) or removes the bookmark of row `idx`.
    pub fn set_bookmark(&mut self, idx: usize, color: Option<u8>) {
        let Some(line) = self.store.row(idx).map(|r| r.line()) else {
            return;
        };
        match color {
            Some(c) => self.bookmarks.insert(line, c),
            None => self.bookmarks.remove(&line),
        };
    }

    /// Next (or previous) visible row with a bookmark, wrapping around.
    pub fn goto_bookmark(&mut self, forward: bool) -> bool {
        let mut positions: Vec<usize> = self
            .bookmarks
            .keys()
            .filter_map(|&line| self.row_of_line(line + 1))
            .filter(|&idx| {
                self.store
                    .row(idx)
                    .is_some_and(|r| self.bookmarks.contains_key(&r.line()))
            })
            .filter_map(|idx| self.visible_pos(idx))
            .collect();
        positions.dedup();
        if positions.is_empty() {
            return false;
        }
        let cur = self.selected_row().and_then(|idx| self.visible_pos(idx));
        let pos = positions[step_index(&positions, cur, forward)];
        self.select_pos(pos);
        true
    }

    // ---------- selection ----------

    /// Selected row (store index), if any.
    pub fn selected_row(&self) -> Option<usize> {
        self.line_anchor.or(self.selected_cell.map(|(idx, _)| idx))
    }

    pub fn clear_line_selection(&mut self) {
        self.selected_lines.clear();
        self.line_anchor = None;
        self.line_drag = false;
    }

    /// Click on the number of visible row `pos`: without modifiers it
    /// selects only that one; Ctrl adds/removes it; Shift selects from the
    /// anchor (Ctrl+Shift adds the range to the existing selection).
    pub fn click_line(&mut self, pos: usize, ctrl: bool, shift: bool) {
        let Some(idx) = self.visible_row(pos) else {
            return;
        };
        self.selected_cell = None;
        if shift && self.line_anchor.and_then(|a| self.visible_pos(a)).is_some() {
            self.select_line_range(pos, ctrl);
        } else if ctrl {
            if !self.selected_lines.remove(&idx) {
                self.selected_lines.insert(idx);
            }
            self.line_anchor = Some(idx);
        } else {
            self.selected_lines.clear();
            self.selected_lines.insert(idx);
            self.line_anchor = Some(idx);
        }
    }

    /// Selects the visible rows between the anchor and `pos` (both
    /// included). `add`: keeps the previous selection.
    pub fn select_line_range(&mut self, pos: usize, add: bool) {
        let Some(from) = self.line_anchor.and_then(|a| self.visible_pos(a)) else {
            return;
        };
        if !add {
            self.selected_lines.clear();
        }
        let (a, b) = (from.min(pos), from.max(pos));
        for p in a..=b {
            if let Some(idx) = self.visible_row(p) {
                self.selected_lines.insert(idx);
            }
        }
    }

    /// Selects every visible row (Ctrl+A).
    pub fn select_all_lines(&mut self) {
        self.selected_cell = None;
        self.selected_lines = (0..self.visible_len())
            .filter_map(|p| self.visible_row(p))
            .collect();
        self.line_anchor = self.visible_row(0);
    }

    /// Text of the selected cell (or the raw line for the `#` column).
    pub fn selected_text(&self) -> Option<String> {
        let (si, ci) = self.selected_cell?;
        let row = self.store.row(si)?;
        let text = if ci == usize::MAX {
            row.raw()
        } else {
            row.cell(ci)
        };
        Some(text.to_string())
    }
}
