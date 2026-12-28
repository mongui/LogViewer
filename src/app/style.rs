//! UI style: the rust-ui theme plus the few widgets this app needs on top of
//! it (inputs, combos that wrap, switches with their text).

use egui::{Color32, Stroke};
use rust_ui::FieldKind;
use rust_ui::Theme;

/// Height of buttons, combos and single-line text fields (34 in rust-ui).
const CONTROL_HEIGHT: f32 = 28.0;

/// The theme in use, to read its colors.
pub fn theme(ui: &egui::Ui) -> Theme {
    rust_ui::theme::current(ui.ctx())
}

/// Applies a rust-ui theme (`true` = dark, `false` = light), with lower
/// controls.
pub fn apply(ctx: &egui::Context, theme: impl Into<Theme>) {
    rust_ui::apply(ctx, theme);
    ctx.all_styles_mut(|s| {
        s.spacing.button_padding.y = 4.0;
        s.spacing.interact_size.y = CONTROL_HEIGHT;
    });
}

/// Color from an RGB triple stored in the settings.
pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Square icon button as tall as the controls, without frame or background
/// unless hovered. Its size is fixed: otherwise it changed width when the
/// frame appeared and moved what was on its right.
pub fn flat_icon_button(ui: &mut egui::Ui, icon: &str) -> egui::Response {
    let h = ui.spacing().interact_size.y;
    ui.scope(|ui| {
        ui.spacing_mut().button_padding.x = 0.0;
        ui.add(
            egui::Button::new(super::icons::alone(ui, icon))
                .min_size(egui::vec2(h, h))
                .frame_when_inactive(false),
        )
    })
    .inner
}

/// Button with an icon and the arrow that tells whether what it shows is open.
/// Both are centered by what is drawn of them.
pub fn icon_arrow_button(ui: &mut egui::Ui, icon: &str, arrow: &str) -> egui::Response {
    let size = egui::vec2(58.0, ui.spacing().interact_size.y);
    let resp = ui.add(egui::Button::new("").min_size(size));
    if ui.is_rect_visible(resp.rect) {
        let color = ui.style().interact(&resp).text_color();
        for (text, dx) in [(icon, -11.0), (arrow, 13.0)] {
            let center = resp.rect.center() + egui::vec2(dx, 0.0);
            let size = egui::TextStyle::Button.resolve(ui.style()).size;
            paint_icon(ui, text, size, color, center);
        }
    }
    resp
}

/// Draws `icon` with its ink centered at `center`.
pub fn paint_icon(ui: &egui::Ui, icon: &str, size: f32, color: Color32, center: egui::Pos2) {
    let (galley, pos) = centered_glyph(ui, icon, size, color, center);
    ui.painter().galley(pos, galley, color);
}

/// How much lower than the middle of a line of text its capital letters are.
pub fn letters_offset(ui: &egui::Ui) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let color = Color32::PLACEHOLDER;
    let line = ui.painter().layout_no_wrap("H".to_owned(), font, color);
    line.mesh_bounds.center().y - line.size().y / 2.0
}

/// `icon` laid out as in a button and where to draw it so that its ink is
/// centered at `center`.
fn centered_glyph(
    ui: &egui::Ui,
    icon: &str,
    size: f32,
    color: Color32,
    center: egui::Pos2,
) -> (std::sync::Arc<egui::Galley>, egui::Pos2) {
    let font = egui::FontId::proportional(size);
    let galley = ui.painter().layout_no_wrap(icon.to_owned(), font, color);
    let pos = center - galley.mesh_bounds.center().to_vec2();
    (galley, pos)
}

/// Moves to the next line of a `horizontal_wrapped` if `width` doesn't fit in
/// the current one: rust-ui widgets shrink to the space left instead.
fn wrap_if_narrow(ui: &mut egui::Ui, width: f32) {
    if ui.layout().main_wrap()
        && ui.available_size_before_wrap().x < width
        && ui.cursor().left() > ui.max_rect().left() + 1.0
    {
        ui.end_row();
    }
}

