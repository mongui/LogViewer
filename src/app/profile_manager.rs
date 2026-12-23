//! "Manage profiles" modal: list of profiles and editor of the selected one
//! (name, regex, multiline, hidden columns, default profile and the column
//! detector).

use std::collections::BTreeSet;

use super::modal::{modal_title, movable_modal};
use super::{LogViewerApp, icons, style};
use crate::config::{favorites, settings};
use crate::i18n::{t, tf};
use crate::log::detect;
use crate::log::profile::{self, CompiledProfile, LogProfile};
use crate::tab::Tab;

/// State of the "Manage profiles" modal: the profile being edited.
#[derive(Default)]
pub(super) struct ProfileManager {
    pub(super) open: bool,
    /// Profile of the list being edited; `None` = a new unsaved one.
    pub(super) selected: Option<usize>,
    pub(super) name: String,
    pub(super) pattern: String,
    /// Hidden columns of the profile being edited.
    pub(super) hidden: BTreeSet<String>,
    /// Multiline records (see `LogProfile::multiline`).
    pub(super) multiline: bool,
    /// Columns of the regex in the fields: (regex, columns or `None` if it
    /// doesn't compile). Recomputed only when the regex changes.
    columns_cache: Option<(String, Option<Vec<String>>)>,
    /// Height of the right column (name, regex, columns…) in the previous
    /// frame: the profile list on the left reaches down to it.
    right_height: f32,
    /// Result of the last save: (ok, message).
    pub(super) msg: Option<(bool, String)>,
}

/// Action requested in the modal during a frame.
enum PmAction {
    Select(usize),
    New,
    Delete,
    Move(isize),
    Save,
    SaveAndApply,
    Detect,
    SetDefault(bool),
    Close,
}

impl ProfileManager {
    /// Fills the fields with profile `idx` of `profiles`.
    fn load(&mut self, idx: usize, profiles: &[LogProfile]) {
        let Some(p) = profiles.get(idx) else {
            return;
        };
        self.selected = Some(idx);
        self.name = p.name.clone();
        self.pattern = p.pattern.clone();
        self.hidden = p.hidden_columns.iter().cloned().collect();
        self.multiline = p.multiline;
        self.msg = None;
    }

    /// Fields for a new profile, with an empty regex.
    pub(super) fn start_new(&mut self) {
        self.selected = None;
        self.name = t("pm.new_name");
        self.pattern.clear();
        self.hidden.clear();
        self.multiline = true;
        self.msg = None;
    }

    /// What prevents saving the name of the fields, if anything: empty, equal
    /// to another profile's (ignoring case and surrounding spaces) or
    /// "Custom", the combo option for the own regex.
    pub(super) fn name_problem(&self, profiles: &[LogProfile]) -> Option<String> {
        let key = |s: &str| s.trim().to_lowercase();
        let name = key(&self.name);
        if name.is_empty() {
            return Some(t("pm.name_empty"));
        }
        if name == key(&t("profile.custom")) || name == "custom" {
            return Some(t("pm.name_reserved"));
        }
        profiles
            .iter()
            .enumerate()
            .any(|(i, p)| Some(i) != self.selected && key(&p.name) == name)
            .then(|| t("pm.name_taken"))
    }

    /// The profile of the fields, ready to be saved, and its compiled regex.
    /// Only the hidden columns present in the regex are kept. `Err` with the
    /// message if the name or the regex aren't valid.
    fn build(&self, profiles: &[LogProfile]) -> Result<(LogProfile, CompiledProfile), String> {
        if let Some(problem) = self.name_problem(profiles) {
            return Err(problem);
        }
        let name = self.name.trim().to_string();
        let compiled =
            profile::compile_profile(&LogProfile::new(name.clone(), self.pattern.clone()))
                .map_err(|e| tf("regex.invalid", &[&e]))?;
        let hidden_columns = compiled
            .columns
            .iter()
            .filter(|c| self.hidden.contains(*c))
            .cloned()
            .collect();
        let id = self
            .selected
            .and_then(|idx| profiles.get(idx))
            .map_or_else(|| profile::next_profile_id(profiles), |p| p.id);
        let edited = LogProfile {
            id,
            name,
            pattern: self.pattern.clone(),
            hidden_columns,
            multiline: self.multiline,
        };
        Ok((edited, compiled))
    }

