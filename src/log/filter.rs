//! Row filters: level, global search, per-column text and date range.

use std::collections::HashMap;

use regex::Regex;

use super::store::Row;
use super::timestamp;

/// Filter state of a tab, as edited in the UI.
#[derive(Debug, Clone, Default)]
pub struct FilterState {
    /// `None` = no level filter.
    pub level: Option<String>,
    pub query: String,
    pub use_regex: bool,
    pub case_sensitive: bool,
    /// The search only highlights and is stepped through with F3; it doesn't
    /// hide rows.
    pub search_only: bool,
    /// Date range (`YYYY-MM-DD [HH[:MM[:SS]]]`; empty = no bound).
    pub date_from: String,
    pub date_to: String,
    /// One text per column (same order as `CompiledProfile::columns`).
    /// Empty = no filter for that column.
    pub column_filters: Vec<String>,
}

impl FilterState {
    pub fn ensure_columns(&mut self, n: usize) {
        if self.column_filters.len() != n {
            self.column_filters.resize(n, String::new());
        }
    }
}

/// Regex of the filter's search (the plain text, or the regex in regex
/// mode), honoring "Aa". `None` without a search or with an invalid regex.
/// Used for highlighting and for stepping through matches with F3.
pub fn search_regex(filter: &FilterState) -> Option<Regex> {
    let query = filter.query.trim();
    if query.is_empty() {
        return None;
    }
    let pattern = if filter.use_regex {
        query.to_string()
    } else {
        regex::escape(query)
    };
    regex::RegexBuilder::new(&pattern)
        .case_insensitive(!filter.case_sensitive)
        .build()
        .ok()
}

/// Level value for rows without a level. Choosing it in the level combo
/// (where it is shown translated, see the `level.empty` text) filters the
/// rows whose level cell is empty.
pub const EMPTY_LEVEL: &str = "(empty)";

/// Does the level cell `got` match the level chosen in the combo?
fn level_matches(want: &str, got: &str) -> bool {
    if want == EMPTY_LEVEL {
        got.trim().is_empty()
    } else {
        got == want
    }
}

/// Regex that searches `text` literally, case-insensitive unless
/// `case_sensitive`. `None` only if the text is absurdly long.
fn literal_regex(text: &str, case_sensitive: bool) -> Option<Regex> {
    let escaped = regex::escape(text);
    let pattern = if case_sensitive {
        escaped
    } else {
        format!("(?i){escaped}")
    };
    Regex::new(&pattern).ok()
}

/// Filter compiled once per change and evaluated row by row without
/// allocating: plain texts are searched with literal regexes (`(?i)` when
/// case-insensitive) instead of calling `to_lowercase()` on every row.
/// Order: exact level → column filters → global search over `raw`.
#[derive(Debug, Clone, Default)]
pub struct CompiledFilter {
    /// (level column, chosen level).
    level: Option<(usize, String)>,
    /// One regex per non-empty column filter.
    columns: Vec<(usize, Regex)>,
    query: Option<Regex>,
    /// (date column, from, to) in milliseconds.
    time: Option<(usize, Option<i64>, Option<i64>)>,
    keep_undated: bool,
}

impl CompiledFilter {
    /// Compiles `filter`. If the search regex is invalid only the search is
    /// ignored (level and columns still apply) and the readable error is
    /// returned.
    pub fn new(filter: &FilterState, level_col: Option<usize>) -> (Self, Option<String>) {
        let level = level_col.zip(filter.level.clone());
        let columns = filter
            .column_filters
            .iter()
            .enumerate()
            .filter(|(_, text)| !text.trim().is_empty())
            .filter_map(|(ci, text)| Some((ci, literal_regex(text.trim(), false)?)))
            .collect();
        let q = filter.query.trim();
        let (query, error) = if q.is_empty() {
            (None, None)
        } else if filter.use_regex {
            let pattern = if filter.case_sensitive {
                filter.query.clone()
            } else {
                format!("(?i){}", filter.query)
            };
            match Regex::new(&pattern) {
                Ok(re) => (Some(re), None),
                Err(e) => (None, Some(e.to_string())),
            }
        } else {
            (literal_regex(q, filter.case_sensitive), None)
        };
        // "Highlight only": the search doesn't filter (the regex error is
        // still shown).
        let query = if filter.search_only { None } else { query };
        (
            Self {
                level,
                columns,
                query,
                time: None,
                keep_undated: false,
            },
            error,
        )
    }

