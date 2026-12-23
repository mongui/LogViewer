//! Preferences modal. Changes are applied and saved right away.

use std::path::{Path, PathBuf};

use super::modal::{modal_title, movable_modal};
use super::{LogViewerApp, bookmark_colors, icons, style};
use crate::config::settings::{self, Settings};
use crate::i18n::{self, t, tf};
use crate::log::{gz, store, timestamp};
use crate::platform::{self, alert, assoc, instance};

/// Preferences groups, in list order (General first).
pub(super) const PREFS_PAGES: [&str; 11] = [
    "prefs.general",
    "prefs.grid",
    "prefs.reading",
    "prefs.search",
    "prefs.bookmarks",
    "prefs.histogram",
    "prefs.minimap",
    "prefs.dates",
    "prefs.live",
    "prefs.export",
    "prefs.gz",
];

/// State of the Preferences modal.
#[derive(Default)]
pub(super) struct PrefsState {
    pub(super) open: bool,
    /// Last message shown in the modal.
    status: String,
    /// Group shown (index in `PREFS_PAGES`).
    pub(super) page: usize,
    /// Space used by the copies of the .gz files (measured when the modal is
    /// opened and after cleaning, not every frame).
    gz_usage: u64,
}

/// Bytes as "12.3 MB".
fn format_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// Title of a Preferences group.
fn section(ui: &mut egui::Ui, title: &str) {
    ui.label(egui::RichText::new(title).strong());
    ui.add_space(2.0);
}

/// Two-column grid of label + control used by the groups.
fn grid(id: &str) -> egui::Grid {
    egui::Grid::new(id).num_columns(2).spacing([12.0, 8.0])
}

impl LogViewerApp {
    /// Opens the Preferences modal, always on the General group.
    pub(super) fn open_preferences(&mut self) {
        self.prefs.open = true;
        self.prefs.page = 0;
        self.prefs.status.clear();
        self.prefs.gz_usage = gz::temp_usage(&self.gz_root());
    }