    /// Columns of the regex in the fields (`None` if it doesn't compile).
    fn columns(&mut self) -> Option<Vec<String>> {
        match &self.columns_cache {
            Some((pattern, cols)) if *pattern == self.pattern => cols.clone(),
            _ => {
                let cols = profile::compile_profile(&LogProfile::new("", self.pattern.clone()))
                    .ok()
                    .map(|c| c.columns);
                self.columns_cache = Some((self.pattern.clone(), cols.clone()));
                cols
            }
        }
    }

    // ---- column detector (`log::detect`): to remove it, delete this method,
    // the "Detect" button of `editor_ui`, `LogViewerApp::pm_detect`,
    // `mod detect;` in `log/mod.rs` and the `detect.*` keys of the .ini
    // files ----

    /// Proposes a regex for the log of `tab` and loads it into the fields
    /// (without saving it): if an existing profile fits, it is selected;
    /// otherwise a new profile is filled with the inferred regex.
    fn detect(&mut self, tab: &Tab, profiles: &[LogProfile]) {
        if tab.store.is_empty() {
            self.msg = Some((false, t("detect.no_file")));
            return;
        }
        let Some(d) = detect::detect(tab.store.iter().map(|r| r.raw()), profiles) else {
            self.msg = Some((false, t("detect.nothing")));
            return;
        };
        let cols = d.columns.join(" | ");
        let existing = d
            .existing
            .as_ref()
            .and_then(|n| profiles.iter().position(|p| &p.name == n));
        let msg = match existing {
            Some(idx) => {
                self.load(idx, profiles);
                tf(
                    "detect.existing",
                    &[&profiles[idx].name, &d.matched, &d.sample],
                )
            }
            None => {
                self.selected = None;
                self.name = t("detect.new_name");
                self.pattern = d.pattern;
                tf("detect.found", &[&cols, &d.matched, &d.sample])
            }
        };
        self.msg = Some((true, msg));
    }

    // ---- end of column detector ----

