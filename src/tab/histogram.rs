//! Time histogram of the visible rows and other date helpers.

use std::time::{Duration, Instant};

use super::Tab;
use crate::log::filter::Severity;
use crate::log::timestamp;

/// A bucket of the time histogram.
#[derive(Debug, Clone, PartialEq)]
pub struct Bucket {
    /// Start of the bucket (ms, see `timestamp`).
    pub start: i64,
    pub errors: usize,
    pub warns: usize,
    pub others: usize,
    /// First visible row of the bucket (to jump to it).
    pub first_pos: usize,
}

/// (store epoch, applied filter, visible rows, fixed bucket minutes) a
/// histogram was computed with.
type HistogramKey = (u64, u64, usize, u64);

/// Histogram of the visible rows by time buckets.
pub struct Histogram {
    key: HistogramKey,
    computed_at: Instant,
    /// Duration of each bucket (ms).
    pub bucket_ms: i64,
    pub buckets: Vec<Bucket>,
}

/// Possible buckets: 1, 5, 15 and 30 min, 1, 3, 6 and 12 h and 1 day.
const BUCKET_SIZES_MS: [i64; 9] = [
    60_000, 300_000, 900_000, 1_800_000, 3_600_000, 10_800_000, 21_600_000, 43_200_000, 86_400_000,
];

/// At most this many buckets (the smallest bucket meeting it is chosen).
const MAX_BUCKETS: i64 = 240;

impl Tab {
    /// Date of the last row with a recognizable one (looking at the last 1000
    /// rows at most), for the "last N minutes" shortcuts.
    pub fn last_timestamp(&self) -> Option<i64> {
        let col = self.compiled.time_column()?;
        let len = self.store.len();
        (len.saturating_sub(1000)..len)
            .rev()
            .filter_map(|i| self.store.row(i))
            .find_map(|r| timestamp::parse(r.cell(col)))
    }

    /// Histogram of the visible rows by time buckets, colored by level. It
    /// is recomputed when the visible rows change (at most once per second
    /// while lines arrive). `None` without a date column or without
    /// recognizable dates.
    pub fn histogram(&mut self) -> Option<&Histogram> {
        let time_col = self.compiled.time_column()?;
        let key = (
            self.store.epoch,
            self.applied_filter_rev,
            self.visible_len(),
            self.opts.histogram_bucket_min,
        );
        let stale = match &self.histogram {
            None => true,
            Some(h) if h.key == key => false,
            // Only the rows grew (tail): no more than once per second.
            Some(h) if h.key.0 == key.0 && h.key.1 == key.1 && h.key.3 == key.3 => {
                h.computed_at.elapsed() >= Duration::from_secs(1)
            }
            Some(_) => true,
        };
        if stale {
            self.histogram = self.compute_histogram(time_col, key);
        }
        self.histogram.as_ref()
    }

    fn compute_histogram(&self, time_col: usize, key: HistogramKey) -> Option<Histogram> {
        let level_col = self.compiled.level_column();
        // (pos, ms, severity)
        let mut points = Vec::new();
        for p in 0..self.visible_len() {
            let Some(r) = self.visible_row(p).and_then(|idx| self.store.row(idx)) else {
                continue;
            };
            let Some(ms) = timestamp::parse(r.cell(time_col)) else {
                continue;
            };
            let severity = level_col.map_or(Severity::Other, |c| Severity::of(r.cell(c)));
            points.push((p, ms, severity));
        }
        let min = points.iter().map(|x| x.1).min()?;
        let max = points.iter().map(|x| x.1).max()?;
        let span = (max - min).max(1);
        // Fixed bucket (Preferences), without exceeding a reasonable number of
        // buckets; otherwise the smallest one that fits.
        let fixed = self.opts.histogram_bucket_min as i64 * 60_000;
        let bucket_ms = if fixed > 0 {
            fixed.max(span / 5000 + 1)
        } else {
            *BUCKET_SIZES_MS
                .iter()
                .find(|&&b| span / b < MAX_BUCKETS)
                .unwrap_or(&BUCKET_SIZES_MS[BUCKET_SIZES_MS.len() - 1])
        };
        let first = min - min.rem_euclid(bucket_ms);
        let n = ((max - first) / bucket_ms + 1) as usize;
        let mut buckets: Vec<Bucket> = (0..n)
            .map(|k| Bucket {
                start: first + k as i64 * bucket_ms,
                errors: 0,
                warns: 0,
                others: 0,
                first_pos: usize::MAX,
            })
            .collect();
        for (p, ms, severity) in points {
            let b = &mut buckets[((ms - first) / bucket_ms) as usize];
            match severity {
                Severity::Error => b.errors += 1,
                Severity::Warn => b.warns += 1,
                _ => b.others += 1,
            }
            b.first_pos = b.first_pos.min(p);
        }
        Some(Histogram {
            key,
            computed_at: Instant::now(),
            bucket_ms,
            buckets,
        })
    }
}
