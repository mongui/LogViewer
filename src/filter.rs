use regex::Regex;
use std::collections::HashMap;

use crate::store::Row;

/// Estado de filtros avanzados v1.
#[derive(Debug, Clone)]
pub struct FilterState {
    /// None o "TODOS" = sin filtro de nivel.
    pub level: Option<String>,
    pub query: String,
    pub use_regex: bool,
    pub case_sensitive: bool,
    /// Un texto por columna (mismo orden que CompiledProfile.columns).
    /// Vacío = sin filtro para esa columna.
    pub column_filters: Vec<String>,
}

impl Default for FilterState {
    fn default() -> Self {
        Self {
            level: None,
            query: String::new(),
            use_regex: false,
            case_sensitive: false,
            column_filters: Vec::new(),
        }
    }
}

impl FilterState {
    pub fn ensure_columns(&mut self, n: usize) {
        if self.column_filters.len() != n {
            self.column_filters.resize(n, String::new());
        }
    }
}

/// Etiqueta del combo de nivel para las filas sin nivel. Elegirla filtra las
/// filas cuya celda de nivel está vacía.
pub const EMPTY_LEVEL: &str = "(vacío)";

/// ¿Casa la celda de nivel `got` con el nivel elegido en el combo?
fn level_matches(want: &str, got: &str) -> bool {
    if want == EMPTY_LEVEL {
        got.trim().is_empty()
    } else {
        got == want
    }
}

/// Regex que busca `text` literalmente, sin distinguir mayúsculas salvo
/// `case_sensitive`. `None` solo si el texto es absurdamente largo.
fn literal_regex(text: &str, case_sensitive: bool) -> Option<Regex> {
    let escaped = regex::escape(text);
    let pattern = if case_sensitive {
        escaped
    } else {
        format!("(?i){escaped}")
    };
    Regex::new(&pattern).ok()
}

/// Filtro compilado una vez por cambio y evaluado fila a fila sin reservar
/// memoria: los textos sin regex se buscan con regex literales (`(?i)` si no
/// se distingue mayúsculas) en vez de hacer `to_lowercase()` de cada fila.
/// Orden: nivel exacto → filtros por columna → búsqueda global sobre `raw`.
#[derive(Debug, Clone, Default)]
pub struct CompiledFilter {
    /// (columna de nivel, nivel elegido).
    level: Option<(usize, String)>,
    /// Un regex por cada filtro de columna no vacío.
    columns: Vec<(usize, Regex)>,
    query: Option<Regex>,
}

impl CompiledFilter {
    /// Compila `filter`. Si el regex de búsqueda no es válido se ignora solo
    /// la búsqueda (nivel y columnas siguen aplicándose) y se devuelve el
    /// error legible.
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
        (
            Self {
                level,
                columns,
                query,
            },
            error,
        )
    }

    /// Sin nada que filtrar: todas las filas son visibles.
    pub fn is_empty(&self) -> bool {
        self.level.is_none() && self.columns.is_empty() && self.query.is_none()
    }

    pub fn matches(&self, row: &Row) -> bool {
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

/// Conteo de los valores de la columna de nivel para el combo. Se actualiza
/// fila a fila a medida que llegan datos (sin recorrer todo en cada append).
#[derive(Debug, Default)]
pub struct LevelCounts {
    counts: HashMap<Box<str>, usize>,
    /// Vista ordenada por nombre; se rehace solo si hubo cambios.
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

    /// Niveles con su conteo, ordenados por nombre.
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
    use crate::parser::parse_line;
    use crate::profile::{LogProfile, compile_profile};

    /// Filas parseadas con un perfil `level msg` sencillo (nivel en la col. 0).
    fn rows(lines: &[&str]) -> Vec<Row> {
        let c = compile_profile(&LogProfile {
            name: "t".to_string(),
            pattern: r"^(?P<level>[A-Z]*)\s*(?P<msg>.*)$".to_string(),
        })
        .unwrap();
        lines
            .iter()
            .map(|l| parse_line(l.to_string(), &c))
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
            "INFO arranque",
            "sin nivel",
            "ERROR fallo",
            "otra sin nivel",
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
        let r = rows(&["INFO Disco lleno", "ERROR disco roto", "INFO red caída"]);
        // Filtro por columna: substring sin distinguir mayúsculas.
        let f = FilterState {
            column_filters: vec![String::new(), " DISCO ".to_string()],
            ..Default::default()
        };
        assert_eq!(run(&r, &f), vec![0, 1]);
        // Búsqueda de texto sin Aa (también con tildes y caracteres de regex).
        let f = FilterState {
            query: "disco".to_string(),
            ..Default::default()
        };
        assert_eq!(run(&r, &f), vec![0, 1]);
        let f = FilterState {
            query: "CAÍDA".to_string(),
            ..Default::default()
        };
        assert_eq!(run(&r, &f), vec![2]);
        let r2 = rows(&["INFO coste (x+1)", "INFO coste x1"]);
        let f = FilterState {
            query: "(x+1)".to_string(),
            ..Default::default()
        };
        assert_eq!(run(&r2, &f), vec![0], "texto literal, no regex");
        // Con Aa.
        let f = FilterState {
            query: "disco".to_string(),
            case_sensitive: true,
            ..Default::default()
        };
        assert_eq!(run(&r, &f), vec![1]);
        // Regex (sin Aa añade (?i)).
        let f = FilterState {
            query: r"^info .*(lleno|caída)$".to_string(),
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
        // Nivel elegido pero el perfil no tiene columna de nivel: no filtra.
        let st = FilterState {
            level: Some("ERROR".to_string()),
            ..Default::default()
        };
        let (f, _) = CompiledFilter::new(&st, None);
        assert!(f.is_empty());
    }
}