    pub(super) fn prefs_modal_ui(&mut self, ctx: &egui::Context) {
        if !self.prefs.open {
            return;
        }
        let before = self.settings.clone();
        let font_range = self.font_range();
        let gz_root = self.gz_root();
        let mut close = false;
        let mut clean_now = false;
        let mut pick_dir = false;
        let m = movable_modal("prefs_modal").show(ctx, |ui| {
            ui.set_width(720.0);
            modal_title(ui, icons::with(icons::SETTINGS, &t("prefs.title")));
            ui.separator();
            // Fixed height: the modal doesn't change size when changing group.
            let height = (ctx.content_rect().height() * 0.65).clamp(240.0, 520.0);
            // Fixed height area: the vertical separator takes the available
            // height, and without a limit it made the modal grow every frame.
            let size = egui::vec2(ui.available_width(), height);
            ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Min), |ui| {
                ui.set_height(height);
                // Left: the groups.
                ui.vertical(|ui| {
                    ui.set_width(170.0);
                    for (k, key) in PREFS_PAGES.iter().enumerate() {
                        if ui.selectable_label(self.prefs.page == k, t(key)).clicked() {
                            self.prefs.page = k;
                        }
                    }
                });
                ui.separator();
                // Right: the chosen group.
                ui.vertical(|ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("prefs_page", self.prefs.page))
                        .min_scrolled_height(height)
                        .max_height(height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let s = &mut self.settings;
                            match self.prefs.page {
                                1 => grid_page(ui, s, font_range),
                                2 => reading_page(ui, s),
                                3 => search_page(ui, s),
                                4 => self.bookmarks_page(ui),
                                5 => histogram_page(ui, s),
                                6 => minimap_page(ui, s),
                                7 => dates_page(ui, s),
                                8 => live_page(ui, s),
                                9 => export_page(ui, s),
                                10 => {
                                    (clean_now, pick_dir) =
                                        gz_page(ui, s, &gz_root, self.prefs.gz_usage)
                                }
                                _ => general_page(ui, s, &mut self.prefs.status),
                            }
                        });
                });
            });
            ui.separator();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                if ui
                    .button(t("common.close"))
                    .on_hover_text(t("tip.close"))
                    .clicked()
                {
                    close = true;
                }
            });
        });
        if pick_dir && let Some(dir) = rfd::FileDialog::new().pick_folder() {
            self.settings.gz_temp_dir = Some(dir.to_string_lossy().to_string());
            self.prefs.gz_usage = gz::temp_usage(&self.gz_root());
        }
        if clean_now {
            // Copies open in some tab are kept.
            let keep: Vec<PathBuf> = self
                .tabs
                .iter()
                .filter_map(|t| t.current_file.clone())
                .collect();
            let freed = gz::clean_temp(&self.gz_root(), &keep);
            self.prefs.gz_usage = gz::temp_usage(&self.gz_root());
            self.prefs.status = tf("prefs.gz_cleaned", &[&format_mb(freed)]);
        }
        if self.settings != before {
            self.on_settings_changed(ctx, &before);
        }
        if close || m.should_close() {
            self.prefs.open = false;
        }
    }

    /// Effects of the Preferences changes, and saving.
    fn on_settings_changed(&mut self, ctx: &egui::Context, before: &Settings) {
        let s = &self.settings;
        if s.language != before.language {
            i18n::set_language(&s.language);
        }
        if s.theme != before.theme {
            self.apply_theme(ctx);
        }
        if s.always_on_top != before.always_on_top {
            self.apply_always_on_top(ctx);
        }
        if s.bg_read_mb != before.bg_read_mb {
            let bg = self.bg_read_bytes();
            for tab in &mut self.tabs {
                tab.bg_read_bytes = bg;
            }
        }
        if s.gz_temp_dir != before.gz_temp_dir {
            self.prefs.gz_usage = gz::temp_usage(&self.gz_root());
        }
        if s.max_record_lines != before.max_record_lines {
            store::set_max_record_lines(s.max_record_lines);
        }
        if s.search_history_max != before.search_history_max {
            let max = self.settings.search_history_max.max(1);
            self.settings.search_history.truncate(max);
        }
        if self.settings.single_instance != before.single_instance {
            self.instance = if self.settings.single_instance {
                instance::Server::start(self.instance_tx.clone(), ctx.clone())
            } else {
                None
            };
        }
        settings::save_settings(&self.settings);
    }

    fn bookmarks_page(&mut self, ui: &mut egui::Ui) {
        section(ui, &t("prefs.bookmarks"));
        ui.horizontal(|ui| {
            ui.label(t("prefs.bookmark_colors"));
            for c in &mut self.settings.bookmark_colors {
                ui.color_edit_button_srgb(c)
                    .on_hover_text(t("tip.bookmark_color_edit"));
            }
            if ui
                .button(t("prefs.reset_colors"))
                .on_hover_text(t("tip.reset_bookmark_colors"))
                .clicked()
            {
                self.settings.bookmark_colors = settings::default_bookmark_colors();
            }
        });
        ui.horizontal(|ui| {
            ui.label(t("prefs.bookmark_default"));
            for (k, color) in bookmark_colors(&self.settings).iter().enumerate() {
                let mut b = egui::Button::new("")
                    .fill(*color)
                    .min_size(egui::vec2(18.0, 18.0));
                if self.settings.bookmark_default as usize == k {
                    b = b.stroke(egui::Stroke::new(2.0, ui.visuals().strong_text_color()));
                }
                if ui.add(b).on_hover_text(t("tip.bookmark_default")).clicked() {
                    self.settings.bookmark_default = k as u8;
                }
            }
        });
        ui.horizontal(|ui| {
            if ui
                .button(t("prefs.bookmarks_clear_missing"))
                .on_hover_text(t("tip.bookmarks_clear_missing"))
                .clicked()
            {
                self.settings
                    .bookmarks
                    .retain(|path, _| Path::new(path).is_file());
            }
            if ui
                .button(t("prefs.bookmarks_clear_all"))
                .on_hover_text(t("tip.bookmarks_clear_all"))
                .clicked()
            {
                self.settings.bookmarks.clear();
                for tab in &mut self.tabs {
                    tab.bookmarks.clear();
                }
            }
        });
    }
}

