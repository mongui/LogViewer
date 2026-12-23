//! Top bar: favorites panel toggle, Open, Follow tail, Pause, End, Clear,
//! Export and Preferences.

use super::{LogViewerApp, icons, style};
use crate::config::settings;
use crate::i18n::t;

impl LogViewerApp {
    pub(super) fn top_bar_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (fav_icon, fav_tip) = if self.settings.show_favorites {
                (icons::CHEVRON_LEFT, t("top.hide_favorites"))
            } else {
                (icons::CHEVRON_RIGHT, t("top.show_favorites"))
            };
            // No frame or background unless hovered (like the folder arrows).
            if style::flat_icon_button(ui, fav_icon)
                .on_hover_text(fav_tip)
                .clicked()
            {
                self.settings.show_favorites = !self.settings.show_favorites;
                settings::save_settings(&self.settings);
            }
            if ui
                .button(icons::with(icons::FOLDER_OPEN, &t("top.open_log")))
                .on_hover_text(t("tip.open_log"))
                .clicked()
            {
                self.open_dialog();
            }
            let tab = &mut self.tabs[self.active];
            let was_follow = tab.follow_tail;
            style::toggle_label(ui, &mut tab.follow_tail, t("top.follow_tail"))
                .on_hover_text(t("tip.follow_tail"));
            if tab.follow_tail && !was_follow {
                // When turned back on, go to the end once.
                tab.view.scroll_to_bottom_req = true;
            }
            style::toggle_label(ui, &mut self.paused, t("top.pause")).on_hover_text(t("tip.pause"));
            if ui
                .button(icons::with(icons::GO_END, &t("top.go_end")))
                .on_hover_text(t("tip.go_end"))
                .clicked()
            {
                let tab = self.active_tab_mut();
                tab.follow_tail = true;
                tab.view.scroll_to_bottom_req = true;
            }
            let has_file = self.active_tab().current_file.is_some();
            let clear = egui::Button::new(icons::with(icons::CLEAR_LOG, &t("top.clear_log")));
            if ui
                .add_enabled(has_file, clear)
                .on_hover_text(t("top.clear_log_tip"))
                .clicked()
            {
                self.confirm_truncate = Some(self.active_tab().uid);
            }
            let can_export = has_file && self.active_tab().visible_len() > 0;
            let export = egui::Button::new(icons::with(icons::EXPORT, &t("top.export")));
            if ui
                .add_enabled(can_export, export)
                .on_hover_text(t("top.export_tip"))
                .clicked()
            {
                self.export_filtered();
            }
            // Preferences, on the right.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(icons::with(icons::SETTINGS, &t("prefs.title")))
                    .on_hover_text(t("tip.prefs"))
                    .clicked()
                {
                    self.open_preferences();
                }
            });
        });
    }
}
