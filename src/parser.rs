use crate::profile::CompiledProfile;
use crate::store::Row;

/// Decodifica bytes a String: intenta UTF-8 y si falla usa Windows-1252
/// (habitual en logs de Windows con tildes).
pub fn decode_bytes(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let (cow, _, _) = encoding_rs::WINDOWS_1252.decode(bytes);
            cow.into_owned()
        }
    }
}

/// Parsea una línea en un Row según el perfil compilado. Toma la línea en
/// propiedad: el Row la guarda tal cual y las celdas son rangos dentro de ella.
/// Si no hay match, matched=false y la línea va a la última columna / raw.
pub fn parse_line(line: String, compiled: &CompiledProfile) -> Row {
    let span = |m: regex::Match| (m.start() as u32, m.end() as u32);
    let whole = (0, line.len() as u32);
    // Caso sin grupos nombrados reales (columna "value" sintética).
    if compiled.columns == ["value"] {
        let (spans, matched) = match compiled.regex.captures(&line) {
            Some(caps) => (vec![caps.get(1).map(span).unwrap_or(whole)], true),
            None => (vec![whole], false),
        };
        return Row::new(line, spans, matched);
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
            // Rellena con vacíos y deja el raw en la última columna para que
            // el grid mantenga alineación.
            let mut spans = vec![(0, 0); compiled.columns.len()];
            if let Some(last) = spans.last_mut() {
                *last = whole;
            }
            (spans, false)
        }
    };
    Row::new(line, spans, matched)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{LogProfile, compile_profile};

    fn profile(pattern: &str) -> CompiledProfile {
        compile_profile(&LogProfile {
            name: "t".to_string(),
            pattern: pattern.to_string(),
        })
        .unwrap()
    }

    #[test]
    fn cells_are_slices_of_the_raw_line() {
        let c = profile(r"^(?P<level>[A-Z]+)?\s*(?P<msg>.*)$");
        let r = parse_line("ERROR disco lleno".to_string(), &c);
        assert!(r.matched);
        assert_eq!(r.raw(), "ERROR disco lleno");
        assert_eq!(r.cells().collect::<Vec<_>>(), ["ERROR", "disco lleno"]);
        // Grupo que no participa: celda vacía.
        let r = parse_line("minúsculas con tildes".to_string(), &c);
        assert_eq!(r.cell(0), "");
        assert_eq!(r.cell(1), "minúsculas con tildes");
        // Columna inexistente: vacía, sin pánico.
        assert_eq!(r.cell(9), "");
    }

    #[test]
    fn unmatched_line_goes_to_last_column() {
        let c = profile(r"^(?P<a>\d+) (?P<b>\w+)$");
        let r = parse_line("no casa".to_string(), &c);
        assert!(!r.matched);
        assert_eq!(r.cells().collect::<Vec<_>>(), ["", "no casa"]);
    }

    #[test]
    fn value_column_uses_group_one_or_whole_line() {
        let c = profile(r"^\[(\w+)\]");
        assert_eq!(c.columns, ["value"]);
        let r = parse_line("[abc] resto".to_string(), &c);
        assert_eq!(r.cells().collect::<Vec<_>>(), ["abc"]);
        let r = parse_line("sin corchetes".to_string(), &c);
        assert!(!r.matched);
        assert_eq!(r.cell(0), "sin corchetes");
    }
}