    /// Adds the date range of `filter` over column `time_col` (if the log has
    /// dates and some bound is valid). `keep_undated`: rows without a
    /// recognizable date are shown (otherwise they are hidden).
    pub fn with_time_range(
        mut self,
        filter: &FilterState,
        time_col: Option<usize>,
        keep_undated: bool,
    ) -> Self {
        let from = timestamp::parse_bound(&filter.date_from, false);
        let to = timestamp::parse_bound(&filter.date_to, true);
        self.time = time_col
            .filter(|_| from.is_some() || to.is_some())
            .map(|c| (c, from, to));
        self.keep_undated = keep_undated;
        self
    }

    /// Nothing to filter: every row is visible.
    pub fn is_empty(&self) -> bool {
        self.level.is_none()
            && self.columns.is_empty()
            && self.query.is_none()
            && self.time.is_none()
    }

    pub fn matches(&self, row: &Row) -> bool {
        // Out of range, or without a recognizable date: not shown.
        if let Some((col, from, to)) = self.time {
            match timestamp::parse(row.cell(col)) {
                Some(t) if from.is_some_and(|f| t < f) || to.is_some_and(|to| t > to) => {
                    return false;
                }
                Some(_) => {}
                None if !self.keep_undated => return false,
                None => {}
            }
        }
        if let Some((col, want)) = &self.level
            && !level_matches(want, row.cell(*col))
        {
            return false;
        }
        self.columns
            .iter()
            .all(|(ci, re)| re.is_match(row.cell(*ci)))
            && self.query.as_ref().is_none_or(|re| re.is_match(row.raw()))
    }
}

/// Severity of a level cell, used for colors, the histogram and F4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warn,
    Info,
    Debug,
    Other,
}

impl Severity {
    /// Classifies a level cell (exact, case-sensitive match).
    pub fn of(level: &str) -> Self {
        match level {
            "ERROR" | "FATAL" => Severity::Error,
            "WARN" | "WARNING" => Severity::Warn,
            "INFO" => Severity::Info,
            "DEBUG" | "TRACE" => Severity::Debug,
            _ => Severity::Other,
        }
    }
}

/// Count of the level column values for the combo. Updated row by row as
/// data arrives (without walking everything on each append).
#[derive(Debug, Default)]
pub struct LevelCounts {
    counts: HashMap<Box<str>, usize>,
    /// View sorted by name; rebuilt only when something changed.
    sorted: Vec<(String, usize)>,
    dirty: bool,
}

impl LevelCounts {
    pub fn clear(&mut self) {
        self.counts.clear();
        self.sorted.clear();
        self.dirty = false;
    }

    pub fn add(&mut self, cell: &str) {
        let key = if cell.trim().is_empty() {
            EMPTY_LEVEL
        } else {
            cell
        };
        match self.counts.get_mut(key) {
            Some(n) => *n += 1,
            None => {
                self.counts.insert(key.into(), 1);
            }
        }
        self.dirty = true;
    }

    pub fn contains(&self, level: &str) -> bool {
        self.counts.contains_key(level)
    }

