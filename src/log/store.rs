//! Row storage of a tab: reading files into rows (grouping multiline
//! records), appending tail data and detecting rotation.

use std::fs::File;
use std::io::{BufReader, ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::parser::{decode_bytes, parse_record};
use super::profile::CompiledProfile;

/// A grid row: the original line and where each cell starts and ends inside
/// it. Every cell is a slice of the line (a capture, or the whole line when
/// it doesn't match), so the text is stored once and each row costs two
/// allocations instead of one per cell.
#[derive(Debug, Clone)]
pub struct Row {
    raw: Box<str>,
    /// Byte range of `raw` for each column.
    spans: Box<[(u32, u32)]>,
    pub matched: bool,
    /// Physical line of the file (0 = first) where the row starts.
    line: u32,
    /// Physical lines it spans (fits in u16: `MAX_RECORD_LINES`). Computed
    /// once: the grid queries it every frame for the row height.
    lines: u16,
    /// Continuation lines of the last row already stored (they arrive in an
    /// append): `LogStore::extend` joins them to it instead of adding a row.
    cont: bool,
}

impl Row {
    pub fn new(raw: String, spans: Vec<(u32, u32)>, matched: bool) -> Self {
        let lines = raw.bytes().filter(|b| *b == b'\n').count() + 1;
        Self {
            lines: lines.min(u16::MAX as usize) as u16,
            raw: raw.into_boxed_str(),
            spans: spans.into_boxed_slice(),
            matched,
            line: 0,
            cont: false,
        }
    }

    pub fn at_line(mut self, line: u64) -> Self {
        self.line = line.min(u32::MAX as u64) as u32;
        self
    }

    /// Physical line (0 = first) where the row starts.
    pub fn line(&self) -> u64 {
        self.line as u64
    }

    /// Physical lines it spans (more than one in multiline records).
    pub fn line_count(&self) -> usize {
        self.lines as usize
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// Text of cell `i` ("" if the row doesn't have that column).
    pub fn cell(&self, i: usize) -> &str {
        self.spans
            .get(i)
            .map_or("", |&(a, b)| &self.raw[a as usize..b as usize])
    }

    /// Returns the original line (to reparse it without copying it).
    pub fn into_raw(self) -> String {
        self.raw.into_string()
    }
}

/// Bytes at the beginning of the file kept as a fingerprint to detect that
/// it was replaced (rotated) even if the new one is already bigger.
const HEAD_LEN: usize = 1024;

/// Result of comparing the file on disk with what was already read.
#[derive(Debug, PartialEq, Eq)]
pub enum Probe {
    /// Nothing new.
    Unchanged,
    /// Same file with new bytes at the end (how many): reading the delta is
    /// enough.
    Grew(u64),
    /// Truncated, rotated or replaced: reload it entirely.
    Replaced,
}

/// Reads the first `HEAD_LEN` bytes (or fewer if the file is shorter).
pub fn read_head(file: &mut File) -> std::io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(0))?;
    let mut head = Vec::with_capacity(HEAD_LEN);
    file.by_ref().take(HEAD_LEN as u64).read_to_end(&mut head)?;
    Ok(head)
}

/// Maximum lines of a multiline record. With a profile that doesn't fit the
/// log no line would start a record and the whole file would end up in a
/// single row: past the limit another one starts.
pub const MAX_RECORD_LINES: usize = 2000;

/// Current limit (Preferences; `MAX_RECORD_LINES` by default).
static RECORD_LIMIT: AtomicUsize = AtomicUsize::new(MAX_RECORD_LINES);

/// Changes the line limit of a multiline record (applies to what is read
/// from now on).
pub fn set_max_record_lines(n: usize) {
    RECORD_LIMIT.store(n.clamp(10, u16::MAX as usize), Ordering::Relaxed);
}

fn max_record_lines() -> usize {
    RECORD_LIMIT.load(Ordering::Relaxed)
}