fn general_page(ui: &mut egui::Ui, s: &mut Settings, status: &mut String) {
    section(ui, &t("prefs.general"));
    grid("prefs_general").show(ui, |ui| {
        ui.label(icons::with(icons::LANGUAGE, &t("top.language")));
        let name = i18n::LANGUAGES
            .iter()
            .find(|(c, _, _)| *c == s.language)
            .map(|(_, n, _)| *n)
            .unwrap_or("?");
        egui::ComboBox::from_id_salt("language_combo")
            .selected_text(name)
            .show_ui(ui, |ui| {
                for (code, lang_name, _) in i18n::LANGUAGES {
                    if ui
                        .selectable_label(s.language == *code, *lang_name)
                        .clicked()
                    {
                        s.language = code.to_string();
                    }
                }
            })
            .response
            .on_hover_text(t("tip.language"));
        ui.end_row();

        ui.label(t("prefs.theme"));
        let themes = [
            ("system", t("prefs.theme_system")),
            ("light", t("prefs.theme_light")),
            ("dark", t("prefs.theme_dark")),
        ];
        let current = themes
            .iter()
            .find(|(k, _)| *k == s.theme)
            .map(|(_, n)| n.clone())
            .unwrap_or_default();
        egui::ComboBox::from_id_salt("theme_combo")
            .selected_text(current)
            .show_ui(ui, |ui| {
                for (k, n) in &themes {
                    if ui.selectable_label(s.theme == *k, n).clicked() {
                        s.theme = k.to_string();
                    }
                }
            })
            .response
            .on_hover_text(t("tip.theme"));
        ui.end_row();
    });
    style::toggle_label(ui, &mut s.restore_tabs, t("prefs.restore_tabs"))
        .on_hover_text(t("tip.restore_tabs"));
    // Wayland doesn't let apps keep their window on top.
    if !platform::is_wayland() {
        style::toggle_label(ui, &mut s.always_on_top, t("prefs.always_on_top"))
            .on_hover_text(t("tip.always_on_top"));
    }
    style::toggle_label(ui, &mut s.allow_duplicate_tabs, t("prefs.allow_duplicates"))
        .on_hover_text(t("prefs.allow_duplicates_tip"));
    style::toggle_label(ui, &mut s.single_instance, t("prefs.single_instance"))
        .on_hover_text(t("prefs.single_instance_tip"));
    ui.label(t("prefs.npp_path"));
    ui.horizontal(|ui| {
        let browse_w = 90.0;
        let hint = if cfg!(windows) {
            r"C:\Program Files\Notepad++\notepad++.exe"
        } else {
            "/usr/bin/gedit"
        };
        ui.add(
            style::input(&mut s.notepadpp_path)
                .desired_width(ui.available_width() - browse_w)
                .hint_text(hint),
        )
        .on_hover_text(t("tip.npp_path"));
        if ui
            .button(t("prefs.browse"))
            .on_hover_text(t("tip.npp_browse"))
            .clicked()
            && let Some(p) = rfd::FileDialog::new().pick_file()
        {
            s.notepadpp_path = p.to_string_lossy().to_string();
        }
    });
    ui.horizontal(|ui| {
        ui.label(t("prefs.npp_args"));
        ui.add(style::input(&mut s.editor_args).desired_width(220.0))
            .on_hover_text(t("tip.npp_args"));
    });
    let npp = s.notepadpp_path.trim();
    if !npp.is_empty() && !Path::new(npp).is_file() {
        ui.colored_label(ui.visuals().warn_fg_color, t("prefs.npp_missing"));
    }
    if ui
        .button(t("prefs.default_app"))
        .on_hover_text(t(if cfg!(windows) {
            "tip.default_app"
        } else {
            "tip.default_app_linux"
        }))
        .clicked()
    {
        *status = match assoc::make_default_for_log() {
            Ok(()) if cfg!(windows) => t("prefs.default_app_hint"),
            Ok(()) => t("prefs.default_app_done"),
            Err(e) => tf("prefs.default_app_error", &[&e]),
        };
    }
    if !status.is_empty() {
        ui.add(egui::Label::new(status.as_str()).wrap());
    }
}

