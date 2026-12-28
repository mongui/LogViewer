//! Dialogs drawn inside the app window, separate native windows, and keeping the main window
//! on screen.

use egui::{Color32, RichText, Ui};

use crate::compat;

use crate::icons;
use crate::strings::strings;
use crate::theme::system_theme;

/// Darkens the whole window and swallows its clicks (backdrop of modal dialogs).
fn backdrop(ctx: &egui::Context, id: egui::Id, order: egui::Order) {
    egui::Area::new(id.with("rust_ui::backdrop"))
        .order(order)
        .fixed_pos(egui::Pos2::ZERO)
        .show(ctx, |ui| {
            let screen = compat::screen_rect(ctx);
            ui.allocate_rect(screen, egui::Sense::click_and_drag());
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_black_alpha(120));
        });
}

// ---------------------------------------------------------------- Dialog

/// Window drawn inside the app window, with its own title bar (title and close button). It
/// is moved by dragging the title bar.
///
/// A modal dialog darkens and blocks the rest of the window and closes with Esc.
///
/// ```
/// # use rust_ui::egui;
/// # egui::__run_test_ctx(|ctx| {
/// # let mut open = true;
/// rust_ui::Dialog::new("confirm", "Delete the file?")
///     .modal(true)
///     .width(380.0)
///     .show(ctx, &mut open, |ui| {
///         ui.label("This cannot be undone.");
///         rust_ui::dialog_footer(ui, |ui| {
///             let delete = rust_ui::color_button(ui, "Delete", rust_ui::theme::DANGER).clicked();
///             ui.button("Cancel").clicked() || delete // true closes the dialog
///         })
///     });
/// # });
/// ```
#[derive(Clone, Debug)]
#[must_use = "call `show` to display the dialog"]
pub struct Dialog {
    id: egui::Id,
    title: String,
    modal: bool,
    width: f32,
}

impl Dialog {
    /// A non-modal dialog, 360 points wide. `id_salt` must be unique among the app's dialogs.
    pub fn new(id_salt: impl compat::IdSource, title: impl Into<String>) -> Self {
        Self {
            id: compat::id(id_salt),
            title: title.into(),
            modal: false,
            width: 360.0,
        }
    }

    /// Modal: darkens and blocks the rest of the window; Esc closes it.
    pub fn modal(mut self, modal: bool) -> Self {
        self.modal = modal;
        self
    }