/// Groups physical lines into records (grid rows). Without multiline each
/// line is a row. With multiline, a line matching the regex starts a record
/// and the ones that don't match are joined to the previous one (e.g. an
/// exception's stack trace).
pub struct Grouper<'a> {
    compiled: &'a CompiledProfile,
    /// Current record: text and starting physical line.
    cur: Option<(String, u64)>,
    /// Lines of the current record.
    cur_lines: usize,
    /// The current record continues the last row already stored.
    cur_cont: bool,
    /// There is a previous row (from another read) to join the first lines
    /// to if they don't start a record.
    continues: bool,
    /// Next physical line.
    pub next_line: u64,
}

impl<'a> Grouper<'a> {
    pub fn new(compiled: &'a CompiledProfile, next_line: u64, continues: bool) -> Self {
        Self {
            compiled,
            cur: None,
            cur_lines: 0,
            cur_cont: false,
            continues,
            next_line,
        }
    }

    /// Adds a line; returns the previous record if this one closes it.
    pub fn push(&mut self, line: String) -> Option<Row> {
        let n = self.next_line;
        self.next_line += 1;
        if !self.compiled.multiline {
            return Some(parse_record(line, self.compiled, n));
        }
        let starts = self.cur_lines >= max_record_lines() || self.compiled.regex.is_match(&line);
        if starts || (self.cur.is_none() && !self.continues) {
            self.continues = false;
            let done = self.finish();
            self.cur = Some((line, n));
            self.cur_lines = 1;
            return done;
        }
        match &mut self.cur {
            Some((text, _)) => {
                text.push('\n');
                text.push_str(&line);
            }
            None => {
                self.cur = Some((line, n));
                self.cur_cont = true;
            }
        }
        self.cur_lines += 1;
        None
    }

    /// Closes the current record.
    pub fn finish(&mut self) -> Option<Row> {
        let (text, line) = self.cur.take()?;
        self.cur_lines = 0;
        if std::mem::take(&mut self.cur_cont) {
            let mut row = Row::new(text, Vec::new(), false).at_line(line);
            row.cont = true;
            Some(row)
        } else {
            Some(parse_record(text, self.compiled, line))
        }
    }
}

/// Reads `reader` to the end in 1 MB blocks and parses each line ended by
/// `\n` (stripping trailing `\r`; empty lines in between count). `carry`
/// comes in with the pending fragment of the previous read and goes out with
/// the new one: a line split between two reads is emitted once and complete,
/// never partially.
/// Rows are handed to `emit` in batches of up to `batch` along with the bytes
/// read so far; if `emit` returns false reading stops (cancelled). Returns
/// the bytes read.
pub fn read_lines(
    reader: &mut impl Read,
    carry: &mut Vec<u8>,
    grouper: &mut Grouper,
    batch: usize,
    mut emit: impl FnMut(Vec<Row>, u64) -> bool,
) -> std::io::Result<u64> {
    let mut block = vec![0u8; 1024 * 1024];
    let mut rows = Vec::new();
    let mut read = 0u64;
    loop {
        let n = match reader.read(&mut block) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        read += n as u64;
        carry.extend_from_slice(&block[..n]);
        if let Some(pos) = carry.iter().rposition(|b| *b == b'\n') {
            let complete: Vec<u8> = carry.drain(..=pos).collect();
            // `complete` ends with \n: everything before it is real lines
            // (including empty ones in between).
            let body = &complete[..complete.len() - 1];
            for raw_line in body.split(|b| *b == b'\n') {
                let mut line = raw_line;
                while line.last().is_some_and(|b| *b == b'\r') {
                    line = &line[..line.len() - 1];
                }
                if let Some(row) = grouper.push(decode_bytes(line)) {
                    rows.push(row);
                    if rows.len() >= batch && !emit(std::mem::take(&mut rows), read) {
                        return Ok(read);
                    }
                }
            }
        }
    }
    // The last record is delivered now: if more of its lines arrive later,
    // they are joined to it in `LogStore::extend`.
    rows.extend(grouper.finish());
    if !rows.is_empty() {
        emit(rows, read);
    }
    Ok(read)
}