    /// Left side: the list of profiles and the New / Delete / up / down
    /// buttons.
    fn list_ui(
        &self,
        ui: &mut egui::Ui,
        profiles: &[LogProfile],
        default_idx: Option<usize>,
    ) -> Option<PmAction> {
        let mut action = None;
        let buttons_h = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
        let frame_margins = 2.0 * ui.style().spacing.window_margin.top as f32 + 4.0;
        let list_h = if self.right_height > 0.0 {
            (self.right_height - buttons_h - frame_margins).max(160.0)
        } else {
            320.0
        };
        ui.vertical(|ui| {
            ui.set_width(240.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("pm_list")
                    // Height: the right column's in the previous frame minus
                    // the buttons below (never the available one: with it
                    // the modal grew endlessly every frame).
                    .min_scrolled_height(list_h)
                    .max_height(list_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (i, p) in profiles.iter().enumerate() {
                            let sel = self.selected == Some(i);
                            let label = if Some(i) == default_idx {
                                icons::with(icons::STAR, &p.name)
                            } else {
                                p.name.clone()
                            };
                            if ui.selectable_label(sel, label).clicked() {
                                action = Some(PmAction::Select(i));
                            }
                        }
                    });
            });
            ui.horizontal(|ui| {
                if ui
                    .button(icons::with(icons::ADD, &t("pm.new")))
                    .on_hover_text(t("tip.pm_new"))
                    .clicked()
                {
                    action = Some(PmAction::New);
                }
                let delete = egui::Button::new(icons::with(icons::DELETE, &t("pm.delete")));
                if ui
                    .add_enabled(self.selected.is_some(), delete)
                    .on_hover_text(t("tip.pm_delete"))
                    .clicked()
                {
                    action = Some(PmAction::Delete);
                }
                // Reorder: move the selected one up / down.
                let last = profiles.len().saturating_sub(1);
                let can_up = self.selected.is_some_and(|i| i > 0);
                if ui
                    .add_enabled(can_up, egui::Button::new(icons::ARROW_UP))
                    .on_hover_text(t("pm.move_up"))
                    .clicked()
                {
                    action = Some(PmAction::Move(-1));
                }
                let can_down = self.selected.is_some_and(|i| i < last);
                if ui
                    .add_enabled(can_down, egui::Button::new(icons::ARROW_DOWN))
                    .on_hover_text(t("pm.move_down"))
                    .clicked()
                {
                    action = Some(PmAction::Move(1));
                }
            });
        });
        action
    }

    /// Right side: name, regex, columns and the Save buttons.
    fn editor_ui(
        &mut self,
        ui: &mut egui::Ui,
        name_problem: Option<&str>,
        default_idx: Option<usize>,
    ) -> Option<PmAction> {
        let mut action = None;
        ui.label(t("pm.name"));
        ui.add(style::input(&mut self.name).desired_width(f32::INFINITY))
            .on_hover_text(t("tip.pm_name"));
        // Immediate warning (and Save disabled) if the name isn't valid:
        // empty, repeated or reserved.
        if let Some(problem) = name_problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        ui.add_space(4.0);
        ui.label(t("pm.regex"));
        ui.add(
            egui::TextEdit::multiline(&mut self.pattern)
                .desired_rows(8)
                .desired_width(f32::INFINITY)
                .code_editor()
                .hint_text(t("pm.regex_hint")),
        )
        .on_hover_text(t("tip.pm_regex"));
        style::toggle_label(ui, &mut self.multiline, t("pm.multiline"))
            .on_hover_text(t("pm.multiline_tip"));
        // Columns of the regex: ticked = shown.
        if let Some(cols) = self.columns().filter(|c| !c.is_empty()) {
            ui.add_space(4.0);
            ui.label(t("pm.columns"));
            ui.horizontal_wrapped(|ui| {
                for col in &cols {
                    let mut shown = !self.hidden.contains(col);
                    if style::toggle_label(ui, &mut shown, col)
                        .on_hover_text(t("tip.pm_column"))
                        .changed()
                    {
                        if shown {
                            self.hidden.remove(col);
                        } else {
                            self.hidden.insert(col.clone());
                        }
                    }
                }
            });
            ui.small(t("pm.columns_tip"));
        }
        if let Some((ok, msg)) = &self.msg {
            let color = if *ok {
                egui::Color32::LIGHT_GREEN
            } else {
                egui::Color32::RED
            };
            ui.colored_label(color, msg);
        } else if self.selected.is_none() {
            ui.small(t("pm.select_hint"));
        }
        ui.horizontal(|ui| {
            let can_save = name_problem.is_none();
            if ui
                .add_enabled(can_save, egui::Button::new(t("pm.save")))
                .on_hover_text(t("tip.pm_save"))
                .clicked()
            {
                action = Some(PmAction::Save);
            }
            if ui
                .add_enabled(can_save, egui::Button::new(t("pm.save_apply")))
                .on_hover_text(t("pm.save_apply_tip"))
                .clicked()
            {
                action = Some(PmAction::SaveAndApply);
            }
            // Column detector (`log::detect`).
            if ui
                .button(icons::with(icons::DETECT, &t("detect.button")))
                .on_hover_text(t("detect.tip"))
                .clicked()
            {
                action = Some(PmAction::Detect);
            }
            // Only for profiles already saved.
            if let Some(sel) = self.selected {
                let mut is_default = default_idx == Some(sel);
                if style::toggle_label(ui, &mut is_default, t("pm.default"))
                    .on_hover_text(t("pm.default_tip"))
                    .changed()
                {
                    action = Some(PmAction::SetDefault(is_default));
                }
            }
        });
        action
    }
}

