//! Modal dialogs that can be moved by dragging their title, and the common
//! confirmation modal.

use crate::i18n::t;

/// Modal that is moved by dragging its title (see `modal_title`).
/// `egui::Modal` doesn't work: its area includes the dimmed background (the
/// whole window) and its content captures the drags. Here the background is
/// painted apart and the dialog is an area that blocks the rest of the UI
/// (egui's modal layer). It appears centered; if moved, it reopens where it
/// was left (while the app stays open).
pub(super) fn movable_modal(id: &str) -> MovableModal {
    MovableModal {
        id: egui::Id::new(id),
    }
}

/// Title of a movable modal: the strip of its row, from side to side of the
/// modal, is the bar used to drag the window.
pub(super) fn modal_title(ui: &mut egui::Ui, text: impl Into<egui::RichText>) {
    let label = ui.label(text.into().heading());
    // Width of the modal: the one of the previous frame (this frame's isn't
    // known yet); in the first one, only the text's.
    let layer = ui.layer_id();
    let x_range = ui
        .ctx()
        .memory(|m| m.area_rect(layer.id))
        .map_or(label.rect.x_range(), |r| r.x_range());
    let bar = egui::Rect::from_x_y_ranges(x_range, label.rect.y_range());
    let resp = ui.interact(bar, layer.id.with("modal_title_bar"), egui::Sense::drag());
    if resp.dragged() {
        let delta = resp.drag_delta();
        if delta != egui::Vec2::ZERO {
            let key = modal_pos_key(ui.layer_id().id);
            let screen = ui.ctx().content_rect();
            ui.ctx().data_mut(|d| {
                let pos = d.get_temp::<egui::Pos2>(key).unwrap_or(screen.center());
                d.insert_temp(key, screen.clamp(pos + delta));
            });
        }
    }
}

/// Where the center of a moved modal is stored.
fn modal_pos_key(id: egui::Id) -> egui::Id {
    id.with("modal_pos")
}

pub(super) struct MovableModal {
    id: egui::Id,
}

/// Response of `MovableModal::show` (like `egui::ModalResponse`).
pub(super) struct MovableModalResponse {
    close: bool,
}

impl MovableModalResponse {
    /// Click outside the dialog or Esc (if no drop-down is open).
    pub(super) fn should_close(&self) -> bool {
        self.close
    }
}

impl MovableModal {
    pub(super) fn show<T>(
        self,
        ctx: &egui::Context,
        content: impl FnOnce(&mut egui::Ui) -> T,
    ) -> MovableModalResponse {
        let screen = ctx.content_rect();
        let center = ctx
            .data(|d| d.get_temp::<egui::Pos2>(modal_pos_key(self.id)))
            .unwrap_or(screen.center());
        let area = egui::Area::new(self.id)
            .kind(egui::UiKind::Modal)
            .order(egui::Order::Foreground)
            .movable(false)
            .constrain(true)
            .pivot(egui::Align2::CENTER_CENTER)
            .current_pos(center);
        let is_top = ctx.memory_mut(|m| {
            m.set_modal_layer(area.layer());
            m.top_modal_layer() == Some(area.layer())
        });
        // Dimmed background: only painted (the modal layer already blocks
        // what is below).
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            self.id.with("backdrop"),
        ))
        .rect_filled(screen, 0.0, egui::Color32::from_black_alpha(100));
        let any_popup_open = egui::Popup::is_any_open(ctx);
        let resp = area.show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, content).inner
        });
        let clicked_outside = ctx.input(|i| {
            i.pointer.primary_clicked()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|pos| !resp.response.rect.contains(pos))
        });
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        MovableModalResponse {
            close: is_top && !any_popup_open && (clicked_outside || escape),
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

/// Confirmation modal: title, a body and the confirm / Cancel buttons.
pub(super) struct ConfirmModal<'a> {
    pub(super) id: &'a str,
    pub(super) title: String,
    /// Text and tooltip of the confirm button.
    pub(super) confirm: String,
    pub(super) confirm_tip: String,
    /// Maximum width: long texts (paths) wrap instead of widening the modal.
    pub(super) max_width: Option<f32>,
}

impl ConfirmModal<'_> {
    pub(super) fn show(self, ctx: &egui::Context, body: impl FnOnce(&mut egui::Ui)) -> Confirm {
        let (mut confirm, mut cancel) = (false, false);
        let m = movable_modal(self.id).show(ctx, |ui| {
            if let Some(w) = self.max_width {
                ui.set_max_width(w);
            }
            modal_title(ui, self.title);
            body(ui);
            ui.horizontal(|ui| {
                if ui
                    .button(self.confirm)
                    .on_hover_text(self.confirm_tip)
                    .clicked()
                {
                    confirm = true;
                }
                if ui
                    .button(t("common.cancel"))
                    .on_hover_text(t("tip.cancel"))
                    .clicked()
                {
                    cancel = true;
                }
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
