//! Hidden grid columns: per file (chosen from the grid header or the
//! Columns menu) or, if none, the ones of the tab's profile.

use super::{LogViewerApp, file_key, style};
use crate::config::settings;
use crate::i18n::t;

impl LogViewerApp {
    /// Hidden columns of tab `i`: the ones chosen for its file from the grid
    /// header or, if none, the ones of its profile.
    pub(super) fn load_hidden_columns(&mut self, i: usize) {
        let per_file = self.tabs[i]
            .current_file
            .as_ref()
            .and_then(|p| self.settings.hidden_columns.get(&file_key(p)));
        let hidden = match per_file {
            Some(h) => h.clone(),
            None => self.tabs[i]
                .current_profile(&self.profiles)
                .and_then(|idx| self.profiles.get(idx))
                .map(|p| p.hidden_columns.iter().cloned().collect())
                .unwrap_or_default(),
        };
        self.tabs[i].hidden_columns = hidden;
    }

    /// Hides or shows a grid column in the active tab and saves it per file
    /// in `settings.json`. The visible ones are fitted to their content: with
    /// another number of columns egui forgets the widths they had.
    pub(super) fn set_column_hidden(&mut self, name: &str, hidden: bool) {
        let tab = &mut self.tabs[self.active];
        if hidden {
            tab.hidden_columns.insert(name.to_string());
        } else {
            tab.hidden_columns.remove(name);
        }
        tab.view.pending_autofit = true;
        if let Some(path) = &tab.current_file {
            let key = file_key(path);
            if tab.hidden_columns.is_empty() {
                self.settings.hidden_columns.remove(&key);
            } else {
                self.settings
                    .hidden_columns
                    .insert(key, tab.hidden_columns.clone());
            }
            settings::save_settings(&self.settings);
        }
    }

    /// Switches to hide/show columns (grid header menu and Columns button).
    /// Returns the requested change: (column, hide).
    pub(super) fn columns_menu_ui(&self, ui: &mut egui::Ui) -> Option<(String, bool)> {
        rust_ui::menu_style(ui);
        let tab = self.active_tab();
        let visible = tab
            .compiled
            .columns
            .iter()
            .filter(|c| !tab.hidden_columns.contains(*c))
            .count();
        let mut change = None;
        for col in &tab.compiled.columns {
            let mut shown = !tab.hidden_columns.contains(col);
            // At least one column always stays visible.
            let enabled = !shown || visible > 1;
            if ui
                .add_enabled_ui(enabled, |ui| {
                    style::toggle_label(ui, &mut shown, col).on_hover_text(t("tip.column_visible"))
                })
                .inner
                .changed()
            {
                change = Some((col.clone(), !shown));
            }
        }
        change
    }
}