impl LogViewerApp {
    pub(super) fn open_profile_manager(&mut self) {
        let current = self.active_tab().current_profile(&self.profiles);
        self.profile_manager = ProfileManager {
            open: true,
            ..Default::default()
        };
        match current {
            Some(idx) => self.pm_select(idx),
            None => self.profile_manager.start_new(),
        }
    }

    /// Fills the fields with profile `idx` of the list.
    pub(super) fn pm_select(&mut self, idx: usize) {
        self.profile_manager.load(idx, &self.profiles);
    }

    /// Runs the column detector on the active tab (see
    /// `ProfileManager::detect`).
    pub(super) fn pm_detect(&mut self) {
        self.profile_manager
            .detect(&self.tabs[self.active], &self.profiles);
    }

    /// Moves the selected profile up (`-1`) or down (`+1`) in the list.
    pub(super) fn pm_move(&mut self, delta: isize) {
        let Some(from) = self.profile_manager.selected else {
            return;
        };
        let Some(to) = from
            .checked_add_signed(delta)
            .filter(|&i| i < self.profiles.len())
        else {
            return;
        };
        // Tabs and favorites point to the profile by id: nothing changes for
        // them.
        self.profiles.swap(from, to);
        self.profile_manager.selected = Some(to);
        profile::save_profiles(&self.profiles);
    }

    /// Validates and saves the profile of the fields (new or existing). The
    /// tabs that used that profile switch to its new version.
    pub(super) fn pm_save(&mut self) {
        let selected = self.profile_manager.selected;
        let (edited, compiled) = match self.profile_manager.build(&self.profiles) {
            Ok(built) => built,
            Err(msg) => {
                self.profile_manager.msg = Some((false, msg));
                return;
            }
        };
        // Tabs using the edited profile (before changing it).
        let users: Vec<usize> = match selected {
            Some(idx) => (0..self.tabs.len())
                .filter(|&i| self.tabs[i].current_profile(&self.profiles) == Some(idx))
                .collect(),
            None => Vec::new(),
        };
        let was_default = selected.is_some() && selected == self.default_profile_index();
        let idx = match selected {
            Some(idx) if idx < self.profiles.len() => {
                self.profiles[idx] = edited;
                idx
            }
            _ => {
                self.profiles.push(edited);
                self.profiles.len() - 1
            }
        };
        profile::save_profiles(&self.profiles);
        if was_default {
            // Renamed: the default profile mark follows the profile.
            self.set_default_profile(Some(idx));
        }
        self.profile_manager.selected = Some(idx);
        // Its tabs use the new version (favorites store the id: nothing to
        // update).
        let p = self.profiles[idx].clone();
        for i in users {
            self.tabs[i].apply_profile(&p);
            self.load_hidden_columns(i);
        }
        // Try the regex on a sample of the loaded rows.
        let tab = self.active_tab();
        let total = tab.store.len();
        let sample = total.min(2000);
        let hits = tab
            .store
            .iter()
            .take(sample)
            .filter(|r| compiled.regex.is_match(r.raw()))
            .count();
        let cols = compiled.columns.join(" | ");
        let detail = if total == 0 {
            tf("pm.valid_no_file", &[&cols])
        } else {
            tf("pm.valid", &[&cols, &hits, &sample])
        };
        self.profile_manager.msg = Some((true, format!("{} {detail}", t("pm.saved"))));
    }

    /// Saves the profile of the fields and applies it to the active tab (it
    /// becomes the selected one in the Profile combo) and, if enabled in
    /// Preferences, autofits its columns. If it can't be saved, nothing is
    /// applied.
    pub(super) fn pm_save_and_apply(&mut self) {
        self.pm_save();
        let saved = matches!(self.profile_manager.msg, Some((true, _)));
        if let (true, Some(idx)) = (saved, self.profile_manager.selected) {
            self.active_apply_profile(idx);
            // The columns may have changed: autofit them like when opening a
            // log (Preferences).
            let autofit = self.settings.autofit_on_open;
            self.active_tab_mut().view.pending_autofit = autofit;
        }
    }