/// Combo box of rust-ui; in a `horizontal_wrapped` it wraps as a whole.
pub fn combo<R>(
    ui: &mut egui::Ui,
    id: &str,
    selected: impl Into<egui::WidgetText>,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::Response {
    wrap_if_narrow(ui, ui.spacing().combo_width);
    rust_ui::combo(ui, id, selected, contents)
}

/// Button with only an icon that opens a drop-down. It looks like the other
/// buttons, not like the combos: it doesn't show a chosen value. It stays open
/// while its contents are used.
pub fn icon_combo<R>(
    ui: &mut egui::Ui,
    id: &str,
    icon: impl Into<egui::WidgetText>,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::Response {
    egui::ComboBox::from_id_salt(id)
        .selected_text(icon)
        .width(0.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        // Tall enough for the default search history without scrolling.
        .height(480.0)
        .show_ui(ui, contents)
        .response
}

/// Border of text fields, as in rust-ui.
fn field_border(ui: &egui::Ui, resp: &egui::Response) {
    let w = &ui.visuals().widgets;
    let theme = theme(ui);
    let own = theme.control_border;
    let stroke = if resp.has_focus() {
        // Thicker if the border at rest is already strong.
        let width = if own.is_some() { 2.0 } else { 1.0 };
        Stroke::new(width, theme.focus.unwrap_or(theme.accent))
    } else if resp.hovered() {
        let soft = w.hovered.fg_stroke.color.gamma_multiply(0.5);
        Stroke::new(1.0, own.map_or(soft, |_| theme.hovered.border))
    } else {
        Stroke::new(1.0, own.unwrap_or(w.noninteractive.bg_stroke.color))
    };
    ui.painter().rect_stroke(
        resp.rect,
        w.inactive.corner_radius,
        stroke,
        egui::StrokeKind::Inside,
    );
}

/// Text field of rust-ui (border, padding and context menu) as a widget.
#[must_use = "add it with `ui.add`"]
pub struct Input<'a> {
    text: &'a mut String,
    hint: String,
    width: f32,
    kind: FieldKind,
    code: bool,
    invalid: bool,
}

/// Single-line text field.
pub fn input(text: &mut String) -> Input<'_> {
    Input {
        text,
        hint: String::new(),
        width: 280.0,
        kind: FieldKind::SingleLine,
        code: false,
        invalid: false,
    }
}

impl Input<'_> {
    /// Outer width; `f32::INFINITY` takes all the space available.
    pub fn desired_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn hint_text(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    /// Several lines, `rows` of them visible.
    pub fn rows(mut self, rows: usize) -> Self {
        self.kind = FieldKind::MultiLine(rows);
        self
    }

    /// Monospace text (regexes).
    pub fn code(mut self) -> Self {
        self.code = true;
        self
    }

    /// Text in red: what was typed isn't valid.
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }
}

impl egui::Widget for Input<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        if self.width.is_finite() {
            wrap_if_narrow(ui, self.width);
        }
        ui.scope(|ui| {
            if self.code {
                let mono = egui::TextStyle::Monospace.resolve(ui.style());
                ui.style_mut()
                    .text_styles
                    .insert(egui::TextStyle::Body, mono);
            }
            if self.invalid {
                ui.visuals_mut().override_text_color = Some(theme(ui).danger);
            }
            if self.kind == FieldKind::SingleLine {
                single_line(ui, self.text, &self.hint, self.width)
            } else {
                rust_ui::text_field(ui, self.text, self.kind, &self.hint, self.width)
            }
        })
        .inner
    }
}

/// Single-line field with the look of `rust_ui::text_field`, whose height is
/// fixed, but as tall as the buttons.
fn single_line(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) -> egui::Response {
    let id = ui.next_auto_id().with("input");
    let size = egui::vec2(
        width.min(ui.available_width()).max(24.0),
        ui.spacing().interact_size.y,
    );
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    // In a child `Ui`: a text longer than the field would widen the parent.
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    // Its border is painted below, not the outline of the idle controls.
    child.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
    let mut resp = child.add(
        egui::TextEdit::singleline(text)
            .id(id)
            .hint_text(hint)
            .clip_text(true)
            .margin(egui::Margin::symmetric(10, 2))
            .desired_width(size.x - 20.0)
            .min_size(size)
            .vertical_align(egui::Align::Center),
    );
    resp.rect = rect;
    field_border(ui, &resp);
    input_menu(&resp, id, text);
    resp
}

