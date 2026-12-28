//! Grid cells: how a cell is drawn (truncated multiline text, highlighted
//! search matches) and its context menu.

use crate::app::icons;
use crate::i18n::{t, tf};
use crate::tab::TableFormat;

/// Action requested from the context menu of a grid cell.
pub enum CellAction {
    CopyCell(String),
    CopyLine(String),
    /// Copy the selected lines.
    CopyLines,
    /// Copy the selected lines as a table (visible columns).
    CopyTable(TableFormat),
    /// Delete the line of that row from the file (asks for confirmation).
    DeleteLine(usize),
    /// Open the log in Notepad++ at the line of that row.
    OpenInNotepadpp(usize),
    /// Set (color) or remove (`None`) the bookmark of that row.
    Bookmark(usize, Option<u8>),
}

/// Grid cell: it takes the whole cell space (click and context menu
/// anywhere, not only on the text) and isn't highlighted on hover; only the
/// selected one has a background.
///
/// In tall rows (multiline records) the text goes at the top: the first line
/// at the height it would have in a normal row of height `row_h`.
pub fn grid_cell(
    ui: &mut egui::Ui,
    selected: bool,
    text: impl Into<egui::WidgetText>,
    sense: egui::Sense,
    row_h: f32,
    wrap: bool,
) -> egui::Response {
    let pad = ui.spacing().button_padding.x;
    // Wrapping (last column): the text is split at the cell width. Not in
    // the sizing pass.
    let (mode, width) = if wrap && !ui.is_sizing_pass() {
        (
            egui::TextWrapMode::Wrap,
            (ui.available_width() - 2.0 * pad).max(20.0),
        )
    } else {
        (egui::TextWrapMode::Extend, f32::INFINITY)
    };
    let galley = text
        .into()
        .into_galley(ui, Some(mode), width, egui::TextStyle::Button);
    let text_w = galley.size().x + 2.0 * pad;
    // In the sizing pass (column autosize) only the text counts.
    let w = if ui.is_sizing_pass() {
        text_w
    } else {
        text_w.max(ui.available_width())
    };
    let h = ui.available_height().max(galley.size().y);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), sense);
    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        let color = if selected {
            ui.painter().rect_filled(
                rect,
                rust_ui::theme::WIDGET_ROUNDING,
                visuals.selection.bg_fill,
            );
            visuals.selection.stroke.color
        } else {
            visuals.text_color()
        };
        let top = text_top(ui, &galley, row_h);
        let pos = egui::pos2(rect.left() + pad, rect.top() + top);
        ui.painter().galley(pos, galley, color);
    }
    resp
}

/// Baseline of the first line of a text, from its top.
fn baseline(galley: &egui::Galley) -> Option<f32> {
    let row = galley.rows.first()?;
    Some(row.pos.y + row.glyphs.first()?.pos.y)
}

/// Where the text of a cell starts, from the top of its row. All the cells of
/// a row share the baseline of the grid font (centered in `row_h`), also the
/// line number, whose font has other proportions.
fn text_top(ui: &egui::Ui, galley: &egui::Galley, row_h: f32) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let color = egui::Color32::PLACEHOLDER;
    let grid = ui.painter().layout_no_wrap("0".to_owned(), font, color);
    let top = ((row_h - grid.size().y) / 2.0).max(0.0);
    match (baseline(&grid), baseline(galley)) {
        (Some(grid), Some(own)) => top + grid - own,
        _ => top, // empty cell
    }
}

/// How cells are drawn: maximum lines of a multiline cell (with a profile
/// that doesn't fit, records reach thousands of lines and drawing them
/// entirely froze the grid; copying the cell copies the whole record),
/// maximum characters per line (longer lines are split, only on screen) and
/// the color of the search highlight.
#[derive(Clone, Copy)]
pub struct CellLook {
    pub max_lines: usize,
    /// 0 = no limit.
    pub max_chars: usize,
    pub highlight: egui::Color32,
}

/// Default: 200 lines, no character limit and yellow highlight.
#[cfg(test)]
pub const DEFAULT_LOOK: CellLook = CellLook {
    max_lines: 200,
    max_chars: 0,
    highlight: egui::Color32::from_rgb(255, 225, 0),
};

/// Byte offsets of `text` where a line break is inserted so that no line is
/// longer than `max_chars` characters (0 = no limit). The break goes after
/// the last space or tab of the line piece, or right at the limit if there
/// is none.
pub fn line_breaks(text: &str, max_chars: usize) -> Vec<usize> {
    let mut out = Vec::new();
    if max_chars == 0 || text.len() <= max_chars {
        return out;
    }
    // Characters since the start of the line piece.
    let mut count = 0;
    // Last space of the piece: (byte offset after it, characters up to it).
    let mut last_space: Option<(usize, usize)> = None;
    for (i, c) in text.char_indices() {
        if c == '\n' {
            count = 0;
            last_space = None;
            continue;
        }
        if count == max_chars {
            match last_space {
                Some((at, upto)) => {
                    out.push(at);
                    count -= upto;
                }
                None => {
                    out.push(i);
                    count = 0;
                }
            }
            last_space = None;
        }
        count += 1;
        if c == ' ' || c == '\t' {
            last_space = Some((i + c.len_utf8(), count));
        }
    }
    out
}

