use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Una pestaña abierta al cerrar la app: se vuelve a abrir al arrancar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedTab {
    pub path: String,
    /// Regex en uso en la pestaña (literal, como en los favoritos).
    pub pattern: String,
    #[serde(default)]
    pub fav_id: Option<u64>,
}

/// Preferencias y sesión (`settings.json`, junto al resto de la configuración).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub tabs: Vec<SavedTab>,
    #[serde(default)]
    pub active_tab: usize,
    /// Bloque de perfil/regex/filtros visible.
    #[serde(default = "default_true")]
    pub show_controls: bool,
    /// Panel de logs habituales visible.
    #[serde(default = "default_true")]
    pub show_favorites: bool,
    /// Ancho del panel de logs habituales (px).
    #[serde(default = "default_favorites_width")]
    pub favorites_width: f32,
    /// Perfiles predefinidos que el usuario eliminó: no se vuelven a añadir.
    #[serde(default)]
    pub deleted_builtins: Vec<String>,
    /// Perfil (por nombre) que se aplica a los logs que se abren sin un
    /// regex propio (los favoritos y la sesión guardada traen el suyo).
    #[serde(default)]
    pub default_profile: Option<String>,
    /// Columnas ocultas del grid por archivo: ruta → nombres de columna.
    #[serde(default)]
    pub hidden_columns: BTreeMap<String, BTreeSet<String>>,
}

fn default_language() -> String {
    crate::i18n::DEFAULT_LANGUAGE.to_string()
}

fn default_favorites_width() -> f32 {
    230.0
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: default_language(),
            tabs: Vec::new(),
            active_tab: 0,
            show_controls: true,
            show_favorites: true,
            favorites_width: default_favorites_width(),
            deleted_builtins: Vec::new(),
            default_profile: None,
            hidden_columns: BTreeMap::new(),
        }
    }
}

fn config_path() -> Option<std::path::PathBuf> {
    crate::paths::config_file("settings.json")
}

pub fn load_settings() -> Settings {
    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|data| serde_json::from_str(&data).ok())
        .unwrap_or_default()
}

pub fn save_settings(settings: &Settings) {
    // Los tests no escriben la configuración real del usuario.
    if cfg!(test) {
        return;
    }
    let Some(path) = config_path() else {
        return;
    };
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = std::fs::write(path, json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_or_partial_file_gets_defaults() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, Settings::default());
        let s: Settings =
            serde_json::from_str(r#"{"language":"fr","tabs":[{"path":"a.log","pattern":".*"}]}"#)
                .unwrap();
        assert_eq!(s.language, "fr");
        assert_eq!(s.tabs[0].fav_id, None);
        assert!(s.show_controls && s.show_favorites);
    }
}