fn grid_page(ui: &mut egui::Ui, s: &mut Settings, (lo, hi): (f32, f32)) {
    section(ui, &t("prefs.grid"));
    grid("prefs_grid").show(ui, |ui| {
        ui.label(t("prefs.font_size"));
        ui.add(egui::Slider::new(&mut s.grid_font_size, lo..=hi).step_by(0.5))
            .on_hover_text(t("tip.font_size"));
        ui.end_row();
        ui.label(t("prefs.font_range"));
        ui.horizontal(|ui| {
            ui.add(
                egui::DragValue::new(&mut s.font_min)
                    .range(4.0..=72.0)
                    .speed(0.5),
            )
            .on_hover_text(t("tip.font_min"));
            ui.label("–");
            ui.add(
                egui::DragValue::new(&mut s.font_max)
                    .range(4.0..=72.0)
                    .speed(0.5),
            )
            .on_hover_text(t("tip.font_max"));
        });
        ui.end_row();
        ui.label(t("prefs.max_cell_lines"))
            .on_hover_text(t("prefs.max_cell_lines_tip"));
        ui.add(egui::DragValue::new(&mut s.max_cell_lines).range(10..=5000))
            .on_hover_text(t("tip.max_cell_lines"));
        ui.end_row();
        ui.label(t("prefs.max_cell_chars"))
            .on_hover_text(t("prefs.max_cell_chars_tip"));
        ui.add(egui::DragValue::new(&mut s.max_cell_chars).range(0..=100_000))
            .on_hover_text(t("tip.max_cell_chars"));
        ui.end_row();
        ui.label(t("prefs.max_record_lines"))
            .on_hover_text(t("prefs.max_record_lines_tip"));
        ui.add(egui::DragValue::new(&mut s.max_record_lines).range(50..=20_000))
            .on_hover_text(t("tip.max_record_lines"));
        ui.end_row();
        ui.label(t("prefs.font"));
        style::toggle_label(ui, &mut s.grid_monospace, t("prefs.monospace"))
            .on_hover_text(t("tip.monospace"));
        ui.end_row();
        let c = &mut s.level_colors;
        for (label, color) in [
            ("ERROR", &mut c.error),
            ("WARN", &mut c.warn),
            ("INFO", &mut c.info),
            ("DEBUG", &mut c.debug),
        ] {
            ui.label(tf("prefs.level_color", &[&label]));
            ui.color_edit_button_srgb(color)
                .on_hover_text(t("tip.level_color"));
            ui.end_row();
        }
    });
    style::toggle_label(ui, &mut s.autofit_on_open, t("prefs.autofit_on_open"))
        .on_hover_text(t("tip.autofit_on_open"));
    style::toggle_label(ui, &mut s.wheel_zoom, t("prefs.wheel_zoom"))
        .on_hover_text(t("tip.wheel_zoom"));
    style::toggle_label(ui, &mut s.wrap_last_col, t("prefs.wrap_last_col"))
        .on_hover_text(t("tip.wrap_last_col"));
    style::toggle_label(ui, &mut s.animated_scroll, t("prefs.animated_scroll"))
        .on_hover_text(t("tip.animated_scroll"));
    if ui
        .button(t("prefs.reset_colors"))
        .on_hover_text(t("tip.reset_level_colors"))
        .clicked()
    {
        s.level_colors = Default::default();
    }
}

