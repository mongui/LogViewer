//! Buttons, choice controls (checkbox, radio, toggle, combo box, tabs) and small
//! indicators (chip, inline message, spinner).

use std::time::Duration;

use egui::{Color32, CursorIcon, Response, RichText, Stroke, Ui, WidgetText};

use crate::compat;

use crate::theme;

/// Joins an icon from [`crate::icons`] and a text with the standard gap:
/// `with_icon(icons::SAVE, "Save")`.
pub fn with_icon(icon: &str, text: &str) -> String {
    format!("{icon}  {text}")
}

// ---------------------------------------------------------------- Buttons

/// Button filled with `fill` and the theme's text for coloured backgrounds, e.g.
/// [`Theme::danger`](theme::Theme::danger) for destructive actions.
pub fn color_button(ui: &mut Ui, text: impl Into<String>, fill: Color32) -> Response {
    let on_color = theme::current(ui.ctx()).on_color;
    let button = egui::Button::new(RichText::new(text).color(on_color)).fill(fill);
    theme::without_idle_outline(ui, |ui| ui.add(button))
}

/// Main action button, filled with the accent colour. Use plain `ui.button` for the rest.
pub fn primary_button(ui: &mut Ui, text: impl Into<String>) -> Response {
    let accent = theme::current(ui.ctx()).accent;
    color_button(ui, text, accent)
}

// ---------------------------------------------------------------- Checkbox and radio

/// Runs `add` with a visible border on the box of checkboxes and the circle of radio buttons:
/// egui draws them borderless, which reads poorly on dark backgrounds. egui paints that
/// border with the widget's `bg_stroke`, so it is set here instead of drawing over the widget
/// (whose box moves between egui versions).
fn with_icon_outline(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> Response) -> Response {
    let theme = theme::current(ui.ctx());
    let accent = theme.accent;
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        let soft = widgets.hovered.fg_stroke.color.gamma_multiply(0.45);
        let idle = theme.control_border.unwrap_or(soft);
        widgets.inactive.bg_stroke = Stroke::new(1.0_f32, idle);
        for w in [&mut widgets.hovered, &mut widgets.active] {
            w.bg_stroke = Stroke::new(1.0_f32, accent);
            w.expansion = 0.0;
        }
        add(ui)
    })
    .inner
}

/// Checkbox with a visible border. Replaces `ui.checkbox`.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, text: impl Into<WidgetText>) -> Response {
    with_icon_outline(ui, |ui| ui.checkbox(checked, text))
}

/// Radio button with a visible border. Sets `*current = value` when clicked.
/// Replaces `ui.radio_value`.
pub fn radio<V: PartialEq>(
    ui: &mut Ui,
    current: &mut V,
    value: V,
    text: impl Into<WidgetText>,
) -> Response {
    with_icon_outline(ui, |ui| ui.radio_value(current, value, text))
}

/// On/off switch. `label` is only used for accessibility and UI automation (it is not drawn):
/// put a visible label next to it.
pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let size = egui::vec2(44.0, 22.0);
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| compat::selected(compat::role::CHECKBOX, ui.is_enabled(), *on, label));
    if ui.is_rect_visible(rect) {
        let t = compat::animate_bool(ui.ctx(), response.id, *on);
        let theme = theme::current(ui.ctx());
        let track = if *on {
            theme.accent
        } else {
            ui.visuals().widgets.inactive.bg_fill
        };
        let radius = rect.height() / 2.0;
        ui.painter().rect_filled(rect, radius, track);
        let x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), t);
        ui.painter()
            .circle_filled(egui::pos2(x, rect.center().y), radius * 0.8, theme.on_color);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

// ---------------------------------------------------------------- Combo box