/// The part of a cell drawn in the grid (at most `look.max_lines` lines)
/// and how many lines are left out.
fn shown_part(cell: &str, look: CellLook) -> (&str, Option<usize>) {
    // End of the last line shown (position of its line break), if there are
    // more.
    match cell
        .match_indices('\n')
        .nth(look.max_lines.max(1) - 1)
        .map(|(i, _)| i)
    {
        Some(cut) => (&cell[..cut], Some(cell[cut + 1..].lines().count())),
        None => (cell, None),
    }
}

/// Lines a cell takes in the grid with `look` (see `cell_job`).
pub fn cell_lines(cell: &str, look: CellLook) -> usize {
    let (shown, hidden) = shown_part(cell, look);
    shown.matches('\n').count()
        + 1
        + line_breaks(shown, look.max_chars).len()
        + usize::from(hidden.is_some())
}

/// Text of a cell for the grid: at most `look.max_lines` lines (plus a last
/// one saying how many are not shown), lines longer than `look.max_chars`
/// split, and the search highlighted.
pub fn cell_job(
    cell: &str,
    base: egui::TextFormat,
    highlight: Option<&regex::Regex>,
    look: CellLook,
) -> egui::text::LayoutJob {
    let (shown, hidden) = shown_part(cell, look);
    let breaks = line_breaks(shown, look.max_chars);
    let mut job = highlighted_job(shown, base.clone(), highlight, look.highlight, &breaks);
    let Some(hidden) = hidden else {
        return job;
    };
    job.append(
        &format!("\n{}", tf("grid.more_lines", &[&hidden])),
        0.0,
        egui::TextFormat {
            italics: true,
            color: egui::Color32::GRAY,
            ..base
        },
    );
    job
}

/// Text of a cell with format `base` and, on a `color` background, only the
/// parts matching the search. A line break is inserted at each offset of
/// `breaks` (see `line_breaks`); the matches are searched in the original
/// text, so they are kept even if a break falls inside one.
pub fn highlighted_job(
    cell: &str,
    base: egui::TextFormat,
    highlight: Option<&regex::Regex>,
    color: egui::Color32,
    breaks: &[usize],
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let mut last = 0;
    if let Some(re) = highlight {
        for m in re.find_iter(cell).filter(|m| !m.is_empty()) {
            append_split(&mut job, cell, last..m.start(), breaks, &base);
            let found = egui::TextFormat {
                background: color,
                // Dark text: readable on the highlight in both themes.
                color: egui::Color32::BLACK,
                ..base.clone()
            };
            append_split(&mut job, cell, m.start()..m.end(), breaks, &found);
            last = m.end();
        }
    }
    append_split(&mut job, cell, last..cell.len(), breaks, &base);
    job
}

/// Appends `text[range]` with `format`, inserting a line break before each
/// offset of `breaks` inside the range.
fn append_split(
    job: &mut egui::text::LayoutJob,
    text: &str,
    range: std::ops::Range<usize>,
    breaks: &[usize],
    format: &egui::TextFormat,
) {
    let mut start = range.start;
    let first = breaks.partition_point(|&b| b < range.start);
    for &b in &breaks[first..] {
        if b >= range.end {
            break;
        }
        job.append(&text[start..b], 0.0, format.clone());
        job.append("\n", 0.0, format.clone());
        start = b;
    }
    job.append(&text[start..range.end], 0.0, format.clone());
}

/// Context menu (right button) of the cells of a grid row.
pub struct CellMenu<'a> {
    /// Row (store index).
    pub row: usize,
    /// Original text of the row.
    pub line: &'a str,
    /// The tab has a file (lines can be deleted or opened in Notepad++).
    pub has_file: bool,
    /// Selected lines if the row is one of them (0 otherwise).
    pub sel_lines: usize,
    /// Notepad++ is configured.
    pub npp: bool,
    pub bookmark: Option<u8>,
    pub colors: &'a [egui::Color32; 5],
}

