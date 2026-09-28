//! Dónde vive la configuración (profiles.json, favorites.json, settings.json,
//! window.json): en la carpeta `config` junto al ejecutable, así la app es
//! portable. Si esa carpeta no se puede escribir (p. ej. instalada con el MSI
//! en Program Files, o en /usr/bin), se usa la carpeta de configuración del
//! usuario (%APPDATA%\LogViewer\config, ~/.config/logviewer).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const CONFIG_FILES: &[&str] = &[
    "profiles.json",
    "favorites.json",
    "settings.json",
    "window.json",
];

/// Carpeta de configuración elegida (se decide una vez por ejecución).
pub fn config_dir() -> Option<&'static Path> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(choose_config_dir).as_deref()
}

/// Ruta completa de un fichero de configuración.
pub fn config_file(name: &str) -> Option<PathBuf> {
    Some(config_dir()?.join(name))
}

fn user_config_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "LogViewer").map(|d| d.config_dir().to_path_buf())
}

fn exe_config_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("config"))
}

/// ¿Se puede crear la carpeta y escribir en ella?
fn is_writable(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".write_test");
    let ok = std::fs::write(&probe, b"ok").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

fn choose_config_dir() -> Option<PathBuf> {
    let user = user_config_dir();
    if let Some(exe) = exe_config_dir()
        && is_writable(&exe)
    {
        if let Some(user) = &user {
            migrate(user, &exe);
        }
        return Some(exe);
    }
    let user = user?;
    std::fs::create_dir_all(&user).ok()?;
    Some(user)
}

/// Primera vez que se usa la carpeta del ejecutable: copia la configuración
/// que hubiera en la carpeta del usuario (versiones anteriores la guardaban
/// allí). Solo si la nueva aún no tiene ningún fichero.
fn migrate(from: &Path, to: &Path) {
    if CONFIG_FILES.iter().any(|f| to.join(f).exists()) {
        return;
    }
    for f in CONFIG_FILES {
        let src = from.join(f);
        if src.is_file() {
            let _ = std::fs::copy(&src, to.join(f));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_copies_only_into_an_empty_folder() {
        let base = std::env::temp_dir().join("logviewer_test_paths");
        let _ = std::fs::remove_dir_all(&base);
        let (old, new) = (base.join("old"), base.join("new"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("settings.json"), "{}").unwrap();
        std::fs::write(old.join("otro.txt"), "x").unwrap();
        migrate(&old, &new);
        assert!(new.join("settings.json").is_file());
        assert!(!new.join("otro.txt").exists());
        // Ya tiene configuración: no se pisa.
        std::fs::write(old.join("settings.json"), "{\"language\":\"fr\"}").unwrap();
        migrate(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("settings.json")).unwrap(), "{}");
        assert!(is_writable(&new));
        let _ = std::fs::remove_dir_all(&base);
    }
}