/// Combo box styled like the buttons, with roomier, left aligned items. Fill it
/// with [`combo_option`] (or any selectable widget).
///
/// `id_salt` must be unique within the parent `Ui`.
///
/// ```
/// # use rust_ui::egui;
/// # egui::__run_test_ui(|ui| {
/// #[derive(PartialEq)]
/// enum Size { Small, Large }
/// let mut size = Size::Small;
/// rust_ui::combo(ui, "size", "Small", |ui| {
///     rust_ui::combo_option(ui, &mut size, Size::Small, "Small");
///     rust_ui::combo_option(ui, &mut size, Size::Large, "Large");
/// });
/// # });
/// ```
pub fn combo<R>(
    ui: &mut Ui,
    id_salt: impl compat::IdSource,
    selected_text: impl Into<WidgetText>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> Response {
    compat::combo_height(compat::combo_box(id_salt), 320.0)
        .selected_text(selected_text)
        .show_ui(ui, |ui| {
            ui.spacing_mut().button_padding = egui::vec2(12.0, 7.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.set_min_width(180.0);
            ui.with_layout(
                egui::Layout::top_down_justified(egui::Align::LEFT),
                add_contents,
            )
            .inner
        })
        .response
}

/// Full-width item of a [`combo`] list: sets `*current = value` when clicked.
pub fn combo_option<V: PartialEq>(
    ui: &mut Ui,
    current: &mut V,
    value: V,
    text: impl Into<WidgetText>,
) -> Response {
    let mut response = ui.selectable_label(*current == value, text);
    if response.clicked() && *current != value {
        *current = value;
        response.mark_changed();
    }
    response
}

// ---------------------------------------------------------------- Tabs

/// Classic tab strip: rounded top corners, a base line, and the selected tab joined to the
/// content below. Returns `true` when the user picked another tab.
pub fn tabs(ui: &mut Ui, selected: &mut usize, titles: &[&str]) -> bool {
    let visuals = ui.visuals().clone();
    let accent = theme::current(ui.ctx()).accent;
    let border = Stroke::new(1.0_f32, visuals.widgets.noninteractive.bg_stroke.color);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let padding = egui::vec2(18.0, 9.0);
    let top_rounding = compat::radius4(7.0, 7.0, 0.0, 0.0);
    let mut changed = false;

    let strip = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let mut selected_rect = None;
        for (i, title) in titles.iter().enumerate() {
            let is_selected = *selected == i;
            let color = if is_selected {
                visuals.strong_text_color()
            } else {
                visuals.weak_text_color()
            };
            let galley = ui
                .painter()
                .layout_no_wrap(title.to_string(), font.clone(), color);
            let (rect, response) =
                ui.allocate_exact_size(galley.size() + padding * 2.0, egui::Sense::click());
            response.widget_info(|| compat::selected(compat::role::TAB, true, is_selected, *title));
            if response.clicked() && !is_selected {
                *selected = i;
                changed = true;
            }
            let painter = ui.painter();
            if is_selected {
                painter.rect_filled(rect, top_rounding, visuals.extreme_bg_color);
                painter.line_segment(
                    [rect.left_bottom(), rect.left_top() + egui::vec2(0.0, 6.0)],
                    border,
                );
                painter.line_segment(
                    [rect.right_bottom(), rect.right_top() + egui::vec2(0.0, 6.0)],
                    border,
                );
                let accent_bar = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), 3.0));
                painter.rect_filled(accent_bar, top_rounding, accent);
                selected_rect = Some(rect);
            } else {
                let fill = if response.hovered() {
                    visuals.widgets.hovered.weak_bg_fill
                } else {
                    visuals.faint_bg_color
                };
                painter.rect_filled(rect, top_rounding, fill);
            }
            painter.galley(rect.min + padding, galley, color);
        }
        selected_rect
    });

    // Base line, interrupted under the selected tab.
    let y = strip.response.rect.bottom();
    let (left, right) = (ui.min_rect().left(), ui.max_rect().right());
    match strip.inner {
        Some(r) => {
            ui.painter().hline(left..=r.left(), y, border);
            ui.painter().hline(r.right()..=right, y, border);
        }
        None => {
            ui.painter().hline(left..=right, y, border);
        }
    }
    ui.add_space(6.0);
    changed
}

