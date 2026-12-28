//! Modal dialogs (the ones of rust-ui) and the common confirmation modal.

use super::style;
use crate::i18n::t;

/// Modal dialog with a title bar, `width` points wide. It is moved by
/// dragging its title and, while the app stays open, reopens where it was
/// left.
pub(super) fn modal(id: &str, title: impl Into<String>, width: f32) -> Modal<'_> {
    Modal {
        id,
        title: title.into(),
        width,
    }
}

pub(super) struct Modal<'a> {
    id: &'a str,
    title: String,
    width: f32,
}

/// Response of `Modal::show`.
pub(super) struct ModalResponse {
    button: bool,
    dismissed: bool,
}

impl ModalResponse {
    /// The ✕ of the title, a click outside the dialog or Esc (the last two,
    /// only if no drop-down is open).
    pub(super) fn should_close(&self) -> bool {
        self.button || self.dismissed
    }

    /// Only the ✕ of the title.
    pub(super) fn close_clicked(&self) -> bool {
        self.button
    }
}

impl Modal<'_> {
    pub(super) fn show(
        self,
        ctx: &egui::Context,
        content: impl FnOnce(&mut egui::Ui),
    ) -> ModalResponse {
        let id = egui::Id::new(self.id);
        // egui's modal layer: also keeps the keyboard focus inside the dialog
        // and tells which one is on top.
        let layer = egui::LayerId::new(egui::Order::Foreground, id);
        let is_top = ctx.memory_mut(|m| {
            m.set_modal_layer(layer);
            m.top_modal_layer() == Some(layer)
        });
        // `Dialog` closes with Esc even if a drop-down is open: Esc is decided
        // here, and its `open` is only used for the ✕.
        let any_popup_open = egui::Popup::is_any_open(ctx);
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut open = true;
        rust_ui::Dialog::new(self.id, self.title)
            .modal(true)
            .width(self.width)
            .show(ctx, &mut open, |ui| {
                content(ui);
                false
            });
        let rect = ctx.memory(|m| m.area_rect(id));
        let clicked_outside = ctx.input(|i| {
            i.pointer.primary_clicked()
                && i.pointer
                    .interact_pos()
                    .zip(rect)
                    .is_some_and(|(pos, rect)| !rect.contains(pos))
        });
        ModalResponse {
            button: !open && !escape,
            dismissed: is_top && !any_popup_open && (clicked_outside || escape),
        }
    }
}

/// Answer of a confirmation modal in a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Confirm {
    Yes,
    No,
    Pending,
}

/// Confirmation of a destructive action: title, a body and the confirm (in
/// red) / Cancel buttons.
pub(super) struct ConfirmModal<'a> {
    pub(super) id: &'a str,
    pub(super) title: String,
    /// Text and tooltip of the confirm button.
    pub(super) confirm: String,
    pub(super) confirm_tip: String,
    /// Width: long texts (paths) wrap instead of widening the modal.
    pub(super) width: f32,
}

impl ConfirmModal<'_> {
    pub(super) fn show(self, ctx: &egui::Context, body: impl FnOnce(&mut egui::Ui)) -> Confirm {
        let (mut confirm, mut cancel) = (false, false);
        let m = modal(self.id, self.title, self.width).show(ctx, |ui| {
            body(ui);
            rust_ui::dialog_footer(ui, |ui| {
                confirm = rust_ui::color_button(ui, self.confirm, style::theme(ui).danger)
                    .on_hover_text(self.confirm_tip)
                    .clicked();
                cancel = cancel_button(ui);
            });
        });
        if confirm {
            Confirm::Yes
        } else if cancel || m.should_close() {
            Confirm::No
        } else {
            Confirm::Pending
        }
    }
}

/// Cancel button of a modal. `true` if clicked.
pub(super) fn cancel_button(ui: &mut egui::Ui) -> bool {
    ui.button(t("common.cancel"))
        .on_hover_text(t("tip.cancel"))
        .clicked()
}
