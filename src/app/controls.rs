//! Controls block above the grid: profile, Custom regex, and the filters
//! (level, search, alert, per column and date range) of the active tab.

use super::{LogViewerApp, icons, style};
use crate::config::settings::{self, SearchEntry};
use crate::i18n::{t, tf};
use crate::log::filter::EMPTY_LEVEL;
use crate::log::timestamp;

/// What the search widgets requested in a frame.
struct SearchOutcome {
    /// Search counter computed before drawing: (current, total).
    counter: (Option<usize>, usize),
    has_query: bool,
    /// A search option (regex, Aa, highlight only) changed.
    changed: bool,
    /// Go to the next (`true`) or previous match.
    step: Option<bool>,
    /// Search chosen from the history.
    pick: Option<SearchEntry>,
}

/// Name shown for a level of the level combo.
fn level_label(level: &str) -> String {
    if level == EMPTY_LEVEL {
        t("level.empty")
    } else {
        level.to_string()
    }
}

impl LogViewerApp {
    /// Profile, regex and filters (level, search and per column) of the
    /// active tab.
    pub(super) fn controls_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let i = self.active;
        self.profile_row_ui(ui);
        // The Regex field only in Custom.
        if self.tabs[i].is_custom() {
            self.custom_regex_ui(ui, ctx);
        }
        let tab = &self.tabs[i];
        if let Some(e) = &tab.regex_error {
            ui.colored_label(egui::Color32::RED, tf("regex.invalid", &[e]));
        } else {
            ui.small(tf("regex.columns", &[&tab.compiled.columns.join(" | ")]));
        }
        // Filters: level, search and per column on the same line.
        ui.horizontal_wrapped(|ui| {
            self.level_filter_ui(ui, i);
            let search = self.search_ui(ui, i);
            self.alert_ui(ui, i);
            // Clear every filter, next to the drop-down.
            if ui
                .button(icons::BROOM)
                .on_hover_text(t("tip.clear_filters"))
                .clicked()
            {
                self.tabs[i].clear_filters();
            }
            // Go to line (same as Ctrl+L).
            ui.separator();
            if ui
                .add_enabled(
                    self.tabs[i].current_file.is_some(),
                    egui::Button::new(t("goto.button")),
                )
                .on_hover_text(t("tip.goto_button"))
                .clicked()
            {
                self.goto_line = Some(String::new());
            }
            self.apply_search_outcome(i, &search);
            // Match counter (F3 / Shift+F3 step through them).
            if search.has_query {
                let (current, total) = search.counter;
                let cur = current.map_or("–".to_string(), |c| c.to_string());
                ui.label(tf("search.counter", &[&cur, &total]));
            }
            ui.separator();
            self.filter_toggles_ui(ui, i);
        });
        // Column filters (shown with their button).
        if self.show_col_filters {
            self.column_filters_ui(ui, i);
        }
        // Date range (shown with its button; if there is a date column).
        if self.show_date_filters && self.tabs[i].compiled.time_column().is_some() {
            self.date_range_ui(ui, i);
        }
        if let Some(e) = &self.tabs[i].query_error {
            ui.colored_label(egui::Color32::RED, tf("filter.query_invalid", &[e]));
        }
    }

    /// Profile combo, Columns menu and "Manage profiles".
    fn profile_row_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(t("profile.label"));
            // Profile in use; `None` = Custom (own regex), the last option.
            let current = self.active_tab().current_profile(&self.profiles);
            let cur_name = current
                .and_then(|i| self.profiles.get(i))
                .map(|p| p.name.clone())
                .unwrap_or_else(|| t("profile.custom"));
            let mut new_sel = current;
            egui::ComboBox::from_id_salt("profile_combo")
                .selected_text(cur_name)
                .show_ui(ui, |ui| {
                    for (i, p) in self.profiles.iter().enumerate() {
                        ui.selectable_value(&mut new_sel, Some(i), &p.name);
                    }
                    ui.separator();
                    ui.selectable_value(&mut new_sel, None, t("profile.custom"));
                })
                .response
                .on_hover_text(t("tip.profile"));
            if new_sel != current {
                match new_sel {
                    Some(sel) => self.active_apply_profile(sel),
                    // Custom: the Regex field appears, empty.
                    None => self.active_tab_mut().select_custom(),
                }
            }
            // Hide/show grid columns (also with a right click on the header).
            let mut column_change = None;
            ui.menu_button(
                icons::with(icons::COLUMNS, &t("filter.columns_menu")),
                |ui| {
                    column_change = self.columns_menu_ui(ui);
                },
            )
            .response
            .on_hover_text(t("tip.columns_menu"));
            if let Some((name, hide)) = column_change {
                self.set_column_hidden(&name, hide);
            }
            if ui
                .button(icons::with(icons::SETTINGS, &t("profile.manage")))
                .on_hover_text(t("tip.profile_manage"))
                .clicked()
            {
                self.open_profile_manager();
            }
        });
    }

    /// Regex field of Custom (Enter or ▶ apply it).
    fn custom_regex_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let i = self.active;
        ui.horizontal(|ui| {
            ui.label(t("regex.label"));
            let entered = ui
                .add(
                    style::input(&mut self.tabs[i].custom_pattern)
                        .desired_width(ui.available_width() - 40.0)
                        .code_editor()
                        .hint_text(t("regex.hint")),
                )
                .on_hover_text(t("tip.custom_regex"))
                .lost_focus()
                && ctx.input(|input| input.key_pressed(egui::Key::Enter));
            if entered {
                self.active_apply_custom();
            }
            if ui
                .button(icons::PLAY)
                .on_hover_text(t("regex.apply_tip"))
                .clicked()
            {
                self.active_apply_custom();
            }
        });
    }

    /// Level combo of tab `i`, with the number of rows of each level.
    fn level_filter_ui(&mut self, ui: &mut egui::Ui, i: usize) {
        let all = t("filter.all");
        let levels: Vec<(String, usize)> = self.tabs[i].levels.sorted().to_vec();
        let mut lvl = self.tabs[i].filter.level.clone();
        ui.label(t("filter.level"));
        egui::ComboBox::from_id_salt("level_combo")
            .selected_text(lvl.as_deref().map_or_else(|| all.clone(), level_label))
            .show_ui(ui, |ui| {
                if ui.selectable_label(lvl.is_none(), &all).clicked() {
                    lvl = None;
                }
                for (name, count) in &levels {
                    let text = format!("{} ({count})", level_label(name));
                    if ui
                        .selectable_label(lvl.as_deref() == Some(name), &text)
                        .clicked()
                    {
                        lvl = Some(name.clone());
                    }
                }
            })
            .response
            .on_hover_text(t("tip.level_filter"));
        if lvl != self.tabs[i].filter.level {
            self.tabs[i].filter.level = lvl;
            self.tabs[i].mark_filter_changed();
        }
    }

    /// Search field and its drop-down: options (regex, Aa, highlight only),
    /// previous / next match and, at the end, the latest searches. It doesn't
    /// close when touching the options; it does when choosing a search or
    /// clicking outside. The requests are applied by `apply_search_outcome`.
    fn search_ui(&mut self, ui: &mut egui::Ui, i: usize) -> SearchOutcome {
        ui.label(t("filter.search"));
        let search = ui
            .add(
                style::input(&mut self.tabs[i].filter.query)
                    .desired_width(200.0)
                    .hint_text(t("filter.search_hint")),
            )
            .on_hover_text(t("tip.search"));
        if search.changed() {
            self.tabs[i].mark_filter_changed();
        }
        // The search is added to the history when confirmed (Enter or leaving
        // the field); not while typing.
        if search.lost_focus() {
            let f = &self.tabs[i].filter;
            let (q, re) = (f.query.clone(), f.use_regex);
            if self.settings.remember_search(&q, re) {
                settings::save_settings(&self.settings);
            }
        }
        let mut out = SearchOutcome {
            counter: self.tabs[i].search_counter(),
            has_query: !self.tabs[i].filter.query.trim().is_empty(),
            changed: false,
            step: None,
            pick: None,
        };
        let total = out.counter.1;
        egui::ComboBox::from_id_salt("search_history")
            .selected_text(icons::FILTER)
            .width(0.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            // Tall enough for the default history (10 searches) without
            // scrolling; longer histories scroll.
            .height(480.0)
            .show_ui(ui, |ui| {
                let f = &mut self.tabs[i].filter;
                out.changed |= style::toggle_label(ui, &mut f.use_regex, t("filter.regex"))
                    .on_hover_text(t("tip.regex"))
                    .changed();
                out.changed |= style::toggle_label(ui, &mut f.case_sensitive, t("filter.case"))
                    .on_hover_text(t("tip.case"))
                    .changed();
                out.changed |= style::toggle_label(ui, &mut f.search_only, t("filter.search_only"))
                    .on_hover_text(t("filter.search_only_tip"))
                    .changed();
                ui.separator();
                // Previous / next: on one line, icon only, each half the
                // width of the drop-down.
                let can_step = out.has_query && total > 0;
                ui.horizontal(|ui| {
                    let gap = ui.spacing().item_spacing.x;
                    let size = egui::vec2(
                        ((ui.available_width() - gap) / 2.0).max(24.0),
                        ui.spacing().interact_size.y,
                    );
                    for (forward, icon, tip) in [
                        (false, icons::EXPAND_LESS, "search.prev_tip"),
                        (true, icons::EXPAND_MORE, "search.next_tip"),
                    ] {
                        if ui
                            .add_enabled_ui(can_step, |ui| {
                                ui.add_sized(size, egui::Button::new(icon))
                            })
                            .inner
                            .on_hover_text(t(tip))
                            .clicked()
                        {
                            out.step = Some(forward);
                        }
                    }
                });
                // Latest searches, at the end.
                ui.separator();
                if self.settings.search_history.is_empty() {
                    ui.weak(t("filter.history_empty"));
                }
                for e in self
                    .settings
                    .search_history
                    .iter()
                    .take(self.settings.search_history_max.max(1))
                {
                    let label = if e.regex {
                        format!("{}   (regex)", e.query)
                    } else {
                        e.query.clone()
                    };
                    if ui.selectable_label(false, label).clicked() {
                        out.pick = Some(e.clone());
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text(t("filter.history_tip"));
        out
    }

    fn apply_search_outcome(&mut self, i: usize, search: &SearchOutcome) {
        if search.changed {
            self.tabs[i].mark_filter_changed();
        }
        if let Some(forward) = search.step {
            self.tabs[i].goto_search_hit(forward);
        }
        if let Some(e) = &search.pick {
            let tab = &mut self.tabs[i];
            tab.filter.query = e.query.clone();
            tab.filter.use_regex = e.regex;
            tab.mark_filter_changed();
            if self.settings.remember_search(&e.query, e.regex) {
                settings::save_settings(&self.settings);
            }
        }
    }

    /// Alert: drop-down with the pattern; only the alarm icon (highlighted if
    /// an alert is set, red if the pattern is invalid).
    fn alert_ui(&mut self, ui: &mut egui::Ui, i: usize) {
        let mut alert = self.tabs[i].alert_pattern.clone();
        let invalid = self.tabs[i].alert_invalid();
        let mut icon = egui::RichText::new(icons::ALARM);
        if invalid {
            icon = icon.color(ui.visuals().error_fg_color);
        } else if !alert.trim().is_empty() {
            icon = icon.color(ui.visuals().widgets.hovered.bg_stroke.color);
        }
        let mut alert_changed = false;
        egui::ComboBox::from_id_salt("alert_pattern")
            .selected_text(icon)
            .width(0.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.set_min_width(420.0);
                ui.label(t("alert.label"));
                let mut input = style::input(&mut alert)
                    .desired_width(400.0)
                    .hint_text(t("alert.hint"));
                if invalid {
                    input = input.text_color(ui.visuals().error_fg_color);
                }
                alert_changed = ui.add(input).on_hover_text(t("tip.alert_input")).changed();
                ui.add(egui::Label::new(egui::RichText::new(t("alert.tip")).small()).wrap());
            })
            .response
            .on_hover_text(t("alert.tip"));
        if alert_changed {
            self.tabs[i].set_alert(&alert);
        }
    }

    /// Buttons that show the column filters and the date range below; in
    /// parentheses, how many are active.
    fn filter_toggles_ui(&mut self, ui: &mut egui::Ui, i: usize) {
        let expand_icon = |open: bool| {
            if open {
                icons::EXPAND_LESS
            } else {
                icons::EXPAND_MORE
            }
        };
        let col_active = self.tabs[i]
            .filter
            .column_filters
            .iter()
            .filter(|c| !c.trim().is_empty())
            .count();
        let mut label = icons::with(
            expand_icon(self.show_col_filters),
            &t("filter.columns_toggle"),
        );
        if col_active > 0 {
            label.push_str(&format!(" ({col_active})"));
        }
        if ui
            .add(egui::Button::new(label).selected(self.show_col_filters))
            .on_hover_text(t("tip.by_column"))
            .clicked()
        {
            self.show_col_filters = !self.show_col_filters;
        }
        if self.tabs[i].compiled.time_column().is_some() {
            let f = &self.tabs[i].filter;
            let dates_active = [&f.date_from, &f.date_to]
                .iter()
                .filter(|d| !d.trim().is_empty())
                .count();
            let mut label = icons::with(
                expand_icon(self.show_date_filters),
                &t("filter.dates_toggle"),
            );
            if dates_active > 0 {
                label.push_str(&format!(" ({dates_active})"));
            }
            if ui
                .add(egui::Button::new(label).selected(self.show_date_filters))
                .on_hover_text(t("tip.dates"))
                .clicked()
            {
                self.show_date_filters = !self.show_date_filters;
            }
        }
    }

    /// One text field per visible column.
    fn column_filters_ui(&mut self, ui: &mut egui::Ui, i: usize) {
        ui.horizontal_wrapped(|ui| {
            ui.label(t("filter.columns"));
            let tab = &mut self.tabs[i];
            let n = tab.compiled.columns.len();
            tab.filter.ensure_columns(n);
            let mut changed = false;
            for col_i in 0..n {
                // Column hidden in the grid: its filter isn't shown either (if
                // it had text, it still applies).
                if tab.column_hidden(col_i) {
                    continue;
                }
                let hint = tab.compiled.columns[col_i].clone();
                if ui
                    .add(
                        style::input(&mut tab.filter.column_filters[col_i])
                            .desired_width(110.0)
                            .hint_text(hint),
                    )
                    .on_hover_text(t("tip.column_filter"))
                    .changed()
                {
                    changed = true;
                }
            }
            if changed {
                tab.mark_filter_changed();
            }
        });
    }

    /// Date range filter: from / to and shortcuts relative to the last date
    /// of the log.
    fn date_range_ui(&mut self, ui: &mut egui::Ui, i: usize) {
        ui.horizontal_wrapped(|ui| {
            ui.label(t("dates.label"));
            let mut changed = false;
            for (field, hint, end) in [(0, t("dates.from"), false), (1, t("dates.to"), true)] {
                let f = &mut self.tabs[i].filter;
                let text = if field == 0 {
                    &mut f.date_from
                } else {
                    &mut f.date_to
                };
                let invalid =
                    !text.trim().is_empty() && timestamp::parse_bound(text, end).is_none();
                let mut input = style::input(text).desired_width(150.0).hint_text(hint);
                if invalid {
                    input = input.text_color(ui.visuals().error_fg_color);
                }
                changed |= ui.add(input).on_hover_text(t("dates.format_tip")).changed();
            }
            // Shortcuts: last N minutes up to the last date of the log (or up
            // to now, depending on Preferences).
            let last = if self.settings.dates_from_now {
                Some(timestamp::now_local())
            } else {
                self.tabs[i].last_timestamp()
            };
            let shortcuts = self.date_shortcuts();
            let mut pick: Option<Option<i64>> = None;
            egui::ComboBox::from_id_salt("date_quick")
                .selected_text(t("dates.quick"))
                .show_ui(ui, |ui| {
                    for mins in shortcuts {
                        let label = tf("dates.last_n", &[&timestamp::short_duration(mins)]);
                        if ui
                            .add_enabled(last.is_some(), egui::Button::new(label).frame(false))
                            .on_hover_text(t("tip.date_shortcut"))
                            .clicked()
                        {
                            pick = Some(Some(mins as i64));
                        }
                    }
                    if ui
                        .button(t("dates.clear"))
                        .on_hover_text(t("tip.date_clear"))
                        .clicked()
                    {
                        pick = Some(None);
                    }
                })
                .response
                .on_hover_text(t("dates.quick_tip"));
            if let Some(choice) = pick {
                let f = &mut self.tabs[i].filter;
                match choice.zip(last) {
                    Some((mins, last)) => {
                        f.date_from = timestamp::format(last - mins * 60_000);
                        f.date_to.clear();
                    }
                    None => {
                        f.date_from.clear();
                        f.date_to.clear();
                    }
                }
                changed = true;
            }
            if changed {
                self.tabs[i].mark_filter_changed();
            }
        });
    }
}