// ---------------------------------------------------------------- Indicators

/// Small pill with a solid background and contrasting text (status, tag…). Readable on selected
/// table rows too.
pub fn chip(ui: &mut Ui, text: &str, fill: Color32) -> Response {
    let on_color = theme::current(ui.ctx()).on_color;
    // Drawn by hand: a `Frame` would stretch to the height of a table cell.
    let font = egui::TextStyle::Small.resolve(ui.style());
    let galley = WidgetText::from(RichText::new(text).strong().color(on_color)).into_galley(
        ui,
        Some(compat::no_wrap()),
        f32::INFINITY,
        font,
    );
    let padding = egui::vec2(8.0, 2.0);
    let size = galley.size() + 2.0 * padding;
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, compat::radius(rect.height() / 2.0), fill);
        ui.painter().galley(rect.min + padding, galley, on_color);
    }
    response.widget_info(|| compat::labeled(compat::role::LABEL, true, text));
    response
}

/// Full-width inline message with an icon and a tinted, bordered background.
pub fn message(ui: &mut Ui, icon: &str, text: &str, color: Color32) -> Response {
    let frame = compat::frame()
        .fill(color.gamma_multiply(0.15))
        .stroke(Stroke::new(1.0_f32, color));
    compat::frame_radius(frame, compat::radius(6.0))
        .inner_margin(compat::margin_same(10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(with_icon(icon, text)).color(color));
        })
        .response
}

/// Repaint interval of [`spinner`]: 30 frames per second.
const SPINNER_FRAME: Duration = Duration::from_millis(33);

/// Loading indicator. Unlike `ui.spinner()`, which repaints the whole window as fast as
/// possible, it repaints at 30 fps and only while it is visible. Show it only while
/// something is actually loading.
pub fn spinner(ui: &mut Ui) -> Response {
    let side = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    // Painted by hand: declare it so tests can wait for it (`wait type=ProgressIndicator exists=no`).
    response.widget_info(|| egui::WidgetInfo::new(compat::role::PROGRESS));
    if ui.is_rect_visible(rect) {
        ui.ctx().request_repaint_after(SPINNER_FRAME);
        let t = ui.input(|i| i.time);
        let radius = rect.height() / 2.0 - 4.0;
        let start = t * std::f64::consts::TAU;
        // The arc grows and shrinks between ~36° and 240°.
        let sweep = 240f64.to_radians() * ((t * 1.3).sin() * 0.5 + 0.5).max(0.15);
        const SEGMENTS: usize = 24;
        let points = (0..=SEGMENTS)
            .map(|i| {
                let a = (start + sweep * i as f64 / SEGMENTS as f64) as f32;
                rect.center() + radius * egui::vec2(a.cos(), a.sin())
            })
            .collect();
        let stroke = Stroke::new(3.0_f32, theme::current(ui.ctx()).accent);
        ui.painter().add(egui::Shape::line(points, stroke));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_icon_uses_two_spaces() {
        assert_eq!(with_icon("X", "Save"), "X  Save");
    }

    #[test]
    fn widgets_render_without_panicking() {
        crate::test_ui(|ui| {
            let (mut on, mut tab, mut choice) = (false, 0usize, 1);
            primary_button(ui, "Ok");
            color_button(ui, "Delete", theme::DANGER);
            checkbox(ui, &mut on, "Check");
            radio(ui, &mut choice, 2, "Two");
            toggle(ui, &mut on, "Toggle");
            combo(ui, "c", "One", |ui| combo_option(ui, &mut choice, 1, "One"));
            assert!(!tabs(ui, &mut tab, &["A", "B"]));
            chip(ui, "Done", theme::SUCCESS);
            message(ui, crate::icons::INFO, "Hello", theme::INFO);
            spinner(ui);
        });
    }
}
