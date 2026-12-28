//! Text fields with padding, a visible border and the standard context menu.

use crate::compat;
use egui::{Response, RichText, Ui, text::LayoutJob};

use crate::icons;
use crate::strings::strings;
use crate::theme::{self, FIELD_MARGIN, LINE_HEIGHT};
use crate::widgets::with_icon;

/// Kind of [`text_field`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// One line of text.
    SingleLine,
    /// One line, shown as dots. The context menu cannot cut or copy it.
    Password,
    /// Several lines; the value is the visible height in rows (it scrolls past that).
    MultiLine(usize),
}

/// Editable text field with padding, a border (accent-coloured when focused) and a context
/// menu with Undo, Cut, Copy, Paste, Delete and Select all.
///
/// `width` is the outer width, padding included; `f32::INFINITY` takes all the available
/// width. The field never grows wider than the available space.
///
/// ```
/// # use rust_ui::egui;
/// # egui::__run_test_ui(|ui| {
/// use rust_ui::{text_field, FieldKind};
/// let mut name = String::new();
/// text_field(ui, &mut name, FieldKind::SingleLine, "Your name", f32::INFINITY);
/// # });
/// ```
pub fn text_field(
    ui: &mut Ui,
    text: &mut String,
    kind: FieldKind,
    hint: &str,
    width: f32,
) -> Response {
    // Not the auto id itself: single-line fields allocate their space with it (see below).
    let id = ui.next_auto_id().with("rust_ui::text_field");
    let padding = FIELD_MARGIN.sum();
    // egui's desired width is the inner width (without the margin).
    let inner_width = (width.min(ui.available_width()) - padding.x).max(0.0);
    let mut edit = match kind {
        FieldKind::MultiLine(rows) => egui::TextEdit::multiline(text).desired_rows(rows),
        FieldKind::SingleLine | FieldKind::Password => egui::TextEdit::singleline(text),
    }
    // Without it a long text (or password) makes the field wider than the available space.
    .clip_text(true)
    .id(id)
    .hint_text(hint)
    .desired_width(inner_width)
    .min_size(egui::vec2(inner_width + padding.x, 0.0))
    .password(kind == FieldKind::Password);
    edit = compat::text_edit_margin(edit, FIELD_MARGIN);

    #[cfg(egui_ge_0_32)]
    let mut layouter = |ui: &Ui, s: &dyn egui::TextBuffer, wrap_width: f32| {
        multi_line_galley(ui, s.as_str(), wrap_width)
    };
    #[cfg(not(egui_ge_0_32))]
    let mut layouter = |ui: &Ui, s: &str, wrap_width: f32| multi_line_galley(ui, s, wrap_width);
    if matches!(kind, FieldKind::MultiLine(_)) {
        edit = edit.layouter(&mut layouter);
    }

    // The border is painted below.
    let output = theme::without_idle_outline(ui, |ui| {
        if matches!(kind, FieldKind::MultiLine(_)) {
            edit.show(ui)
        } else {
            // egui allocates extra space to the right of a single-line field whose text is longer
            // than the field (to scroll to the cursor), and that widens the parent beyond its
            // container. Show the field in a child `Ui` the parent does not grow with, and
            // reserve exactly the field size here.
            let font = egui::TextStyle::Body.resolve(ui.style());
            let size = egui::vec2(inner_width, compat::row_height(ui, &font)) + padding;
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            let layout = egui::Layout::top_down(egui::Align::Min);
            compat::child_ui(ui, rect, layout, false, |child| edit.show(child))
        }
    });
    let response = compat::text_edit_response(output);
    let frame = compat::text_edit_frame(response.rect, inner_width, FIELD_MARGIN);
    let border = theme::input_border(ui, &response);
    compat::rect_stroke(
        ui.painter(),
        frame,
        compat::widget_radius(&ui.visuals().widgets.inactive),
        border,
    );
    context_menu(&response, id, text, kind == FieldKind::Password);
    response
}

/// Lays out multi-line field text with the [`LINE_HEIGHT`] line spacing.
fn multi_line_galley(ui: &Ui, s: &str, wrap_width: f32) -> std::sync::Arc<egui::Galley> {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut job = LayoutJob::simple(s.to_owned(), font, ui.visuals().text_color(), wrap_width);
    for section in &mut job.sections {
        section.format.line_height = Some(LINE_HEIGHT);
    }
    compat::layout_job(ui, job)
}

/// Read-only field: same frame and padding as [`text_field`], text in a weaker colour. The
/// text can be selected and copied (Ctrl+C or the context menu) but not edited. Long texts
/// are truncated with an ellipsis.
pub fn read_only_field(ui: &mut Ui, text: &str, width: f32) -> Response {
    // Size fixed up front so it never asks for more than the available width.
    let width = width.min(ui.available_width()).max(0.0).floor();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let height =
        (compat::row_height(ui, &font) + FIELD_MARGIN.sum().y).max(ui.spacing().interact_size.y);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let visuals = ui.visuals().clone();
    compat::rect(
        ui.painter(),
        rect,
        compat::widget_radius(&visuals.widgets.inactive),
        visuals.extreme_bg_color,
        visuals.widgets.noninteractive.bg_stroke,
    );
    let inner = egui::Rect::from_min_max(
        rect.min + FIELD_MARGIN.left_top(),
        rect.max - FIELD_MARGIN.right_bottom(),
    );
    // Left-aligned and vertically centred, as in an editable field.
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let label = compat::child_ui(ui, inner, layout, true, |ui| {
        let label = egui::Label::new(RichText::new(text).color(visuals.weak_text_color()));
        ui.add(compat::truncate(compat::selectable_label(label)))
    });
    let texts = strings(ui.ctx());
    compat::context_menu(&label, |ui| {
        crate::menu_style(ui);
        if menu_item(ui, icons::CONTENT_COPY, texts.copy, "Ctrl+C", true) {
            ui.ctx().copy_text(text.to_owned());
        }
    });
    response
}

