//! Minimap of the visible rows, drawn to the right of the grid: a thin line
//! per row with the words of its message, colored by severity. If they don't
//! all fit, each line (band) stands for several rows and shows one of them.

use std::time::{Duration, Instant};

use super::Tab;
use crate::log::filter::Severity;
use crate::log::store::Row;

/// Characters of the message that are drawn (one per pixel: the width of the
/// widest minimap).
const MAX_CHARS: usize = 200;
/// While rows arrive, the bands are recomputed at most this often.
const TAIL_REFRESH: Duration = Duration::from_millis(250);

/// Severity of a row, from the weakest to the strongest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Tone {
    #[default]
    Other,
    Warn,
    Error,
}

impl Tone {
    fn of(row: &Row, level_col: Option<usize>) -> Tone {
        match level_col.map(|c| Severity::of(row.cell(c))) {
            Some(Severity::Error) => Tone::Error,
            Some(Severity::Warn) => Tone::Warn,
            _ => Tone::Other,
        }
    }
}

/// A line of the minimap.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Band {
    pub tone: Tone,
    /// Words of the message: columns (in characters) where each one starts
    /// and ends.
    pub words: Vec<(u8, u8)>,
}

/// Words of the first line of the message of `row` (of the whole row if it
/// doesn't match the profile).
fn words_of(row: &Row, msg_col: Option<usize>) -> Vec<(u8, u8)> {
    let text = match msg_col {
        Some(c) if row.matched => row.cell(c),
        _ => row.raw(),
    };
    let first_line = text.lines().next().unwrap_or("");
    let mut words: Vec<(u8, u8)> = Vec::new();
    let mut in_word = false;
    for (i, ch) in first_line.chars().take(MAX_CHARS).enumerate() {
        let ink = !ch.is_whitespace();
        let end = i as u8 + 1;
        match words.last_mut() {
            Some(word) if ink && in_word => word.1 = end,
            _ if ink => words.push((i as u8, end)),
            _ => {}
        }
        in_word = ink;
    }
    words
}

/// (store epoch, level column) the tones were computed with.
type TonesKey = (u64, Option<usize>);

/// (store epoch, applied filter, visible rows, bands, rows with a tone) the
/// bands were computed with.
type BandsKey = (u64, u64, usize, usize, usize);

/// Minimap cache of a tab.
#[derive(Default)]
pub struct Minimap {
    tones_key: Option<TonesKey>,
    /// Tone of each store row (by index), computed incrementally.
    tones: Vec<Tone>,
    bands_key: Option<BandsKey>,
    computed_at: Option<Instant>,
    /// Bands from top to bottom.
    bands: Vec<Band>,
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
    /// Computes the tone of the rows that don't have one yet (all of them
    /// after a load, the new ones while tailing), within `budget`. Returns
    /// whether some are still missing.
    pub fn update_minimap_tones(&mut self, budget: Duration) -> bool {
        let level_col = self.compiled.level_column();
        let key = (self.store.epoch, level_col);
        let m = &mut self.minimap;
        if m.tones_key != Some(key) || m.tones.len() > self.store.len() {
            m.tones_key = Some(key);
            m.tones.clear();
            m.bands_key = None;
        }
        let start = Instant::now();
        while let Some(row) = self.store.row(m.tones.len()) {
            m.tones.push(Tone::of(row, level_col));
            if m.tones.len().is_multiple_of(4096) && start.elapsed() >= budget {
                break;
            }
        }
        m.tones.len() < self.store.len()
    }

    /// Bands of a minimap with room for `max_bands` lines: one per visible
    /// row if they fit. Otherwise each one groups the rows that fall in it
    /// and shows the first of the most severe ones: a real message, and an
    /// ERROR is never lost. While rows arrive they are recomputed at most
    /// every `TAIL_REFRESH`.
    pub fn minimap_bands(&mut self, max_bands: usize) -> &[Band] {
        let n = self.visible_len();
        let bands = n.min(max_bands);
        let key = (
            self.store.epoch,
            self.applied_filter_rev,
            n,
            bands,
            self.minimap.tones.len(),
        );
        let m = &self.minimap;
        let stale = match m.bands_key {
            None => true,
            Some(k) if k == key => false,
            // Only the rows (or their tones) grew.
            Some(k) if (k.0, k.1, k.3) == (key.0, key.1, key.3) => {
                m.computed_at.is_none_or(|at| at.elapsed() >= TAIL_REFRESH)
            }
            Some(_) => true,
        };
        if stale {
            // (tone, store row) shown by each band.
            let mut shown: Vec<Option<(Tone, usize)>> = vec![None; bands];
            if bands > 0 {
                for pos in 0..n {
                    let Some(idx) = self.visible_row(pos) else {
                        continue;
                    };
                    let tone = self.minimap.tones.get(idx).copied().unwrap_or_default();
                    let band = &mut shown[band_of(pos, n, bands)];
                    if band.is_none_or(|(t, _)| tone > t) {
                        *band = Some((tone, idx));
                    }
                }
            }
            let msg_col = self.compiled.message_column();
            let out = shown
                .into_iter()
                .map(|band| {
                    let Some((tone, idx)) = band else {
                        return Band::default();
                    };
                    let row = self.store.row(idx);
                    Band {
                        tone,
                        words: row.map_or_else(Vec::new, |r| words_of(r, msg_col)),
                    }
                })
                .collect();
            let m = &mut self.minimap;
            m.bands = out;
            m.bands_key = Some(key);
            m.computed_at = Some(Instant::now());
        }
        &self.minimap.bands
    }
}
