//! Actions on the active tab's file: export the visible rows, open it in
//! Notepad++, and the confirmations to delete a line or empty the file.

use super::LogViewerApp;
use super::icons;
use super::modal::{Confirm, ConfirmModal};
use crate::i18n::{t, tf};

impl LogViewerApp {
    /// Saves to a .log file (chosen in the dialog) the rows visible with the
    /// current filter of the active tab.
    pub(super) fn export_filtered(&mut self) {
        let tab = self.active_tab();
        let Some(src) = &tab.current_file else {
            return;
        };
        let stem = src
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut dialog = rfd::FileDialog::new()
            .add_filter(t("dlg.logs"), &["log", "txt"])
            .set_file_name(format!("{stem}_{}.log", self.export_suffix()));
        if let Some(dir) = src.parent() {
            dialog = dialog.set_directory(dir);
        }
        let Some(dest) = dialog.save_file() else {
            return;
        };
        // Don't overwrite the log itself (or one of its open copies).
        if self
            .tabs
            .iter()
            .any(|t| t.current_file.as_deref() == Some(dest.as_path()))
        {
            self.active_tab_mut().status = t("export.same_file");
            return;
        }
        let tab = self.active_tab_mut();
        tab.status = match tab.export_visible(&dest) {
            Ok(n) => tf("export.done", &[&n, &dest.display()]),
            Err(e) => tf("export.error", &[&dest.display(), &e]),
        };
    }

    /// Opens the log of the active tab in the external editor (Notepad++ or
    /// any other, see `Settings::editor_args`) at the line where row `row`
    /// (store index) starts.
    pub(super) fn open_in_notepadpp(&mut self, row: usize) {
        let exe = self.settings.notepadpp_path.trim().to_string();
        let args = self.settings.editor_args.clone();
        let tab = self.active_tab_mut();
        let (Some(file), Some(line)) = (
            tab.current_file.clone(),
            tab.store.row(row).map(|r| r.line() + 1),
        ) else {
            return;
        };
        // Rotated series: the first lines come from the rotated files, not
        // from the log.
        if line <= tab.prefix_lines {
            tab.status = t("status.line_in_rotated");
            return;
        }
        let line = line - tab.prefix_lines;
        let file = file.to_string_lossy();
        // Split first, then substitute: a path with spaces stays one argument.
        let res = std::process::Command::new(&exe)
            .args(args.split_whitespace().map(|a| {
                a.replace("{line}", &line.to_string())
                    .replace("{file}", &file)
            }))
            .spawn();
        tab.status = match res {
            Ok(_) => tf("status.npp_opened", &[&line]),
            Err(e) => tf("status.npp_error", &[&exe, &e]),
        };
    }

    /// Confirmation before deleting a line from the file (grid menu).
    pub(super) fn confirm_delete_line_ui(&mut self, ctx: &egui::Context) {
        let Some((uid, row)) = self.confirm_delete_line else {
            return;
        };
        let Some(idx) = self.tab_index(uid) else {
            self.confirm_delete_line = None;
            return;
        };
        let (Some(path), Some((line, line_no))) = (
            self.tabs[idx].current_file.clone(),
            self.tabs[idx]
                .store
                .row(row)
                .map(|r| (r.raw().to_string(), r.line() + 1)),
        ) else {
            self.confirm_delete_line = None;
            return;
        };
        // Preview of the line, cut if it is very long.
        let preview: String = if line.chars().count() > 300 {
            format!("{}…", line.chars().take(300).collect::<String>())
        } else {
            line
        };
        let answer = ConfirmModal {
            id: "confirm_delete_line_modal",
            title: t("del.title"),
            confirm: icons::with(icons::DELETE, &t("del.confirm")),
            confirm_tip: t("tip.delete_line_confirm"),
            width: 540.0,
        }
        .show(ctx, |ui| {
            ui.add(egui::Label::new(tf("del.question", &[&line_no, &path.display()])).wrap());
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(egui::RichText::new(preview).monospace()).wrap());
            });
        });
        match answer {
            Confirm::Yes => {
                self.confirm_delete_line = None;
                self.tabs[idx].delete_line(row);
            }
            Confirm::No => self.confirm_delete_line = None,
            Confirm::Pending => {}
        }
    }

    /// Confirmation before emptying the file of a tab.
    pub(super) fn confirm_truncate_ui(&mut self, ctx: &egui::Context) {
        let Some(uid) = self.confirm_truncate else {
            return;
        };
        let Some(idx) = self.tab_index(uid) else {
            self.confirm_truncate = None;
            return;
        };
        let Some(path) = self.tabs[idx].current_file.clone() else {
            self.confirm_truncate = None;
            return;
        };
        let answer = ConfirmModal {
            id: "confirm_truncate_modal",
            title: t("clear.title"),
            confirm: icons::with(icons::CLEAR_LOG, &t("clear.confirm")),
            confirm_tip: t("tip.clear_log_confirm"),
            // Long paths wrap into several lines instead of widening the
            // window.
            width: 480.0,
        }
        .show(ctx, |ui| {
            ui.add(egui::Label::new(tf("clear.question", &[&path.display()])).wrap());
        });
        match answer {
            Confirm::Yes => {
                self.confirm_truncate = None;
                self.tabs[idx].truncate_file();
            }
            Confirm::No => self.confirm_truncate = None,
            Confirm::Pending => {}
        }
    }
}
