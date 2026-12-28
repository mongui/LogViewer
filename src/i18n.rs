//! UI texts. Each language is a `lang/<code>.ini` file with `key = text`
//! lines (`#` comments and `\n` in the text are allowed). The files are
//! embedded in the binary. English is the source language: it is the default
//! and the fallback for keys missing in another language.

use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

/// Available languages: (code, name in its own language, content).
pub const LANGUAGES: &[(&str, &str, &str)] = &[
    ("en", "English", include_str!("../lang/en.ini")),
    ("es", "Español", include_str!("../lang/es.ini")),
    ("pt", "Português", include_str!("../lang/pt.ini")),
    ("fr", "Français", include_str!("../lang/fr.ini")),
    ("eu", "Euskara", include_str!("../lang/eu.ini")),
];

pub const DEFAULT_LANGUAGE: &str = "en";

struct Current {
    code: &'static str,
    texts: HashMap<String, String>,
    /// English as a fallback when a key is missing in the chosen language.
    fallback: HashMap<String, String>,
}

static CURRENT: LazyLock<RwLock<Current>> = LazyLock::new(|| {
    let en = parse(LANGUAGES[0].2);
    RwLock::new(Current {
        code: DEFAULT_LANGUAGE,
        texts: en.clone(),
        fallback: en,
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

/// Changes the UI language. Unknown codes are ignored.
pub fn set_language(code: &str) {
    if let Some((c, _, content)) = LANGUAGES.iter().find(|(c, _, _)| *c == code) {
        let mut cur = CURRENT.write().unwrap_or_else(|e| e.into_inner());
        cur.code = c;
        cur.texts = parse(content);
    }
}

/// Texts of the rust-ui widgets (context menu of the text fields, ✕ of the
/// dialogs) in a language. They must be `'static`: that's why they aren't in
/// the .ini files.
pub fn widget_strings(code: &str) -> rust_ui::Strings {
    use rust_ui::Strings;
    match code {
        "es" => Strings::SPANISH,
        "pt" => Strings {
            undo: "Anular",
            cut: "Cortar",
            copy: "Copiar",
            paste: "Colar",
            delete: "Eliminar",
            select_all: "Selecionar tudo",
            delete_key: "Del",
            close: "Fechar",
        },
        "fr" => Strings {
            undo: "Annuler",
            cut: "Couper",
            copy: "Copier",
            paste: "Coller",
            delete: "Supprimer",
            select_all: "Tout sélectionner",
            delete_key: "Suppr",
            close: "Fermer",
        },
        "eu" => Strings {
            undo: "Desegin",
            cut: "Ebaki",
            copy: "Kopiatu",
            paste: "Itsatsi",
            delete: "Ezabatu",
            select_all: "Hautatu dena",
            delete_key: "Ezab",
            close: "Itxi",
        },
        _ => Strings::ENGLISH,
    }
}

/// Text of `key` in the current language (the key itself if missing).
pub fn t(key: &str) -> String {
    let cur = CURRENT.read().unwrap_or_else(|e| e.into_inner());
    cur.texts
        .get(key)
        .or_else(|| cur.fallback.get(key))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

/// Like `t`, replacing `{0}`, `{1}`… with `args`.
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
    fn all_languages_have_every_english_key() {
        let en = parse(LANGUAGES[0].2);
        for (code, _, content) in LANGUAGES {
            let m = parse(content);
            let missing: Vec<_> = en.keys().filter(|k| !m.contains_key(*k)).collect();
            assert!(missing.is_empty(), "{code}.ini: missing {missing:?}");
        }
    }

    #[test]
    fn placeholders_are_substituted() {
        assert_eq!(tf("status.lines_bytes", &[&3, &10]), "3 lines (10 bytes).");
    }
}