fn minimap_page(ui: &mut egui::Ui, s: &mut Settings) {
    section(ui, &t("prefs.minimap"));
    style::toggle_label(ui, &mut s.show_minimap, t("prefs.show_minimap"))
        .on_hover_text(t("tip.show_minimap"));
    ui.add_enabled_ui(s.show_minimap, |ui| {
        grid("prefs_minimap").show(ui, |ui| {
            ui.label(t("prefs.minimap_width"));
            ui.add(
                egui::DragValue::new(&mut s.minimap_width)
                    .range(30.0..=200.0)
                    .suffix(" px"),
            )
            .on_hover_text(t("tip.minimap_width"));
            ui.end_row();
            ui.label(t("prefs.minimap_frame"));
            let modes = [
                t("prefs.minimap_frame_always"),
                t("prefs.minimap_frame_hover"),
                t("prefs.minimap_frame_never"),
            ];
            let m = &mut s.minimap_frame;
            egui::ComboBox::from_id_salt("minimap_frame")
                .selected_text(modes.get(*m as usize).cloned().unwrap_or_default())
                .show_ui(ui, |ui| {
                    for (k, label) in modes.iter().enumerate() {
                        ui.selectable_value(m, k as u8, label);
                    }
                })
                .response
                .on_hover_text(t("tip.minimap_frame"));
            ui.end_row();
            ui.label(t("prefs.minimap_frame_color"));
            ui.color_edit_button_srgb(&mut s.minimap_frame_color)
                .on_hover_text(t("tip.minimap_frame_color"));
            ui.end_row();
            ui.label(t("prefs.minimap_selected_color"));
            ui.color_edit_button_srgb(&mut s.minimap_selected_color)
                .on_hover_text(t("tip.minimap_selected_color"));
            ui.end_row();
        });
        style::toggle_label(ui, &mut s.minimap_bookmarks, t("prefs.minimap_bookmarks"))
            .on_hover_text(t("tip.minimap_bookmarks"));
    });
}

fn reading_page(ui: &mut egui::Ui, s: &mut Settings) {
    section(ui, &t("prefs.reading"));
    style::toggle_label(ui, &mut s.follow_on_open, t("prefs.follow_on_open"))
        .on_hover_text(t("tip.follow_on_open"));
    grid("prefs_reading").show(ui, |ui| {
        ui.label(t("prefs.poll_ms"));
        ui.add(
            egui::DragValue::new(&mut s.poll_ms)
                .range(100..=10_000)
                .speed(10)
                .suffix(" ms"),
        )
        .on_hover_text(t("tip.poll_ms"));
        ui.end_row();
        ui.label(t("prefs.bg_read_mb"))
            .on_hover_text(t("prefs.bg_read_mb_tip"));
        ui.add(
            egui::DragValue::new(&mut s.bg_read_mb)
                .range(1..=1024)
                .suffix(" MB"),
        )
        .on_hover_text(t("tip.bg_read_mb"));
        ui.end_row();
    });
}