impl CellMenu<'_> {
    /// Attaches the menu to the cell `resp` with text `cell`; the chosen
    /// option goes to `action`.
    pub fn show(&self, resp: &egui::Response, cell: &str, action: &mut Option<CellAction>) {
        let row = self.row;
        resp.context_menu(|ui| {
            rust_ui::menu_style(ui);
            // Bookmark: one square per color; with a bookmark, also remove it.
            ui.horizontal(|ui| {
                ui.label(t("grid.bookmark"));
                for (c, color) in self.colors.iter().enumerate() {
                    let c = c as u8;
                    let mut b = egui::Button::new("")
                        .fill(*color)
                        .min_size(egui::vec2(18.0, 18.0));
                    if self.bookmark == Some(c) {
                        b = b.stroke(egui::Stroke::new(2.0, ui.visuals().strong_text_color()));
                    }
                    if ui.add(b).on_hover_text(t("tip.bookmark_color")).clicked() {
                        *action = Some(CellAction::Bookmark(row, Some(c)));
                        ui.close();
                    }
                }
            });
            if self.bookmark.is_some()
                && ui
                    .button(t("grid.bookmark_remove"))
                    .on_hover_text(t("tip.bookmark_remove"))
                    .clicked()
            {
                *action = Some(CellAction::Bookmark(row, None));
                ui.close();
            }
            ui.separator();
            if self.sel_lines > 1
                && ui
                    .button(tf("grid.copy_lines", &[&self.sel_lines]))
                    .on_hover_text(t("tip.copy_lines"))
                    .clicked()
            {
                *action = Some(CellAction::CopyLines);
                ui.close();
            }
            if self.sel_lines > 0 {
                if ui
                    .button(t("grid.copy_markdown"))
                    .on_hover_text(t("tip.copy_markdown"))
                    .clicked()
                {
                    *action = Some(CellAction::CopyTable(TableFormat::Markdown));
                    ui.close();
                }
                if ui
                    .button(t("grid.copy_csv"))
                    .on_hover_text(t("tip.copy_csv"))
                    .clicked()
                {
                    *action = Some(CellAction::CopyTable(TableFormat::Csv));
                    ui.close();
                }
                ui.separator();
            }
            if ui
                .button(t("grid.copy_cell"))
                .on_hover_text(t("tip.copy_cell"))
                .clicked()
            {
                *action = Some(CellAction::CopyCell(cell.to_string()));
                ui.close();
            }
            if ui
                .button(t("grid.copy_line"))
                .on_hover_text(t("tip.copy_line"))
                .clicked()
            {
                *action = Some(CellAction::CopyLine(self.line.to_string()));
                ui.close();
            }
            if self.npp
                && ui
                    .add_enabled(self.has_file, egui::Button::new(t("grid.open_npp")))
                    .on_hover_text(t("tip.open_npp"))
                    .clicked()
            {
                *action = Some(CellAction::OpenInNotepadpp(row));
                ui.close();
            }
            ui.separator();
            let delete = egui::Button::new(icons::with(icons::DELETE, &t("grid.delete_line")));
            if ui
                .add_enabled(self.has_file, delete)
                .on_hover_text(t("tip.delete_line"))
                .clicked()
            {
                *action = Some(CellAction::DeleteLine(row));
                ui.close();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_of_a_row_share_the_baseline() {
        let ctx = egui::Context::default();
        icons::install(&ctx);
        for size in [10.0, 13.0, 16.0, 22.0] {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let font = |family| egui::FontId::new(size, family);
                ui.style_mut().text_styles.insert(
                    egui::TextStyle::Button,
                    font(egui::FontFamily::Proportional),
                );
                let y = |text: &str, family| {
                    let text = text.to_owned();
                    let color = egui::Color32::BLACK;
                    let galley = ui.painter().layout_no_wrap(text, font(family), color);
                    text_top(ui, &galley, size + 7.5) + baseline(&galley).unwrap()
                };
                let text = y("Text\nsecond line", egui::FontFamily::Proportional);
                let number = y("5312", egui::FontFamily::Monospace);
                assert!((text - number).abs() < 0.01, "{size}: {text} {number}");
            });
            out.textures_delta.clear();
        }
    }

    #[test]
    fn long_lines_break_after_the_last_space_or_at_the_limit() {
        assert!(line_breaks("short", 10).is_empty());
        assert!(line_breaks(&"x".repeat(50), 0).is_empty());
        // After the last space before the limit.
        let text = "aaa bbb ccc ddd";
        let b = line_breaks(text, 9);
        assert_eq!(b, [8]);
        assert_eq!(&text[b[0]..], "ccc ddd");
        // No space: right at the limit.
        assert_eq!(line_breaks(&"x".repeat(25), 10), [10, 20]);
        // Each line of a multiline cell is measured on its own.
        assert_eq!(line_breaks("abcdefghij\nabcde", 5), [5]);
        // Characters, not bytes.
        assert!(line_breaks("ñññññ", 5).is_empty());
    }

    #[test]
    fn split_cells_keep_their_text_and_highlight() {
        let look = CellLook {
            max_chars: 10,
            ..DEFAULT_LOOK
        };
        let cell = "0123456789abcdefghij";
        let re = regex::Regex::new("89ab").unwrap();
        let job = cell_job(cell, egui::TextFormat::default(), Some(&re), look);
        assert_eq!(job.text, "0123456789\nabcdefghij");
        assert_eq!(cell_lines(cell, look), 2);
        let highlighted: String = job
            .sections
            .iter()
            .filter(|s| s.format.background == look.highlight)
            .map(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0])
            .collect();
        assert_eq!(highlighted, "89\nab");
        // Truncated multiline cell: shown lines + breaks + the notice line.
        let look = CellLook {
            max_lines: 2,
            max_chars: 10,
            ..DEFAULT_LOOK
        };
        assert_eq!(cell_lines(&format!("{}\nb\nc", "x".repeat(15)), look), 4);
    }
}
