//! Minimap of the visible rows, drawn to the right of the grid: a mark per
//! row (severity and length of its first line), grouped into as many bands
//! as pixels the minimap is tall.

use std::time::{Duration, Instant};

use super::Tab;
use crate::log::filter::Severity;
use crate::log::store::Row;

/// Longest length a mark holds (in units of `LEN_UNIT` bytes).
pub const MAX_LEN: u8 = 63;
/// Bytes of the first line per length unit.
const LEN_UNIT: usize = 4;
/// While rows arrive, the bands are recomputed at most this often.
const TAIL_REFRESH: Duration = Duration::from_millis(250);

/// Severity of a mark, from the weakest to the strongest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tone {
    Other,
    Warn,
    Error,
}

/// What the minimap draws for a row (or a band of rows): its tone in the top
/// two bits and its length in the other six.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mark(u8);

impl Mark {
    pub fn new(tone: Tone, length: u8) -> Self {
        Mark(((tone as u8) << 6) | length.min(MAX_LEN))
    }

    pub fn tone(self) -> Tone {
        match self.0 >> 6 {
            2 => Tone::Error,
            1 => Tone::Warn,
            _ => Tone::Other,
        }
    }

    /// Length of the first line, from 0 to `MAX_LEN`.
    pub fn length(self) -> u8 {
        self.0 & MAX_LEN
    }

    /// The strongest tone and the longest length of both (a band never
    /// loses an ERROR of its rows).
    fn max(self, other: Mark) -> Mark {
        Mark::new(
            self.tone().max(other.tone()),
            self.length().max(other.length()),
        )
    }

    fn of(row: &Row, level_col: Option<usize>) -> Mark {
        let tone = match level_col.map(|c| Severity::of(row.cell(c))) {
            Some(Severity::Error) => Tone::Error,
            Some(Severity::Warn) => Tone::Warn,
            _ => Tone::Other,
        };
        let first_line = row.raw().split('\n').next().unwrap_or("");
        let length = (first_line.len() / LEN_UNIT).min(MAX_LEN as usize) as u8;
        Mark::new(tone, length)
    }
}

/// (store epoch, level column) the row marks were computed with.
type MarksKey = (u64, Option<usize>);

/// (store epoch, applied filter, visible rows, bands, rows with a mark) the
/// bands were computed with.
type BandsKey = (u64, u64, usize, usize, usize);

/// Minimap cache of a tab.
#[derive(Default)]
pub struct Minimap {
    marks_key: Option<MarksKey>,
    /// Mark of each store row (by index), computed incrementally.
    marks: Vec<Mark>,
    bands_key: Option<BandsKey>,
    computed_at: Option<Instant>,
    /// Mark of each band, from top to bottom.
    bands: Vec<Mark>,
}

/// Visible row at fraction `frac` of the height (0 = top, 1 = bottom) of a
/// minimap of `n` rows.
pub fn pos_at(frac: f32, n: usize) -> usize {
    let pos = (f64::from(frac.clamp(0.0, 1.0)) * n as f64) as usize;
    pos.min(n.saturating_sub(1))
}

/// Fraction of the height where visible row `pos` starts in a minimap of
/// `n` rows.
pub fn frac_of(pos: usize, n: usize) -> f32 {
    if n == 0 {
        0.0
    } else {
        (pos as f64 / n as f64) as f32
    }
}

/// Band (of `bands`) that visible row `pos` of `n` falls in.
fn band_of(pos: usize, n: usize, bands: usize) -> usize {
    (pos as u64 * bands as u64 / n as u64) as usize
}

impl Tab {
    /// Computes the marks of the rows that don't have one yet (all of them
    /// after a load, the new ones while tailing), within `budget`. Returns
    /// whether some are still missing.
    pub fn update_minimap_marks(&mut self, budget: Duration) -> bool {
        let level_col = self.compiled.level_column();
        let key = (self.store.epoch, level_col);
        let m = &mut self.minimap;
        if m.marks_key != Some(key) || m.marks.len() > self.store.len() {
            m.marks_key = Some(key);
            m.marks.clear();
            m.bands_key = None;
        }
        let start = Instant::now();
        while let Some(row) = self.store.row(m.marks.len()) {
            m.marks.push(Mark::of(row, level_col));
            if m.marks.len().is_multiple_of(4096) && start.elapsed() >= budget {
                break;
            }
        }
        m.marks.len() < self.store.len()
    }

    /// Minimap bands for a minimap `max_bands` pixels tall: one per visible
    /// row if they fit, otherwise each one groups the rows that fall in it.
    /// While rows arrive they are recomputed at most every `TAIL_REFRESH`.
    pub fn minimap_bands(&mut self, max_bands: usize) -> &[Mark] {
        let n = self.visible_len();
        let bands = n.min(max_bands);
        let key = (
            self.store.epoch,
            self.applied_filter_rev,
            n,
            bands,
            self.minimap.marks.len(),
        );
        let m = &self.minimap;
        let stale = match m.bands_key {
            None => true,
            Some(k) if k == key => false,
            // Only the rows (or their marks) grew.
            Some(k) if (k.0, k.1, k.3) == (key.0, key.1, key.3) => {
                m.computed_at.is_none_or(|at| at.elapsed() >= TAIL_REFRESH)
            }
            Some(_) => true,
        };
        if stale {
            let mut out = vec![Mark::default(); bands];
            for (pos, band) in (0..n).map(|p| (p, band_of(p, n, bands))) {
                let mark = self
                    .visible_row(pos)
                    .and_then(|idx| self.minimap.marks.get(idx))
                    .copied()
                    .unwrap_or_default();
                out[band] = out[band].max(mark);
            }
            let m = &mut self.minimap;
            m.bands = out;
            m.bands_key = Some(key);
            m.computed_at = Some(Instant::now());
        }
        &self.minimap.bands
    }
}