fn search_page(ui: &mut egui::Ui, s: &mut Settings) {
    section(ui, &t("prefs.search"));
    style::toggle_label(
        ui,
        &mut s.search_only_default,
        t("prefs.search_only_default"),
    )
    .on_hover_text(t("tip.search_only_default"));
    grid("prefs_search").show(ui, |ui| {
        ui.label(t("prefs.search_highlight"));
        ui.color_edit_button_srgb(&mut s.search_highlight)
            .on_hover_text(t("tip.search_highlight"));
        ui.end_row();
        ui.label(t("prefs.search_history_max"));
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut s.search_history_max).range(1..=200))
                .on_hover_text(t("tip.search_history_max"));
            if ui
                .add_enabled(
                    !s.search_history.is_empty(),
                    egui::Button::new(t("prefs.clear_history")),
                )
                .on_hover_text(t("tip.clear_history"))
                .clicked()
            {
                s.search_history.clear();
            }
        });
        ui.end_row();
        ui.label(t("prefs.f4_levels"))
            .on_hover_text(t("prefs.f4_levels_tip"));
        ui.add(style::input(&mut s.f4_levels).desired_width(220.0))
            .on_hover_text(t("tip.f4_levels"));
        ui.end_row();
    });
}

fn histogram_page(ui: &mut egui::Ui, s: &mut Settings) {
    section(ui, &t("prefs.histogram"));
    grid("prefs_histogram").show(ui, |ui| {
        ui.label(t("prefs.histogram_height"));
        ui.add(
            egui::DragValue::new(&mut s.histogram_height)
                .range(16.0..=400.0)
                .suffix(" px"),
        )
        .on_hover_text(t("tip.histogram_height"));
        ui.end_row();
        ui.label(t("prefs.histogram_bucket"));
        let current = match s.histogram_bucket_min {
            0 => t("prefs.auto"),
            m => timestamp::short_duration(m),
        };
        egui::ComboBox::from_id_salt("histogram_bucket")
            .selected_text(current)
            .show_ui(ui, |ui| {
                let b = &mut s.histogram_bucket_min;
                ui.selectable_value(b, 0, t("prefs.auto"));
                for m in [1, 5, 15, 30, 60, 180, 360, 720, 1440] {
                    ui.selectable_value(b, m, timestamp::short_duration(m));
                }
            })
            .response
            .on_hover_text(t("tip.histogram_bucket"));
        ui.end_row();
    });
}

fn dates_page(ui: &mut egui::Ui, s: &mut Settings) {
    section(ui, &t("prefs.dates"));
    style::toggle_label(ui, &mut s.dates_from_now, t("prefs.dates_from_now"))
        .on_hover_text(t("prefs.dates_from_now_tip"));
    style::toggle_label(ui, &mut s.date_keep_undated, t("prefs.date_keep_undated"))
        .on_hover_text(t("tip.date_keep_undated"));
    ui.horizontal(|ui| {
        ui.label(t("prefs.date_shortcuts"))
            .on_hover_text(t("prefs.date_shortcuts_tip"));
        ui.add(style::input(&mut s.date_shortcuts).desired_width(160.0))
            .on_hover_text(t("tip.date_shortcuts"));
    });
}

fn live_page(ui: &mut egui::Ui, s: &mut Settings) {
    section(ui, &t("prefs.live"));
    ui.horizontal(|ui| {
        style::toggle_label(ui, &mut s.alert_sound, t("prefs.alert_sound"))
            .on_hover_text(t("tip.alert_sound"));
        let kind = &mut s.alert_sound_kind;
        let name = alert::SOUNDS
            .get(*kind as usize)
            .map_or(String::new(), |(key, _, _)| t(key));
        egui::ComboBox::from_id_salt("alert_sound_kind")
            .selected_text(name)
            .show_ui(ui, |ui| {
                for (k, (key, _, _)) in alert::SOUNDS.iter().enumerate() {
                    ui.selectable_value(kind, k as u8, t(key));
                }
            })
            .response
            .on_hover_text(t("tip.alert_sound_kind"));
        if ui
            .button(t("prefs.alert_test"))
            .on_hover_text(t("tip.alert_test"))
            .clicked()
        {
            alert::notify(ui.ctx(), Some(*kind), false);
        }
    });
    style::toggle_label(ui, &mut s.alert_flash, t("prefs.alert_flash"))
        .on_hover_text(t("tip.alert_flash"));
    style::toggle_label(ui, &mut s.show_activity_dot, t("prefs.show_activity_dot"))
        .on_hover_text(t("tip.show_activity_dot"));
    ui.horizontal(|ui| {
        style::toggle_label(ui, &mut s.show_rate, t("prefs.show_rate"))
            .on_hover_text(t("tip.show_rate"));
        ui.add(
            egui::DragValue::new(&mut s.rate_window_secs)
                .range(1..=600)
                .suffix(" s"),
        )
        .on_hover_text(t("prefs.rate_window_tip"));
    });
    ui.horizontal(|ui| {
        ui.label(t("prefs.rotated_mode"));
        let modes = [
            t("prefs.rotated_ask"),
            t("prefs.rotated_always"),
            t("prefs.rotated_never"),
        ];
        let m = &mut s.rotated_mode;
        egui::ComboBox::from_id_salt("rotated_mode")
            .selected_text(modes.get(*m as usize).cloned().unwrap_or_default())
            .show_ui(ui, |ui| {
                for (k, label) in modes.iter().enumerate() {
                    ui.selectable_value(m, k as u8, label);
                }
            })
            .response
            .on_hover_text(t("tip.rotated_mode"));
    });
}

