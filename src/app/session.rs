//! Session: reopening the tabs of the last run and saving the open ones,
//! plus the migration of configurations from older versions.

use std::path::PathBuf;

use super::LogViewerApp;
use crate::config::favorites;
use crate::config::settings::{self, SavedTab, Settings};

impl LogViewerApp {
    /// Reopens the tabs left open when the app was closed (the ones no longer
    /// on disk are skipped).
    pub(super) fn restore_session(&mut self) {
        let saved = self.settings.tabs.clone();
        let active = self.settings.active_tab;
        let mut opened = 0;
        let mut new_active = 0;
        for (i, st) in saved.iter().enumerate() {
            let path = PathBuf::from(&st.path);
            if !path.is_file() {
                continue;
            }
            if opened > 0 {
                self.spawn_tab_like_active();
            }
            let idx = self.active;
            let fav_id = st
                .fav_id
                .filter(|id| self.favorites.favorite(*id).is_some());
            self.tabs[idx].open_fav_id = fav_id;
            self.apply_saved_profile(idx, st.profile_id, &st.pattern);
            self.prepare_tab(idx);
            let notifier = self.notifier.clone();
            self.tabs[idx].open_file(path, &notifier);
            self.load_hidden_columns(idx);
            self.load_bookmarks(idx);
            self.tabs[idx].set_alert(&st.alert);
            if i == active {
                new_active = idx;
            }
            opened += 1;
        }
        self.active = new_active.min(self.tabs.len() - 1);
    }

    /// Current state for `settings.json` (tabs with an open file).
    pub(super) fn session_snapshot(&self) -> Settings {
        let mut s = self.settings.clone();
        s.tabs.clear();
        s.active_tab = 0;
        for (i, tab) in self.tabs.iter().enumerate() {
            let Some(path) = &tab.current_file else {
                continue;
            };
            if i == self.active {
                s.active_tab = s.tabs.len();
            }
            s.tabs.push(SavedTab {
                path: path.to_string_lossy().to_string(),
                profile_id: tab.profile_id,
                // The regex is only saved in Custom.
                pattern: if tab.is_custom() {
                    tab.compiled.pattern.clone()
                } else {
                    String::new()
                },
                fav_id: tab.open_fav_id,
                alert: tab.alert_pattern.clone(),
            });
        }
        s
    }

    /// Saves `settings.json` if the session changed.
    pub(super) fn save_session_if_changed(&mut self) {
        let snap = self.session_snapshot();
        if snap != self.settings {
            settings::save_settings(&snap);
            self.settings = snap;
        }
    }

    /// Configuration from older versions: favorites and the session stored
    /// the profile's literal regex. They now store its id (the regex only
    /// stays in the ones matching no profile: Custom).
    pub(super) fn migrate_patterns_to_profile_ids(&mut self) {
        if self.favorites.assign_profile_ids(&self.profiles) {
            favorites::save_favorites(&self.favorites);
        }
        let mut changed = false;
        for st in &mut self.settings.tabs {
            if st.profile_id.is_none()
                && !st.pattern.is_empty()
                && let Some(p) = self.profiles.iter().find(|p| p.pattern == st.pattern)
            {
                st.profile_id = Some(p.id);
                st.pattern.clear();
                changed = true;
            }
        }
        if changed {
            settings::save_settings(&self.settings);
        }
    }
}
