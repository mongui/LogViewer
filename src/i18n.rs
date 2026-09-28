//! Literales de la interfaz. Cada idioma es un fichero `lang/<código>.ini`
//! con líneas `clave = texto` (se admiten `#` comentarios y `\n` en el
//! texto). Los ficheros van incrustados en el binario.

use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

/// Idiomas disponibles: (código, nombre en su propio idioma, contenido).
pub const LANGUAGES: &[(&str, &str, &str)] = &[
    ("es", "Español", include_str!("../lang/es.ini")),
    ("en", "English", include_str!("../lang/en.ini")),
    ("pt", "Português", include_str!("../lang/pt.ini")),
    ("fr", "Français", include_str!("../lang/fr.ini")),
];

pub const DEFAULT_LANGUAGE: &str = "es";

struct Current {
    code: &'static str,
    texts: HashMap<String, String>,
    /// Español como respaldo si falta una clave en el idioma elegido.
    fallback: HashMap<String, String>,
}

static CURRENT: LazyLock<RwLock<Current>> = LazyLock::new(|| {
    let es = parse(LANGUAGES[0].2);
    RwLock::new(Current {
        code: DEFAULT_LANGUAGE,
        texts: es.clone(),
        fallback: es,
    })
});

fn parse(content: &str) -> HashMap<String, String> {
    content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with(';'))
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            Some((k.trim().to_string(), v.trim().replace("\\n", "\n")))
        })
        .collect()
}

/// Cambia el idioma de la interfaz. Códigos desconocidos se ignoran.
pub fn set_language(code: &str) {
    if let Some((c, _, content)) = LANGUAGES.iter().find(|(c, _, _)| *c == code) {
        let mut cur = CURRENT.write().unwrap_or_else(|e| e.into_inner());
        cur.code = c;
        cur.texts = parse(content);
    }
}

pub fn language() -> &'static str {
    CURRENT.read().unwrap_or_else(|e| e.into_inner()).code
}

/// Texto de `key` en el idioma actual (la propia clave si no existe).
pub fn t(key: &str) -> String {
    let cur = CURRENT.read().unwrap_or_else(|e| e.into_inner());
    cur.texts
        .get(key)
        .or_else(|| cur.fallback.get(key))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

/// Como `t`, sustituyendo `{0}`, `{1}`… por `args`.
pub fn tf(key: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut s = t(key);
    for (i, a) in args.iter().enumerate() {
        s = s.replace(&format!("{{{i}}}"), &a.to_string());
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_languages_have_every_spanish_key() {
        let es = parse(LANGUAGES[0].2);
        for (code, _, content) in LANGUAGES {
            let m = parse(content);
            let missing: Vec<_> = es.keys().filter(|k| !m.contains_key(*k)).collect();
            assert!(missing.is_empty(), "{code}.ini: faltan {missing:?}");
        }
    }

    #[test]
    fn placeholders_are_substituted() {
        assert_eq!(tf("status.lines_bytes", &[&3, &10]), "3 líneas (10 bytes).");
    }
}
