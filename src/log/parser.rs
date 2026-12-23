//! Decoding of raw bytes and splitting of each record into cells.

use super::profile::CompiledProfile;
use super::store::Row;

/// Decodes bytes into a String: tries UTF-8 and falls back to Windows-1252
/// (common in Windows logs with accented characters).
pub fn decode_bytes(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let (cow, _, _) = encoding_rs::WINDOWS_1252.decode(bytes);
            cow.into_owned()
        }
    }
}

/// Parses a record (one line, or several joined with `\n` when the profile
/// is multiline) starting at physical line `line_no` (0 = first) of the file.
/// Takes ownership of the text: the Row stores it as is and the cells are
/// ranges within it. Without a match, matched=false and the text goes to the
/// last column / raw.
pub fn parse_record(line: String, compiled: &CompiledProfile, line_no: u64) -> Row {
    let span = |m: regex::Match| (m.start() as u32, m.end() as u32);
    let whole = (0, line.len() as u32);
    // No real named groups (synthetic "value" column).
    if compiled.columns == ["value"] {
        let (spans, matched) = match compiled.regex.captures(&line) {
            Some(caps) => (vec![caps.get(1).map(span).unwrap_or(whole)], true),
            None => (vec![whole], false),
        };
        return Row::new(line, spans, matched).at_line(line_no);
    }

    let (spans, matched) = match compiled.regex.captures(&line) {
        Some(caps) => (
            compiled
                .columns
                .iter()
                .map(|col| caps.name(col).map(span).unwrap_or((0, 0)))
                .collect(),
            true,
        ),
        None => {
            // Fill with empty cells and leave the raw text in the last column
            // so the grid keeps its alignment.
            let mut spans = vec![(0, 0); compiled.columns.len()];
            if let Some(last) = spans.last_mut() {
                *last = whole;
            }
            (spans, false)
        }
    };
    Row::new(line, spans, matched).at_line(line_no)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::compiled;

    #[test]
    fn cells_are_slices_of_the_raw_line() {
        let c = compiled(r"^(?P<level>[A-Z]+)?\s*(?P<msg>.*)$");
        let r = parse_record("ERROR disk full".to_string(), &c, 0);
        assert!(r.matched);
        assert_eq!(r.raw(), "ERROR disk full");
        assert_eq!((r.cell(0), r.cell(1)), ("ERROR", "disk full"));
        // Group that doesn't take part: empty cell.
        let r = parse_record("lowercase with àccents".to_string(), &c, 0);
        assert_eq!(r.cell(0), "");
        assert_eq!(r.cell(1), "lowercase with àccents");
        // Missing column: empty, no panic.
        assert_eq!(r.cell(9), "");
    }

    #[test]
    fn unmatched_line_goes_to_last_column() {
        let c = compiled(r"^(?P<a>\d+) (?P<b>\w+)$");
        let r = parse_record("no match".to_string(), &c, 0);
        assert!(!r.matched);
        assert_eq!((r.cell(0), r.cell(1)), ("", "no match"));
    }

    #[test]
    fn value_column_uses_group_one_or_whole_line() {
        let c = compiled(r"^\[(\w+)\]");
        assert_eq!(c.columns, ["value"]);
        let r = parse_record("[abc] rest".to_string(), &c, 0);
        assert_eq!(r.cell(0), "abc");
        let r = parse_record("no brackets".to_string(), &c, 0);
        assert!(!r.matched);
        assert_eq!(r.cell(0), "no brackets");
    }
}