/// Context menu of a text field. egui itself cuts, copies and pastes in the
/// focused field when the window asks for it.
fn input_menu(resp: &egui::Response, id: egui::Id, text: &str) {
    use egui::ViewportCommand::{RequestCopy, RequestCut, RequestPaste};
    use rust_ui::icons::{CONTENT_COPY, CONTENT_CUT, CONTENT_PASTE, SELECT_ALL};
    resp.context_menu(|ui| {
        rust_ui::menu_style(ui);
        let s = rust_ui::strings(ui.ctx());
        let ctx = ui.ctx().clone();
        let selected = egui::TextEdit::load_state(&ctx, id)
            .and_then(|st| st.cursor.char_range())
            .is_some_and(|r| !r.is_empty());
        for (icon, label, command, enabled) in [
            (CONTENT_CUT, s.cut, RequestCut, selected),
            (CONTENT_COPY, s.copy, RequestCopy, selected),
            (CONTENT_PASTE, s.paste, RequestPaste, true),
        ] {
            let button = egui::Button::new(rust_ui::with_icon(icon, label));
            if ui.add_enabled(enabled, button).clicked() {
                ctx.memory_mut(|m| m.request_focus(id));
                ctx.send_viewport_cmd(command);
                ui.close();
            }
        }
        ui.separator();
        let all = egui::Button::new(rust_ui::with_icon(SELECT_ALL, s.select_all));
        if ui.add_enabled(!text.is_empty(), all).clicked() {
            let mut state = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(text.chars().count()),
                )));
            state.store(&ctx, id);
            ctx.memory_mut(|m| m.request_focus(id));
            ui.close();
        }
    });
}

/// Switch of rust-ui with its text on the right: clicking the text toggles it
/// too, and in a `horizontal_wrapped` both move to the next line together.
pub fn toggle_label(
    ui: &mut egui::Ui,
    on: &mut bool,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    let text = text.into();
    let extend = Some(egui::TextWrapMode::Extend);
    let text_w = text
        .clone()
        .into_galley(ui, extend, f32::INFINITY, egui::TextStyle::Body)
        .size()
        .x;
    // 44: width of `rust_ui::toggle`.
    wrap_if_narrow(ui, 44.0 + ui.spacing().item_spacing.x + text_w);
    ui.horizontal(|ui| {
        let mut switch = rust_ui::toggle(ui, on, text.text());
        let label = egui::Label::new(text)
            .extend()
            .selectable(false)
            .sense(egui::Sense::click());
        let label = ui.add(label);
        if label.clicked() {
            *on = !*on;
            switch.mark_changed();
        }
        switch | label
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_inputs_and_combos_have_the_same_height() {
        let ctx = egui::Context::default();
        apply(&ctx, true);
        let mut h = (0.0, 0.0, 0.0);
        let mut text = String::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                ui.horizontal(|ui| {
                    h.0 = ui.button("Button").rect.height();
                    h.1 = ui.add(input(&mut text)).rect.height();
                    h.2 = combo(ui, "c", "Combo", |_| {}).rect.height();
                });
            });
            out.textures_delta.clear();
        }
        assert!((h.0 - h.2).abs() < 0.5, "{h:?}");
        assert!((h.0 - h.1).abs() < 0.5, "{h:?}");
    }

    #[test]
    fn icons_without_text_are_centered() {
        let ctx = egui::Context::default();
        crate::app::icons::install(&ctx);
        let center = egui::pos2(100.0, 50.0);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            use crate::app::icons::{EXPAND_MORE, FILTER, HISTOGRAM, MINIMAP};
            for icon in [HISTOGRAM, FILTER, MINIMAP, EXPAND_MORE] {
                let (galley, pos) = centered_glyph(ui, icon, 14.0, Color32::BLACK, center);
                let ink = galley.mesh_bounds.translate(pos.to_vec2());
                assert!(ink.height() > 3.0, "nothing drawn: {ink:?}");
                assert!((ink.center() - center).length() < 0.1, "{ink:?}");
            }
        });
        out.textures_delta.clear();
    }

    /// Several switches in a narrow `horizontal_wrapped`: they move to the
    /// next line instead of widening the row.
    #[test]
    fn toggles_wrap_instead_of_widening() {
        let ctx = egui::Context::default();
        apply(&ctx, true);
        let mut width = 0.0;
        let mut rows = std::collections::BTreeSet::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                ui.allocate_ui(egui::vec2(200.0, 400.0), |ui| {
                    let r = ui.horizontal_wrapped(|ui| {
                        rows.clear();
                        for name in ["timestamp", "session", "ip", "user", "profile", "logger"] {
                            let mut on = true;
                            let resp = toggle_label(ui, &mut on, name);
                            rows.insert(resp.rect.top() as i32);
                        }
                    });
                    width = r.response.rect.width();
                });
            });
            out.textures_delta.clear();
        }
        assert!(width <= 200.5, "the row gets wider: {width}");
        assert!(rows.len() > 1, "they don't wrap");
    }
}