    /// Deletes the selected profile (never the last one). The tabs and
    /// favorites that used it switch to Custom with its regex: they keep
    /// opening the same way.
    pub(super) fn pm_delete(&mut self) {
        let Some(idx) = self.profile_manager.selected else {
            return;
        };
        if self.profiles.len() <= 1 {
            self.profile_manager.msg = Some((false, t("pm.last_one")));
            return;
        }
        if self.default_profile_index() == Some(idx) {
            self.set_default_profile(None);
        }
        let removed = self.profiles.remove(idx);
        if profile::builtin_profiles()
            .iter()
            .any(|b| b.name == removed.name)
            && !self.settings.deleted_builtins.contains(&removed.name)
        {
            self.settings.deleted_builtins.push(removed.name.clone());
            settings::save_settings(&self.settings);
        }
        profile::save_profiles(&self.profiles);
        for tab in &mut self.tabs {
            if tab.profile_id == Some(removed.id) {
                tab.profile_id = None;
                tab.custom_pattern = removed.pattern.clone();
            }
        }
        if self.favorites.profile_deleted(removed.id, &removed.pattern) {
            favorites::save_favorites(&self.favorites);
        }
        self.pm_select(idx.min(self.profiles.len() - 1));
        self.profile_manager.msg = Some((true, tf("pm.deleted", &[&removed.name])));
    }

    pub(super) fn profile_manager_ui(&mut self, ctx: &egui::Context) {
        if !self.profile_manager.open {
            return;
        }
        let default_idx = self.default_profile_index();
        let name_problem = self.profile_manager.name_problem(&self.profiles);
        let mut action = None;
        let pm = &mut self.profile_manager;
        let profiles = &self.profiles;
        let m = movable_modal("profile_manager").show(ctx, |ui| {
            ui.set_width(760.0);
            modal_title(ui, t("pm.title"));
            ui.separator();
            ui.horizontal_top(|ui| {
                if let Some(a) = pm.list_ui(ui, profiles, default_idx) {
                    action = Some(a);
                }
                // Fixed gap between the columns: a vertical `separator()`
                // takes all the available height and made the modal grow
                // endlessly.
                ui.add_space(12.0);
                let right =
                    ui.vertical(|ui| pm.editor_ui(ui, name_problem.as_deref(), default_idx));
                if let Some(a) = right.inner {
                    action = Some(a);
                }
                pm.right_height = right.response.rect.height();
            });
            ui.separator();
            // Fixed height row: a vertically centered `with_layout` claims all
            // the available height and made the modal grow every frame.
            let row = egui::vec2(ui.available_width(), style::CONTROL_HEIGHT);
            ui.allocate_ui_with_layout(
                row,
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    if ui
                        .button(t("common.close"))
                        .on_hover_text(t("tip.close"))
                        .clicked()
                    {
                        action = Some(PmAction::Close);
                    }
                },
            );
        });
        let mut close = m.should_close();
        match action {
            Some(PmAction::Detect) => self.pm_detect(),
            Some(PmAction::Move(delta)) => self.pm_move(delta),
            Some(PmAction::SetDefault(on)) => {
                let sel = self.profile_manager.selected;
                self.set_default_profile(if on { sel } else { None });
            }
            Some(PmAction::Select(i)) => self.pm_select(i),
            Some(PmAction::New) => self.profile_manager.start_new(),
            Some(PmAction::Delete) => self.pm_delete(),
            Some(PmAction::Save) => self.pm_save(),
            Some(PmAction::SaveAndApply) => self.pm_save_and_apply(),
            Some(PmAction::Close) => close = true,
            None => {}
        }
        if close {
            self.profile_manager.open = false;
        }
    }
}