// ---------------------------------------------------------------- Context menu

/// Selected character range of the text edit `id`, as (start, end) with start <= end.
fn selection(ctx: &egui::Context, id: egui::Id) -> Option<(usize, usize)> {
    let range = compat::char_range(&egui::TextEdit::load_state(ctx, id)?)?;
    let (a, b) = (
        compat::cursor_index(range.primary),
        compat::cursor_index(range.secondary),
    );
    Some((a.min(b), a.max(b)))
}

/// Byte offset of the character at `char_index` (the length of `s` past the end).
fn byte_offset(s: &str, char_index: usize) -> usize {
    s.char_indices().nth(char_index).map_or(s.len(), |(i, _)| i)
}

/// Moves the cursor (or selection) of the text edit `id` and gives it the focus.
fn set_cursor(ctx: &egui::Context, id: egui::Id, from: usize, to: usize) {
    if let Some(mut state) = egui::TextEdit::load_state(ctx, id) {
        let range = egui::text::CCursorRange::two(
            egui::text::CCursor::new(from),
            egui::text::CCursor::new(to),
        );
        compat::set_char_range(&mut state, Some(range));
        state.store(ctx, id);
    }
    ctx.memory_mut(|m| m.request_focus(id));
}

/// Menu entry with an icon and a shortcut hint. Returns `true` (and closes the menu) when
/// clicked.
fn menu_item(ui: &mut Ui, icon: &str, text: &str, shortcut: &str, enabled: bool) -> bool {
    let button = egui::Button::new(with_icon(icon, text))
        .shortcut_text(shortcut)
        .min_size(egui::vec2(220.0, 0.0));
    let clicked = ui.add_enabled(enabled, button).clicked();
    if clicked {
        compat::close_menu(ui);
    }
    clicked
}

fn context_menu(response: &Response, id: egui::Id, text: &mut String, password: bool) {
    let ctx = response.ctx.clone();
    let texts = strings(&ctx);
    compat::context_menu(response, |ui| {
        crate::menu_style(ui);
        let char_count = text.chars().count();
        let (a, b) = selection(&ctx, id).map_or((char_count, char_count), |(a, b)| {
            (a.min(char_count), b.min(char_count))
        });
        let (byte_a, byte_b) = (byte_offset(text, a), byte_offset(text, b));
        let has_selection = a != b;
        let can_copy = has_selection && !password;

        if menu_item(ui, icons::UNDO, texts.undo, "Ctrl+Z", true) {
            if let Some(mut state) = egui::TextEdit::load_state(&ctx, id) {
                let current = (compat::char_range(&state).unwrap_or_default(), text.clone());
                if let Some((cursor, previous)) = state.undoer().undo(&current).cloned() {
                    *text = previous;
                    compat::set_char_range(&mut state, Some(cursor));
                    state.store(&ctx, id);
                }
            }
        }
        ui.separator();
        if menu_item(ui, icons::CONTENT_CUT, texts.cut, "Ctrl+X", can_copy) {
            ctx.copy_text(text[byte_a..byte_b].to_owned());
            text.replace_range(byte_a..byte_b, "");
            set_cursor(&ctx, id, a, a);
        }
        if menu_item(ui, icons::CONTENT_COPY, texts.copy, "Ctrl+C", can_copy) {
            ctx.copy_text(text[byte_a..byte_b].to_owned());
        }
        if menu_item(ui, icons::CONTENT_PASTE, texts.paste, "Ctrl+V", true) {
            // egui cannot read the clipboard on demand, only through paste events.
            if let Ok(pasted) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                text.replace_range(byte_a..byte_b, &pasted);
                let end = a + pasted.chars().count();
                set_cursor(&ctx, id, end, end);
            }
        }
        if menu_item(
            ui,
            icons::BACKSPACE,
            texts.delete,
            texts.delete_key,
            has_selection,
        ) {
            text.replace_range(byte_a..byte_b, "");
            set_cursor(&ctx, id, a, a);
        }
        ui.separator();
        if menu_item(
            ui,
            icons::SELECT_ALL,
            texts.select_all,
            "Ctrl+A",
            !text.is_empty(),
        ) {
            set_cursor(&ctx, id, 0, char_count);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_offset_handles_multibyte_characters() {
        let s = "añb€";
        assert_eq!(byte_offset(s, 0), 0);
        assert_eq!(byte_offset(s, 2), 3);
        assert_eq!(byte_offset(s, 3), 4);
        assert_eq!(byte_offset(s, 4), s.len());
        assert_eq!(byte_offset(s, 99), s.len());
    }

    #[test]
    fn fields_never_exceed_the_available_width() {
        crate::test_ui(|ui| {
            let area = egui::Rect::from_min_size(ui.min_rect().min, egui::vec2(300.0, 600.0));
            let layout = *ui.layout();
            compat::child_ui(ui, area, layout, true, |ui| {
                assert_eq!(ui.available_width(), 300.0);
                let mut s = "a".repeat(500);
                for kind in [
                    FieldKind::SingleLine,
                    FieldKind::Password,
                    FieldKind::MultiLine(3),
                ] {
                    let r = text_field(ui, &mut s, kind, "", f32::INFINITY);
                    let outer = r.rect.width();
                    assert!(outer <= 300.5, "{kind:?} is {outer} px wide");
                }
                let r = read_only_field(ui, &s, f32::INFINITY);
                assert!(r.rect.width() <= 300.0);
                // A width smaller than the padding must not panic.
                text_field(ui, &mut s, FieldKind::SingleLine, "", 5.0);
            });
        });
    }
}