/// Reparses rows with another profile, regrouping the lines (the other
/// profile may group them differently). If nobody else shares `base`, the
/// lines are reused without copying them.
pub fn reparse_iter(
    base: Arc<Vec<Row>>,
    overflow: Vec<Row>,
    compiled: &CompiledProfile,
) -> impl Iterator<Item = Row> {
    let records: Box<dyn Iterator<Item = String>> = match Arc::try_unwrap(base) {
        Ok(rows) => Box::new(rows.into_iter().map(Row::into_raw)),
        Err(shared) => Box::new((0..shared.len()).map(move |i| shared[i].raw().to_string())),
    };
    let mut lines = records
        .chain(overflow.into_iter().map(Row::into_raw))
        .flat_map(|rec| {
            if rec.contains('\n') {
                rec.split('\n').map(str::to_string).collect::<Vec<_>>()
            } else {
                vec![rec]
            }
        });
    let mut grouper = Grouper::new(compiled, 0, false);
    let mut done = false;
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        for line in lines.by_ref() {
            if let Some(row) = grouper.push(line) {
                return Some(row);
            }
        }
        done = true;
        grouper.finish()
    })
}

/// Append-only store. The grid and the filters work with row indices.
#[derive(Debug, Default)]
pub struct LogStore {
    /// Rows, shared with the filter worker without copying them.
    base: Arc<Vec<Row>>,
    /// Rows added while the worker had `base` borrowed; they go back to it
    /// as soon as it is released (`compact`).
    overflow: Vec<Row>,
    /// Final fragment without `\n` (half-written line). Kept in memory and
    /// prepended to the new bytes of the next poll, so a partial or
    /// duplicated row is never shown.
    pending: Vec<u8>,
    /// Fingerprint of the loaded file: its first bytes (up to `HEAD_LEN`).
    head: Vec<u8>,
    /// Complete physical lines read (numbering of the next ones).
    lines: u64,
    /// Last row an append joined lines to (see `take_merged`).
    merged: Option<usize>,
    /// Some row spans several lines (the grid then uses variable-height
    /// rows, which are more expensive).
    multi: bool,
    /// Changes only when the rows are replaced (load, reload, reparse). An
    /// append only grows `len()`, so indices already computed (and the
    /// worker's results) stay valid for the rows they cover.
    pub epoch: u64,
}