fn export_page(ui: &mut egui::Ui, s: &mut Settings) {
    section(ui, &t("prefs.export"));
    grid("prefs_export").show(ui, |ui| {
        ui.label(t("prefs.csv_separator"));
        let seps = [
            (",", t("prefs.sep_comma")),
            (";", t("prefs.sep_semicolon")),
            ("\t", t("prefs.sep_tab")),
        ];
        let current = seps
            .iter()
            .find(|(v, _)| *v == s.csv_separator)
            .map(|(_, n)| n.clone())
            .unwrap_or_default();
        egui::ComboBox::from_id_salt("csv_separator")
            .selected_text(current)
            .show_ui(ui, |ui| {
                for (v, n) in &seps {
                    ui.selectable_value(&mut s.csv_separator, v.to_string(), n);
                }
            })
            .response
            .on_hover_text(t("tip.csv_separator"));
        ui.end_row();
        ui.label(t("prefs.export_suffix"));
        ui.add(
            style::input(&mut s.export_suffix)
                .desired_width(160.0)
                .hint_text(t("export.suffix")),
        )
        .on_hover_text(t("tip.export_suffix"));
        ui.end_row();
    });
    style::toggle_label(ui, &mut s.export_crlf, t("prefs.export_crlf"))
        .on_hover_text(t("tip.export_crlf"));
}

/// Returns (clean now, choose folder): both are done outside the modal.
fn gz_page(ui: &mut egui::Ui, s: &mut Settings, root: &Path, usage: u64) -> (bool, bool) {
    let (mut clean, mut pick) = (false, false);
    section(ui, &t("prefs.gz"));
    ui.horizontal(|ui| {
        ui.label(t("prefs.gz_dir"));
        ui.monospace(root.display().to_string());
    });
    ui.horizontal(|ui| {
        if ui
            .button(t("prefs.gz_change"))
            .on_hover_text(t("tip.gz_change"))
            .clicked()
        {
            pick = true;
        }
        if ui
            .add_enabled(
                s.gz_temp_dir.is_some(),
                egui::Button::new(t("prefs.gz_default")),
            )
            .on_hover_text(t("tip.gz_default"))
            .clicked()
        {
            s.gz_temp_dir = None;
        }
    });
    ui.horizontal(|ui| {
        ui.label(tf("prefs.gz_usage", &[&format_mb(usage)]));
        if ui
            .button(t("prefs.gz_clean"))
            .on_hover_text(t("tip.gz_clean"))
            .clicked()
        {
            clean = true;
        }
    });
    style::toggle_label(ui, &mut s.gz_clean_on_exit, t("prefs.gz_clean_on_exit"))
        .on_hover_text(t("tip.gz_clean_on_exit"));
    (clean, pick)
}
