//! Which profile each tab uses: saved profiles of favorites and sessions,
//! the default profile, and applying a profile or Custom regex to the active
//! tab.

use super::LogViewerApp;
use crate::config::favorites::{self, FavNode};
use crate::config::settings;

impl LogViewerApp {
    /// Saved profile of a log (favorite or session) in tab `i`: its own regex
    /// (Custom) if any; otherwise its profile (by id); if it has none (or it
    /// no longer exists), the default profile; and without a default
    /// profile, the tab keeps the one it had.
    pub(super) fn apply_saved_profile(&mut self, i: usize, profile_id: Option<u64>, pattern: &str) {
        if !pattern.is_empty() {
            self.tabs[i].custom_pattern = pattern.to_string();
            self.tabs[i].apply_custom_pattern();
            return;
        }
        let idx = profile_id
            .and_then(|id| self.profiles.iter().position(|p| p.id == id))
            .or_else(|| self.default_profile_index());
        if let Some(idx) = idx
            && self.tabs[i].current_profile(&self.profiles) != Some(idx)
        {
            let p = self.profiles[idx].clone();
            self.tabs[i].apply_profile(&p);
        }
    }

    /// Index of the default profile, if there is one and it still exists.
    pub(super) fn default_profile_index(&self) -> Option<usize> {
        let name = self.settings.default_profile.as_ref()?;
        self.profiles.iter().position(|p| &p.name == name)
    }

    /// Marks (or unmarks, with `None`) profile `idx` as the default profile.
    pub(super) fn set_default_profile(&mut self, idx: Option<usize>) {
        self.settings.default_profile = idx
            .and_then(|i| self.profiles.get(i))
            .map(|p| p.name.clone());
        settings::save_settings(&self.settings);
    }

    /// The user chose a profile (or Custom regex) for the log of tab `i`: if
    /// it is a favorite, it is saved with it (the profile id, or the regex in
    /// Custom).
    fn sync_fav_profile(&mut self, i: usize) {
        let Some(tab) = self.tabs.get(i) else {
            return;
        };
        let Some(fid) = tab.open_fav_id else {
            return;
        };
        let profile_id = tab.profile_id;
        let pattern = if tab.is_custom() {
            tab.compiled.pattern.clone()
        } else {
            String::new()
        };
        if let Some(FavNode::Log { favorite, .. }) = self.favorites.find_mut(fid)
            && (favorite.profile_id != profile_id || favorite.pattern != pattern)
        {
            favorite.profile_id = profile_id;
            favorite.pattern = pattern;
            favorites::save_favorites(&self.favorites);
        }
    }

    /// Applies profile `idx` of the list to the active tab.
    pub(super) fn active_apply_profile(&mut self, idx: usize) {
        let i = self.active;
        let Some(p) = self.profiles.get(idx).cloned() else {
            return;
        };
        self.tabs[i].apply_profile(&p);
        self.sync_fav_profile(i);
        self.load_hidden_columns(i);
    }

    /// Applies the Custom regex of the active tab.
    pub(super) fn active_apply_custom(&mut self) {
        let i = self.active;
        self.tabs[i].apply_custom_pattern();
        if self.tabs[i].regex_error.is_none() && !self.tabs[i].custom_pattern.trim().is_empty() {
            self.sync_fav_profile(i);
            self.load_hidden_columns(i);
        }
    }
}
