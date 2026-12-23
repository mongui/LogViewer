//! Where the configuration lives (profiles.json, favorites.json,
//! settings.json, window.json): in the `config` folder next to the
//! executable, so the app is portable. If that folder is not writable (e.g.
//! installed in Program Files, or in /usr/bin), the user's config folder is
//! used instead (%APPDATA%\LogViewer\config, ~/.config/logviewer).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Serialize;
use serde::de::DeserializeOwned;

const CONFIG_FILES: &[&str] = &[
    "profiles.json",
    "favorites.json",
    "settings.json",
    "window.json",
];

/// Chosen config folder (decided once per run).
pub fn config_dir() -> Option<&'static Path> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(choose_config_dir).as_deref()
}

/// Full path of a config file.
pub fn config_file(name: &str) -> Option<PathBuf> {
    Some(config_dir()?.join(name))
}

/// Reads and parses the JSON config file `name`. `None` if it doesn't exist
/// or is not valid.
pub fn load_json<T: DeserializeOwned>(name: &str) -> Option<T> {
    let data = std::fs::read_to_string(config_file(name)?).ok()?;
    serde_json::from_str(&data).ok()
}

/// Writes the JSON config file `name`. Tests never write the user's real
/// configuration.
pub fn save_json<T: Serialize + ?Sized>(name: &str, value: &T) {
    if cfg!(test) {
        return;
    }
    let Some(path) = config_file(name) else {
        return;
    };
    if let Ok(json) = serde_json::to_string_pretty(value) {
        let _ = std::fs::write(path, json);
    }
}

fn user_config_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "LogViewer").map(|d| d.config_dir().to_path_buf())
}

fn exe_config_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("config"))
}

/// Can the folder be created and written to?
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

/// First time the executable's folder is used: copy the configuration found
/// in the user's folder (older versions stored it there). Only if the new
/// folder has no config file yet.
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
        std::fs::write(old.join("other.txt"), "x").unwrap();
        migrate(&old, &new);
        assert!(new.join("settings.json").is_file());
        assert!(!new.join("other.txt").exists());
        // It already has a configuration: it is not overwritten.
        std::fs::write(old.join("settings.json"), "{\"language\":\"fr\"}").unwrap();
        migrate(&old, &new);
        assert_eq!(
            std::fs::read_to_string(new.join("settings.json")).unwrap(),
            "{}"
        );
        assert!(is_writable(&new));
        let _ = std::fs::remove_dir_all(&base);
    }
}