impl LogStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Empties everything and starts a new epoch.
    pub fn clear(&mut self) {
        // New Vec: the previous one may still be borrowed by the worker.
        self.base = Arc::default();
        self.overflow = Vec::new();
        self.pending.clear();
        self.head.clear();
        self.lines = 0;
        self.merged = None;
        self.multi = false;
        self.epoch += 1;
    }

    /// Does any row span several lines?
    pub fn has_multiline(&self) -> bool {
        self.multi
    }

    /// Complete physical lines read.
    pub fn lines(&self) -> u64 {
        self.lines
    }

    pub fn set_lines(&mut self, lines: u64) {
        self.lines = lines;
    }

    /// Row (index) that changed because an append joined lines to it, if
    /// any, since the last call: its filter result must be recomputed.
    pub fn take_merged(&mut self) -> Option<usize> {
        self.merged.take()
    }

    pub fn len(&self) -> usize {
        self.base.len() + self.overflow.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn row(&self, i: usize) -> Option<&Row> {
        self.base
            .get(i)
            .or_else(|| self.overflow.get(i.checked_sub(self.base.len())?))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Row> {
        self.base.iter().chain(self.overflow.iter())
    }

    /// Appends rows at the end (same epoch). If the first one holds
    /// continuation lines, they are joined to the last row, which is parsed
    /// again.
    pub fn extend(&mut self, mut rows: Vec<Row>, compiled: &CompiledProfile) {
        if rows.first().is_some_and(|r| r.cont) {
            let cont = rows.remove(0);
            // No previous row, or already too long: the continuation goes on
            // its own.
            let target = self.len().checked_sub(1).filter(|&last| {
                self.row(last)
                    .is_some_and(|r| r.line_count() + cont.line_count() <= max_record_lines())
            });
            match target {
                Some(last) => {
                    let slot = if last < self.base.len() {
                        // If the worker shares `base`, it is copied (rare:
                        // only if it arrives right while filtering).
                        &mut Arc::make_mut(&mut self.base)[last]
                    } else {
                        &mut self.overflow[last - self.base.len()]
                    };
                    let prev = std::mem::replace(slot, Row::new(String::new(), Vec::new(), false));
                    let line = prev.line();
                    let mut text = prev.into_raw();
                    text.push('\n');
                    text.push_str(cont.raw());
                    *slot = parse_record(text, compiled, line);
                    self.multi = true;
                    self.merged = Some(self.merged.map_or(last, |m| m.min(last)));
                }
                None => {
                    let line = cont.line();
                    rows.insert(0, parse_record(cont.into_raw(), compiled, line));
                }
            }
        }
        self.multi |= rows.iter().any(|r| r.lines > 1);
        match Arc::get_mut(&mut self.base) {
            Some(base) => {
                base.append(&mut self.overflow);
                base.extend(rows);
            }
            None => self.overflow.extend(rows),
        }
    }

    /// Moves the `overflow` rows back to `base` if the worker released it.
    pub fn compact(&mut self) {
        if !self.overflow.is_empty()
            && let Some(base) = Arc::get_mut(&mut self.base)
        {
            base.append(&mut self.overflow);
        }
    }

    /// The rows for the worker, without copying them. It may cover less than
    /// `len()` if the worker still holds the previous Vec: the UI filters the
    /// rest.
    pub fn snapshot(&mut self) -> Arc<Vec<Row>> {
        self.compact();
        Arc::clone(&self.base)
    }

    pub fn head(&self) -> &[u8] {
        &self.head
    }

    /// Extends the fingerprint with the current beginning of the file while
    /// it is shorter than `HEAD_LEN` (and the beginning hasn't changed).
    pub fn refresh_head(&mut self, head: Vec<u8>) {
        if self.head.len() < HEAD_LEN && head.starts_with(&self.head) {
            self.head = head;
        }
    }

    /// Hands the pending fragment to the loader thread (`set_pending` puts
    /// it back).
    pub fn take_pending(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.pending)
    }

    pub fn set_pending(&mut self, pending: Vec<u8>) {
        self.pending = pending;
    }

    /// Background load: the file is already open, so the rows are emptied
    /// and its fingerprint is stored; the rows will arrive in batches.
    pub fn reset_for_load(&mut self, head: Vec<u8>) {
        self.clear();
        self.head = head;
    }

    /// Takes all rows out to reparse them on another thread and starts a new
    /// epoch. `pending` and `head` are kept: the file is the same.
    pub fn take_rows(&mut self) -> (Arc<Vec<Row>>, Vec<Row>) {
        self.epoch += 1;
        self.multi = false;
        (
            std::mem::take(&mut self.base),
            std::mem::take(&mut self.overflow),
        )
    }

    /// Full streaming load (the whole file is not loaded into memory). Fast
    /// for hundreds of MB: reads in blocks and parses on the fly.
    /// If the file doesn't end with `\n`, the final fragment stays in
    /// `pending` waiting for the next append (it is not shown partially).
    /// All or nothing: if it fails (opening or reading) the rows don't change.
    /// Returns the bytes read: the offset of the next append (it may exceed
    /// the size it had when opened if the file grows meanwhile).
    pub fn load_file(&mut self, path: &Path, compiled: &CompiledProfile) -> std::io::Result<u64> {
        self.load_files(&[], path, compiled).map(|(read, _)| read)
    }

    /// Like `load_file`, but first reads the files of `prefix` entirely (the
    /// rotated files of a series, from oldest to newest) as if they were the
    /// beginning of the log. Tailing and the fingerprint are only for `path`.
    /// Returns (bytes read from `path`, physical lines of the `prefix` files).
    pub fn load_files(
        &mut self,
        prefix: &[PathBuf],
        path: &Path,
        compiled: &CompiledProfile,
    ) -> std::io::Result<(u64, u64)> {
        let mut rows = Vec::new();
        let mut grouper = Grouper::new(compiled, 0, false);
        for p in prefix {
            let mut reader = BufReader::with_capacity(256 * 1024, File::open(p)?);
            let mut carry = Vec::new();
            read_lines(
                &mut reader,
                &mut carry,
                &mut grouper,
                usize::MAX,
                |batch, _| {
                    rows.extend(batch);
                    true
                },
            )?;
            // A rotated file is closed: its last line without `\n` is a
            // complete line.
            while carry.last().is_some_and(|b| *b == b'\r') {
                carry.pop();
            }
            if !carry.is_empty() {
                rows.extend(grouper.push(decode_bytes(&carry)));
                rows.extend(grouper.finish());
            }
        }
        let prefix_lines = grouper.next_line;
        let mut file = File::open(path)?;
        let head = read_head(&mut file)?;
        file.seek(SeekFrom::Start(0))?;
        let mut reader = BufReader::with_capacity(256 * 1024, file);
        let mut carry = Vec::new();
        let read = read_lines(
            &mut reader,
            &mut carry,
            &mut grouper,
            usize::MAX,
            |batch, _| {
                rows.extend(batch);
                true
            },
        )?;
        self.reset_for_load(head);
        self.lines = grouper.next_line;
        // No spare capacity: the tail will grow from here.
        rows.shrink_to_fit();
        self.multi = rows.iter().any(|r| r.lines > 1);
        self.base = Arc::new(rows);
        self.pending = carry;
        Ok((read, prefix_lines))
    }

    /// Compares the file on disk with what was already read (`offset` bytes)
    /// without reading the delta. Besides truncation it detects rotations in
    /// which the new file is already bigger than the old one: its beginning
    /// (`head`) changes.
    pub fn probe(&self, path: &Path, offset: u64) -> std::io::Result<Probe> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        if len < offset || !read_head(&mut file)?.starts_with(&self.head) {
            return Ok(Probe::Replaced);
        }
        Ok(if len == offset {
            Probe::Unchanged
        } else {
            Probe::Grew(len - offset)
        })
    }

    /// Reads only the new bytes from `offset` (for tailing, after `probe` →
    /// `Grew`). Returns the new offset: `offset` + bytes read.
    /// Invariant: `offset` is disk bytes consumed; the fragment without a
    /// final `\n` lives in `pending` (memory) and is never emitted partially.
    /// All or nothing: if reading fails, rows and `pending` don't change.
    pub fn append_from_offset(
        &mut self,
        path: &Path,
        offset: u64,
        compiled: &CompiledProfile,
    ) -> std::io::Result<u64> {
        let mut file = File::open(path)?;
        let cur = read_head(&mut file)?;
        if !cur.starts_with(&self.head) {
            // Replaced between `probe` and this read: nothing is read and the
            // next `probe` will detect it.
            return Ok(offset);
        }
        self.refresh_head(cur);
        file.seek(SeekFrom::Start(offset))?;
        let mut reader = BufReader::with_capacity(256 * 1024, file);
        let mut carry = self.pending.clone();
        let mut rows = Vec::new();
        let mut grouper = Grouper::new(compiled, self.lines, !self.is_empty());
        let read = read_lines(
            &mut reader,
            &mut carry,
            &mut grouper,
            usize::MAX,
            |batch, _| {
                rows.extend(batch);
                true
            },
        )?;
        self.pending = carry;
        self.lines = grouper.next_line;
        self.extend(rows, compiled);
        Ok(offset + read)
    }

    /// Reparses everything with another profile without rereading the disk.
    /// `pending` is kept: the half line is still waiting for its end.
    pub fn reparse_with(&mut self, compiled: &CompiledProfile) {
        let (base, overflow) = self.take_rows();
        let rows: Vec<Row> = reparse_iter(base, overflow, compiled).collect();
        self.multi = rows.iter().any(|r| r.lines > 1);
        self.base = Arc::new(rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::profile::{LogProfile, compile_profile};
    use crate::test_util::{append, compiled, tmp};

    fn test_profile() -> CompiledProfile {
        compiled(r"^(?P<level>DEBUG|INFO)?\s*(?P<msg>.*)$")
    }

    fn raw(s: &LogStore, i: usize) -> &str {
        s.row(i).unwrap().raw()
    }

    #[test]
    fn partial_tail_is_not_shown_until_newline() {
        let p = tmp("partial.log");
        std::fs::write(&p, b"line1\npart").unwrap();
        let c = test_profile();
        let mut s = LogStore::new();
        let len = s.load_file(&p, &c).unwrap();
        assert_eq!(s.len(), 1, "the fragment without \\n must not be emitted");
        assert_eq!(raw(&s, 0), "line1");
        // The rest of the line arrives, plus another complete one.
        append(&p, b"ial\nline2\n");
        let len2 = s.append_from_offset(&p, len, &c).unwrap();
        assert!(len2 > len);
        assert_eq!(s.len(), 3);
        assert_eq!(raw(&s, 1), "partial");
        assert_eq!(raw(&s, 2), "line2");
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn empty_lines_are_kept_and_crlf_stripped() {
        let p = tmp("empty.log");
        std::fs::write(&p, b"a\r\n\r\nb\n").unwrap();
        let c = test_profile();
        let mut s = LogStore::new();
        s.load_file(&p, &c).unwrap();
        assert_eq!(s.len(), 3);
        assert_eq!(raw(&s, 0), "a");
        assert_eq!(raw(&s, 1), "");
        assert_eq!(raw(&s, 2), "b");
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn reparse_keeps_partial_line() {
        let p = tmp("reparse.log");
        std::fs::write(&p, b"INFO line1\npart").unwrap();
        let c = test_profile();
        let mut s = LogStore::new();
        let off = s.load_file(&p, &c).unwrap();
        let epoch = s.epoch;
        let other = compiled(r"^(?P<msg>.*)$");
        s.reparse_with(&other);
        assert!(s.epoch > epoch, "reparsing replaces the rows");
        assert_eq!(s.row(0).unwrap().cell(0), "INFO line1");
        // The rest of the half line arrives.
        append(&p, b"ial\n");
        s.append_from_offset(&p, off, &other).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(raw(&s, 1), "partial");
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn probe_detects_rotation_even_if_new_file_is_bigger() {
        let p = tmp("rotate.log");
        std::fs::write(&p, b"2026-01-01 old 1\n2026-01-01 old 2\n").unwrap();
        let c = test_profile();
        let mut s = LogStore::new();
        let off = s.load_file(&p, &c).unwrap();
        assert_eq!(off, std::fs::metadata(&p).unwrap().len());
        assert_eq!(s.probe(&p, off).unwrap(), Probe::Unchanged);
        append(&p, b"2026-01-01 old 3\n");
        assert_eq!(s.probe(&p, off).unwrap(), Probe::Grew(17));
        // Rotated: other content, already bigger than the offset read.
        std::fs::write(
            &p,
            b"2026-01-02 new 1\n2026-01-02 new 2\n2026-01-02 new 3\n2026-01-02 new 4\n",
        )
        .unwrap();
        assert_eq!(s.probe(&p, off).unwrap(), Probe::Replaced);
        // Truncated.
        std::fs::write(&p, b"x\n").unwrap();
        assert_eq!(s.probe(&p, off).unwrap(), Probe::Replaced);
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn append_after_replacement_reads_nothing() {
        // Replaced between `probe` and the read: files are not mixed.
        let p = tmp("race.log");
        std::fs::write(&p, b"a1\na2\n").unwrap();
        let c = test_profile();
        let mut s = LogStore::new();
        let off = s.load_file(&p, &c).unwrap();
        std::fs::write(&p, b"b1\nb2\nb3\nb4\n").unwrap();
        assert_eq!(s.append_from_offset(&p, off, &c).unwrap(), off);
        assert_eq!(s.len(), 2);
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn failed_load_keeps_previous_rows() {
        let p = tmp("keep.log");
        std::fs::write(&p, b"a\nb\n").unwrap();
        let c = test_profile();
        let mut s = LogStore::new();
        s.load_file(&p, &c).unwrap();
        let epoch = s.epoch;
        assert!(s.load_file(&tmp("missing.log"), &c).is_err());
        assert_eq!(s.len(), 2);
        assert_eq!(s.epoch, epoch);
        std::fs::remove_file(&p).ok();
    }

    fn rows_of(lines: &[&str]) -> Vec<Row> {
        let c = test_profile();
        lines
            .iter()
            .map(|l| parse_record(l.to_string(), &c, 0))
            .collect()
    }

    #[test]
    fn rows_added_while_shared_go_to_overflow_and_come_back() {
        let mut s = LogStore::new();
        s.extend(rows_of(&["a", "b"]), &test_profile());
        let snap = s.snapshot(); // "the worker" holds the rows
        s.extend(rows_of(&["c"]), &test_profile());
        assert_eq!(s.len(), 3);
        assert_eq!(raw(&s, 2), "c");
        assert_eq!(s.iter().map(Row::raw).collect::<Vec<_>>(), ["a", "b", "c"]);
        s.compact();
        assert_eq!(s.overflow.len(), 1, "still borrowed: cannot be merged");
        drop(snap);
        s.compact();
        assert!(s.overflow.is_empty());
        assert_eq!(s.base.len(), 3);
        assert!(s.row(3).is_none());
    }

    #[test]
    fn reparse_gives_same_rows_whether_shared_or_not() {
        let other = compiled(r"^(?P<msg>.*)$");
        let base = Arc::new(rows_of(&["INFO a", "b"]));
        let overflow = rows_of(&["DEBUG c"]);
        let shared = Arc::clone(&base);
        let from_shared: Vec<String> = reparse_iter(Arc::clone(&base), overflow.clone(), &other)
            .map(|r| r.cell(0).to_string())
            .collect();
        drop(shared);
        let from_unique: Vec<String> = reparse_iter(base, overflow, &other)
            .map(|r| r.cell(0).to_string())
            .collect();
        assert_eq!(from_shared, ["INFO a", "b", "DEBUG c"]);
        assert_eq!(from_shared, from_unique);
    }

    #[test]
    fn read_lines_emits_batches_and_keeps_carry() {
        let c = test_profile();
        let mut reader: &[u8] = b"1\n2\n3\n4\n5\nhalf";
        let mut carry = Vec::new();
        let mut batches = Vec::new();
        let read = read_lines(
            &mut reader,
            &mut carry,
            &mut Grouper::new(&c, 0, false),
            2,
            |rows, _| {
                batches.push(rows.len());
                true
            },
        )
        .unwrap();
        assert_eq!(read, 14);
        assert_eq!(batches, [2, 2, 1]);
        assert_eq!(carry, b"half");
        // Cancelled from `emit`: reading stops.
        let mut reader: &[u8] = b"1\n2\n3\n4\n";
        let mut calls = 0;
        read_lines(
            &mut reader,
            &mut Vec::new(),
            &mut Grouper::new(&c, 0, false),
            1,
            |_, _| {
                calls += 1;
                false
            },
        )
        .unwrap();
        assert_eq!(calls, 1);
    }

    /// Profile that matches nothing: without a limit the whole file would be
    /// a single row.
    #[test]
    fn records_are_capped_when_nothing_matches() {
        let c = compiled(r"^NEVER (?P<msg>.*)$");
        let p = tmp("cap.log");
        std::fs::write(&p, "x\n".repeat(MAX_RECORD_LINES * 2 + 5)).unwrap();
        let mut s = LogStore::new();
        s.load_file(&p, &c).unwrap();
        assert_eq!(s.len(), 3);
        assert_eq!(s.row(1).unwrap().line(), MAX_RECORD_LINES as u64);
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn profile_without_multiline_keeps_one_row_per_line() {
        let c = compile_profile(&LogProfile {
            multiline: false,
            ..LogProfile::new("single", r"^(?P<level>INFO) (?P<msg>.*)$")
        })
        .unwrap();
        let p = tmp("single.log");
        std::fs::write(&p, "INFO a\n  continued\nINFO b\n").unwrap();
        let mut s = LogStore::new();
        s.load_file(&p, &c).unwrap();
        assert_eq!(s.len(), 3);
        assert!(!s.row(1).unwrap().matched);
        std::fs::remove_file(&p).ok();
    }
}