    /// Width of the contents, in points.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Shows the dialog while `*open` is `true`. `add_contents` returns `true` to close it;
    /// the close button and, if modal, Esc close it too. Either way `*open` becomes `false`.
    pub fn show(
        self,
        ctx: &egui::Context,
        open: &mut bool,
        add_contents: impl FnOnce(&mut Ui) -> bool,
    ) {
        if !*open {
            return;
        }
        let mut close = false;
        if self.modal {
            backdrop(ctx, self.id, egui::Order::Middle);
            close |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
        }

        let style = compat::style(ctx);
        let (radius_nw, radius_ne) = compat::top_radius(compat::window_radius(&style.visuals));
        let close_tooltip = strings(ctx).close;
        let order = if self.modal {
            egui::Order::Foreground
        } else {
            egui::Order::Middle
        };
        // The title and the outline, as the other bars if the theme gives them a background: a
        // light outline around a coloured title looks like a white edge.
        let bar = crate::theme::current(ctx).bar;
        let mut frame = egui::Frame::window(&style).inner_margin(compat::margin_same(0.0));
        if let Some(bar) = bar {
            frame.stroke.color = bar.fill;
        }
        let outline = frame.stroke.width;
        let window = egui::Window::new(&self.title)
            .id(self.id)
            .title_bar(false)
            .resizable(false)
            .collapsible(false);
        compat::window_order(window, order)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(compat::screen_rect(ctx).center())
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(self.width);
                ui.spacing_mut().item_spacing.y = 0.0;
                let fill = bar.map_or(ui.visuals().faint_bg_color, |bar| bar.fill);
                let title_bar = compat::frame().fill(fill);
                // Clipped at the outer edge of the outline: the contents are clipped before it
                // (`with_clip_rect` can only make it smaller).
                let mut painter = ui.painter().clone();
                painter.set_clip_rect(ui.clip_rect().expand(outline));
                let behind = painter.add(egui::Shape::Noop);
                let title = compat::frame_radius(
                    title_bar,
                    compat::radius4(radius_nw, radius_ne, 0.0, 0.0),
                )
                .inner_margin(compat::margin(16.0, 8.0, 6.0, 6.0))
                .show(ui, |ui| {
                    crate::theme::bar_style(ui);
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        // Not selectable, so dragging the title moves the window.
                        ui.add(compat::unselectable_label(egui::Label::new(
                            RichText::new(&self.title).strong().size(15.0),
                        )));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().button_padding = egui::vec2(6.0, 4.0);
                            let button = egui::Button::new(RichText::new(icons::CLOSE).size(18.0))
                                .frame(false);
                            let response = ui.add(button).on_hover_text(close_tooltip);
                            // Icon-only button: declare a text for screen readers and
                            // UI tests (`click Close`).
                            response.widget_info(|| {
                                compat::labeled(compat::role::BUTTON, true, close_tooltip)
                            });
                            close |= response.clicked();
                        });
                    });
                });
                if bar.is_some() {
                    // Up to the outer edge of the outline: otherwise the background of the
                    // window shows between them when the scale isn't an integer.
                    let mut rect = title.response.rect.expand(outline);
                    rect.max.y -= outline;
                    let corners =
                        compat::radius4(radius_nw + outline, radius_ne + outline, 0.0, 0.0);
                    painter.set(behind, egui::Shape::rect_filled(rect, corners, fill));
                } else {
                    ui.separator();
                }
                compat::frame()
                    .inner_margin(compat::margin_same(16.0))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;
                        ui.set_width(ui.available_width());
                        close |= add_contents(ui);
                    });
            });
        if close {
            *open = false;
        }
    }
}

// ---------------------------------------------------------------- Native window

/// Separate native window (an egui viewport). It can leave the main window or go to another
/// monitor, and its title bar follows the light/dark mode of [`crate::apply`].
///
/// It opens centred over the main window. A modal one stays on top and darkens and blocks
/// the main window while open; Esc closes it.
///
/// Rendered as an *immediate* viewport, so `add_contents` may borrow the app state. On
/// back-ends without multiple windows egui shows it embedded instead.
#[derive(Clone, Debug)]
#[must_use = "call `show` to display the window"]
pub struct NativeWindow {
    id_salt: String,
    title: String,
    modal: bool,
    size: egui::Vec2,
}

/// What a [`NativeWindow`] remembers between frames.
#[derive(Clone, Copy)]
struct NativeWindowState {
    /// Pass of the parent window in which it was last shown.
    last_pass: u64,
    /// Light/dark mode last sent to its title bar.
    dark: bool,
}

