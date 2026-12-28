//! Layout helpers: form rows, grids, tables, navigation lists and menu styles.

use egui::{RichText, Ui};

use crate::compat;

/// Width of the label column of [`form_row`].
pub const LABEL_WIDTH: f32 = 120.0;

/// Form row: a fixed-width label on the left and the contents filling the rest of the width.
/// Pass `f32::INFINITY` as the width of the fields inside.
///
/// Prefer it to `egui::Grid` for forms: a grid does not share out the width, so its fields
/// cannot stretch.
///
/// ```
/// # use rust_ui::egui;
/// # egui::__run_test_ui(|ui| {
/// let mut name = String::new();
/// rust_ui::form_row(ui, "Name", |ui| {
///     rust_ui::text_field(ui, &mut name, rust_ui::FieldKind::SingleLine, "", f32::INFINITY);
/// });
/// # });
/// ```
pub fn form_row<R>(ui: &mut Ui, label: &str, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_top(|ui| {
        let height = ui.spacing().interact_size.y;
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(LABEL_WIDTH, height), egui::Sense::hover());
        response.widget_info(|| compat::labeled(compat::role::LABEL, true, label));
        ui.painter().text(
            rect.left_center(),
            egui::Align2::LEFT_CENTER,
            label,
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().text_color(),
        );
        add_contents(ui)
    })
    .inner
}

/// `egui::Grid` with the theme spacing, for label/value pairs that do not need to stretch.
/// For forms with full-width fields use [`form_row`].
pub fn grid(id_salt: impl compat::IdSource, columns: usize) -> egui::Grid {
    egui::Grid::new(id_salt)
        .num_columns(columns)
        .spacing([16.0, 10.0])
}

/// Column of a [`table`]: a header and an initial width in points. A width of `0.0` makes
/// the column take the remaining space; if no column has `0.0`, the last one does.
pub type TableColumn<'a> = (&'a str, f32);

/// Full-width table with a fixed header, striped rows, vertical scrolling, resizable columns
/// and whole-row selection.
///
/// `cell(row, column, ui)` draws each visible cell. `selected` is the highlighted row. Returns
/// the row clicked in this frame, if any. Clicks on the text of a cell select the row too, so
/// that text cannot be selected with the mouse.
///
/// ```
/// # use rust_ui::egui;
/// # egui::__run_test_ui(|ui| {
/// let rows = ["Ann", "Bob"];
/// let mut selected = None;
/// if let Some(row) = rust_ui::table(ui, "people", selected, &[("#", 50.0), ("Name", 0.0)], rows.len(), 300.0,
///     |row, col, ui| { ui.label(if col == 0 { row.to_string() } else { rows[row].to_string() }); })
/// {
///     selected = Some(row);
/// }
/// # });
/// ```
pub fn table(
    ui: &mut Ui,
    id_salt: impl compat::IdSource,
    selected: Option<usize>,
    columns: &[TableColumn],
    row_count: usize,
    max_height: f32,
    mut cell: impl FnMut(usize, usize, &mut Ui),
) -> Option<usize> {
    use egui_extras::{Column, TableBuilder};
    let has_remainder = columns.iter().any(|c| c.1 == 0.0);
    let mut builder = compat::table_id(TableBuilder::new(ui), id_salt)
        .striped(true)
        .resizable(true)
        .max_scroll_height(max_height)
        .sense(egui::Sense::click())
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
    for (i, (_, width)) in columns.iter().enumerate() {
        let last = i + 1 == columns.len();
        builder = builder.column(if *width == 0.0 || (!has_remainder && last) {
            Column::remainder().at_least(80.0)
        } else {
            Column::initial(*width).at_least(40.0)
        });
    }
    let mut clicked = None;
    builder
        .header(30.0, |mut header| {
            for (title, _) in columns {
                header.col(|ui| {
                    ui.label(RichText::new(*title).strong());
                });
            }
        })
        .body(|body| {
            body.rows(34.0, row_count, |mut row| {
                let index = row.index();
                row.set_selected(selected == Some(index));
                for column in 0..columns.len() {
                    row.col(|ui| {
                        // Otherwise a click on the text selects text instead of the row.
                        compat::click_through_labels(ui);
                        cell(index, column, ui);
                    });
                }
                if row.response().clicked() {
                    clicked = Some(index);
                }
            });
        });
    clicked
}

/// Vertical list of full-width, left-aligned selectable items (side navigation). Add
/// `ui.selectable_label` items inside.
pub fn nav_list<R>(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
        ui.spacing_mut().button_padding = egui::vec2(12.0, 9.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        add_contents(ui)
    })
    .inner
}

/// Style for the main menu bar: call it first inside `egui::menu::bar`.
pub fn menu_bar_style(ui: &mut Ui) {
    ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
    ui.spacing_mut().item_spacing.x = 2.0;
}

/// Style for the contents of a drop-down or context menu (padding and minimum width): call
/// it first inside `ui.menu_button(…)` or `response.context_menu(…)`.
pub fn menu_style(ui: &mut Ui) {
    ui.spacing_mut().button_padding = egui::vec2(12.0, 6.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.set_min_width(180.0);
}

/// Row of dialog buttons aligned to the right. Buttons are laid out right to left, so add
/// the main action first. Returns what `add_buttons` returns (typically "close the dialog").
pub fn dialog_footer<R>(ui: &mut Ui, add_buttons: impl FnOnce(&mut Ui) -> R) -> R {
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::right_to_left(egui::Align::Center),
        add_buttons,
    )
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_reports_no_click_without_input() {
        crate::test_ui(|ui| {
            let r = table(
                ui,
                "t",
                Some(1),
                &[("A", 40.0), ("B", 0.0)],
                5,
                200.0,
                |_, _, ui| {
                    ui.label("x");
                },
            );
            assert_eq!(r, None);
            assert_eq!(form_row(ui, "Label", |_| 7), 7);
            assert!(!dialog_footer(ui, |ui| ui.button("Ok").clicked()));
        });
    }

    #[test]
    fn clicking_the_text_of_a_cell_selects_the_row() {
        let ctx = egui::Context::default();
        let mut text = egui::Rect::NOTHING;
        let mut clicked = None;
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 400.0),
                )),
                events,
                ..Default::default()
            };
            compat::run(&ctx, input, |ctx| {
                egui::Area::new(compat::id("area")).show(ctx, |ui| {
                    ui.set_width(400.0);
                    let columns = [("A", 60.0), ("B", 0.0)];
                    let row = table(ui, "t", None, &columns, 5, 300.0, |row, column, ui| {
                        let label = ui.label("Some text");
                        if (row, column) == (2, 1) {
                            text = label.rect;
                        }
                    });
                    clicked = clicked.or(row);
                });
            });
            text.center()
        };
        frame(vec![]);
        frame(vec![]);
        let pos = frame(vec![]);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(vec![egui::Event::PointerMoved(pos)]);
        frame(vec![button(true)]);
        frame(vec![button(false)]);
        frame(vec![]);
        assert_eq!(clicked, Some(2));
    }
}