    /// Levels with their count, sorted by name.
    pub fn sorted(&mut self) -> &[(String, usize)] {
        if self.dirty {
            let mut v: Vec<(String, usize)> = self
                .counts
                .iter()
                .map(|(k, &n)| (k.to_string(), n))
                .collect();
            v.sort();
            self.sorted = v;
            self.dirty = false;
        }
        &self.sorted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::parser::parse_record;
    use crate::test_util::compiled;

    /// Rows parsed with a simple `level msg` profile (level in column 0).
    fn rows(lines: &[&str]) -> Vec<Row> {
        let c = compiled(r"^(?P<level>[A-Z]*)\s*(?P<msg>.*)$");
        lines
            .iter()
            .map(|l| parse_record(l.to_string(), &c, 0))
            .collect()
    }

    fn run(rows: &[Row], filter: &FilterState) -> Vec<usize> {
        let (f, err) = CompiledFilter::new(filter, Some(0));
        assert!(err.is_none(), "{err:?}");
        (0..rows.len()).filter(|&i| f.matches(&rows[i])).collect()
    }

    #[test]
    fn empty_level_filter_matches_rows_without_level() {
        let r = rows(&[
            "INFO startup",
            "no level",
            "ERROR failure",
            "another without level",
        ]);
        let mut levels = LevelCounts::default();
        for row in &r {
            levels.add(row.cell(0));
        }
        assert_eq!(
            levels.sorted(),
            [
                (EMPTY_LEVEL.to_string(), 2),
                ("ERROR".to_string(), 1),
                ("INFO".to_string(), 1)
            ]
        );
        let f = FilterState {
            level: Some(EMPTY_LEVEL.to_string()),
            ..Default::default()
        };
        assert_eq!(run(&r, &f), vec![1, 3]);
        let f = FilterState {
            level: Some("ERROR".to_string()),
            ..Default::default()
        };
        assert_eq!(run(&r, &f), vec![2]);
    }

    #[test]
    fn column_filters_and_query_modes() {
        let r = rows(&["INFO Disk full", "ERROR disk broken", "INFO network down ñ"]);
        // Column filter: case-insensitive substring.
        let f = FilterState {
            column_filters: vec![String::new(), " DISK ".to_string()],
            ..Default::default()
        };
        assert_eq!(run(&r, &f), vec![0, 1]);
        // Text search without Aa (also with non-ASCII and regex characters).
        let f = FilterState {
            query: "disk".to_string(),
            ..Default::default()
        };
        assert_eq!(run(&r, &f), vec![0, 1]);
        let f = FilterState {
            query: "DOWN Ñ".to_string(),
            ..Default::default()
        };
        assert_eq!(run(&r, &f), vec![2]);
        let r2 = rows(&["INFO cost (x+1)", "INFO cost x1"]);
        let f = FilterState {
            query: "(x+1)".to_string(),
            ..Default::default()
        };
        assert_eq!(run(&r2, &f), vec![0], "literal text, not a regex");
        // With Aa.
        let f = FilterState {
            query: "disk".to_string(),
            case_sensitive: true,
            ..Default::default()
        };
        assert_eq!(run(&r, &f), vec![1]);
        // Regex (without Aa it adds (?i)).
        let f = FilterState {
            query: r"^info .*(full|ñ)$".to_string(),
            use_regex: true,
            ..Default::default()
        };
        assert_eq!(run(&r, &f), vec![0, 2]);
    }

    #[test]
    fn invalid_query_regex_keeps_other_filters() {
        let r = rows(&["INFO a", "ERROR b"]);
        let f = FilterState {
            level: Some("ERROR".to_string()),
            query: "(".to_string(),
            use_regex: true,
            ..Default::default()
        };
        let (cf, err) = CompiledFilter::new(&f, Some(0));
        assert!(err.is_some());
        assert!(!cf.matches(&r[0]) && cf.matches(&r[1]));
    }

    #[test]
    fn empty_filter_and_missing_level_column() {
        let (f, _) = CompiledFilter::new(&FilterState::default(), Some(0));
        assert!(f.is_empty());
        // Level chosen but the profile has no level column: no filtering.
        let st = FilterState {
            level: Some("ERROR".to_string()),
            ..Default::default()
        };
        let (f, _) = CompiledFilter::new(&st, None);
        assert!(f.is_empty());
    }
}
