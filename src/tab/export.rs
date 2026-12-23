//! Copying the selected lines (as text or as a table) and exporting the
//! visible rows to a file.

use std::io::Write;
use std::path::Path;

use super::Tab;

/// Format of "Copy as table".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableFormat {
    Markdown,
    Csv,
}

/// A cell as Markdown table text: `|` escaped and line breaks (multiline
/// records) as `<br>`.
fn markdown_cell(s: &str) -> String {
    s.replace('|', "\\|")
        .replace("\r\n", "<br>")
        .replace('\n', "<br>")
}

/// A CSV cell: quoted (with inner quotes doubled) if it contains the
/// separator, quotes or line breaks.
fn csv_cell(s: &str, sep: &str) -> String {
    if s.contains(['"', '\n', '\r']) || (!sep.is_empty() && s.contains(sep)) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

impl Tab {
    /// Text of the selected lines that are still visible (with the current
    /// filter), in order and one per line, and how many there are.
    pub fn selected_lines_text(&self) -> Option<(String, usize)> {
        let mut out = String::new();
        let mut n = 0;
        for &idx in &self.selected_lines {
            if self.visible_pos(idx).is_none() {
                continue;
            }
            let Some(row) = self.store.row(idx) else {
                continue;
            };
            if n > 0 {
                out.push_str("\r\n");
            }
            out.push_str(row.raw());
            n += 1;
        }
        (n > 0).then_some((out, n))
    }

    /// The selected lines that are still visible as a table (header with `#`
    /// and the columns `cols`, in that order) and how many there are.
    pub fn selected_lines_table(
        &self,
        cols: &[usize],
        fmt: TableFormat,
    ) -> Option<(String, usize)> {
        let header: Vec<String> = std::iter::once("#".to_string())
            .chain(
                cols.iter()
                    .map(|&c| self.compiled.columns.get(c).cloned().unwrap_or_default()),
            )
            .collect();
        let rows: Vec<Vec<String>> = self
            .selected_lines
            .iter()
            .filter(|&&idx| self.visible_pos(idx).is_some())
            .filter_map(|&idx| self.store.row(idx))
            .map(|r| {
                std::iter::once((r.line() + 1).to_string())
                    .chain(cols.iter().map(|&c| r.cell(c).to_string()))
                    .collect()
            })
            .collect();
        if rows.is_empty() {
            return None;
        }
        let mut out = String::new();
        match fmt {
            TableFormat::Markdown => {
                let line = |cells: &[String]| {
                    let cells: Vec<String> = cells.iter().map(|c| markdown_cell(c)).collect();
                    format!("| {} |", cells.join(" | "))
                };
                out.push_str(&line(&header));
                out.push('\n');
                out.push_str(&format!("|{}|", vec!["---"; header.len()].join("|")));
                for r in &rows {
                    out.push('\n');
                    out.push_str(&line(r));
                }
            }
            TableFormat::Csv => {
                let sep = self.opts.csv_separator.as_str();
                let line = |cells: &[String]| {
                    cells
                        .iter()
                        .map(|c| csv_cell(c, sep))
                        .collect::<Vec<_>>()
                        .join(sep)
                };
                out.push_str(&line(&header));
                for r in &rows {
                    out.push_str("\r\n");
                    out.push_str(&line(r));
                }
            }
        }
        Some((out, rows.len()))
    }

    /// Writes the visible rows (with the current filter) to `dest`, with
    /// their original text, one physical line per line. Returns how many
    /// rows.
    pub fn export_visible(&self, dest: &Path) -> std::io::Result<usize> {
        let mut w = std::io::BufWriter::new(std::fs::File::create(dest)?);
        let eol: &[u8] = if self.opts.export_crlf {
            b"\r\n"
        } else {
            b"\n"
        };
        let mut n = 0;
        for p in 0..self.visible_len() {
            if let Some(r) = self.visible_row(p).and_then(|idx| self.store.row(idx)) {
                for line in r.raw().split('\n') {
                    w.write_all(line.as_bytes())?;
                    w.write_all(eol)?;
                }
                n += 1;
            }
        }
        w.flush()?;
        Ok(n)
    }
}