impl NativeWindow {
    /// A non-modal window with an inner size of 400×200 points. `id_salt` must be unique
    /// among the app's native windows.
    pub fn new(id_salt: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id_salt: id_salt.into(),
            title: title.into(),
            modal: false,
            size: egui::vec2(400.0, 200.0),
        }
    }

    /// Modal: always on top, blocks the main window; Esc closes it.
    pub fn modal(mut self, modal: bool) -> Self {
        self.modal = modal;
        self
    }

    /// Inner size, in points.
    pub fn size(mut self, size: egui::Vec2) -> Self {
        self.size = size;
        self
    }

    /// Shows the window while `*open` is `true`. `add_contents` returns `true` to close it;
    /// the window's own close button and, if modal, Esc close it too. Either way `*open`
    /// becomes `false`. Call it from the main window's `update`.
    pub fn show(
        self,
        ctx: &egui::Context,
        open: &mut bool,
        add_contents: impl FnOnce(&mut Ui) -> bool,
    ) {
        if !*open {
            return;
        }
        let viewport = egui::ViewportId::from_hash_of(&self.id_salt);
        let state_id = compat::id("rust_ui::native_window").with(viewport);
        let pass = compat::pass_nr(ctx);
        let dark = compat::style(ctx).visuals.dark_mode;
        let previous = ctx.data(|d| d.get_temp::<NativeWindowState>(state_id));
        // Not shown in the previous pass: the native window is being (re)created.
        let opening = previous.is_none_or(|s| s.last_pass + 1 < pass);
        let send_theme = opening || previous.is_some_and(|s| s.dark != dark);
        ctx.data_mut(|d| {
            d.insert_temp(
                state_id,
                NativeWindowState {
                    last_pass: pass,
                    dark,
                },
            )
        });

        if self.modal {
            backdrop(ctx, compat::id(&self.id_salt), egui::Order::Foreground);
        }

        let mut builder = egui::ViewportBuilder::default()
            .with_title(&self.title)
            .with_inner_size(self.size)
            .with_resizable(false)
            .with_minimize_button(false)
            .with_maximize_button(false);
        if self.modal {
            builder = builder.with_always_on_top();
        }
        // Centred over the main window. Only on opening: afterwards the user may move it.
        if opening {
            if let Some(parent) = ctx.input(|i| i.viewport().outer_rect) {
                builder = builder.with_position(parent.center() - self.size / 2.0);
            }
        }

        let mut close = false;
        let mut add_contents = Some(add_contents);
        let frame =
            egui::Frame::central_panel(&compat::style(ctx)).inner_margin(compat::margin_same(16.0));
        compat::show_viewport(ctx, viewport, builder, frame, |ui| {
            let ctx = ui.ctx().clone();
            if send_theme {
                ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(system_theme(dark)));
                crate::title_bar::set_colors(crate::theme::current(&ctx).bar);
            }
            if let Some(f) = add_contents.take() {
                close |= f(ui);
            }
            close |= ctx.input(|i| {
                i.viewport().close_requested() || (self.modal && i.key_pressed(egui::Key::Escape))
            });
        });
        if close {
            *open = false;
        }
    }
}

// ---------------------------------------------------------------- Main window

/// Keeps the main window on screen. Call it at the start of every `update`: in the first
/// frame with monitor information it shrinks the window if it does not fit (leaving room for
/// the task bar) and centres it if any part is off screen. Later frames do nothing.
///
/// egui does not report the monitor's position, so it assumes the window is on a monitor
/// whose top-left corner is the desktop origin (the primary monitor).
pub fn fit_to_screen(ctx: &egui::Context) {
    let done_id = compat::id("rust_ui::fit_to_screen");
    if ctx.data(|d| d.get_temp::<bool>(done_id)).unwrap_or(false) {
        return;
    }
    let (monitor, outer, inner) = ctx.input(|i| {
        let v = i.viewport();
        (v.monitor_size, v.outer_rect, v.inner_rect)
    });
    let (Some(monitor), Some(outer), Some(inner)) = (monitor, outer, inner) else {
        return; // no information yet: try again next frame
    };
    ctx.data_mut(|d| d.insert_temp(done_id, true));

    const TASK_BAR: f32 = 40.0;
    let usable = monitor - egui::vec2(40.0, 2.0 * TASK_BAR);
    let decorations = outer.size() - inner.size();
    let new_outer = outer.size().min(usable);
    if new_outer != outer.size() {
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(new_outer - decorations));
    }
    let off_screen = outer.left() < 0.0
        || outer.top() < 0.0
        || outer.left() + new_outer.x > monitor.x
        || outer.top() + new_outer.y > monitor.y - TASK_BAR;
    if off_screen || new_outer != outer.size() {
        let position =
            ((monitor - egui::vec2(0.0, TASK_BAR) - new_outer) / 2.0).max(egui::Vec2::ZERO);
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(position.to_pos2()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_closes_from_its_contents() {
        let ctx = egui::Context::default();
        let mut open = true;
        crate::compat::run(&ctx, Default::default(), |ctx| {
            Dialog::new("d", "Title")
                .modal(true)
                .show(ctx, &mut open, |_| true);
        });
        assert!(!open);
    }

    #[test]
    fn fit_to_screen_waits_for_monitor_information() {
        let ctx = egui::Context::default();
        crate::compat::run(&ctx, Default::default(), fit_to_screen);
        assert_eq!(
            ctx.data(|d| d.get_temp::<bool>(compat::id("rust_ui::fit_to_screen"))),
            None
        );
    }
}
