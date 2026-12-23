//! Changing the tab's file on disk: deleting a line and emptying the file.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use super::Tab;
use crate::i18n::{t, tf};
use crate::log::parser::decode_bytes;

impl Tab {
    /// Deletes the line(s) of row `store_idx` from the file on disk (rows
    /// are file lines, in the same order) and reloads the tab. It first
    /// checks that the line in the file is still the one shown: if the file
    /// changed, or can't be written, nothing is touched.
    pub fn delete_line(&mut self, store_idx: usize) {
        let Some(path) = self.current_file.clone() else {
            return;
        };
        let Some((line, count, expected)) = self
            .store
            .row(store_idx)
            .map(|r| (r.line() as usize, r.line_count(), r.raw().to_string()))
        else {
            return;
        };
        if (line as u64) < self.prefix_lines {
            self.status = t("status.line_in_rotated");
            return;
        }
        // Line number within the current file.
        let line = line - self.prefix_lines as usize;
        match delete_lines_in_file(&path, line, count, &expected) {
            Ok(()) => {
                self.poll_file_changes();
                self.status = tf("status.line_deleted", &[&(line + 1), &path.display()]);
            }
            Err(DeleteError::Changed) => {
                self.status = tf("status.delete_changed", &[&path.display()]);
            }
            Err(DeleteError::Io(e)) => self.status = write_error(&path, &e, "status.delete"),
        }
    }

    /// Empties the file on disk (leaves it at 0 bytes) and reloads the tab.
    /// Fails, without touching anything, if the file can't be written or if
    /// another process has it open without allowing writes (Windows).
    pub fn truncate_file(&mut self) {
        let Some(path) = self.current_file.clone() else {
            return;
        };
        let result = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|f| f.set_len(0));
        match result {
            Ok(()) => {
                self.poll_file_changes();
                self.status = tf("status.truncated", &[&path.display()]);
            }
            Err(e) => self.status = write_error(&path, &e, "status.truncate"),
        }
    }
}

/// Readable message for a failure writing to `path`, with the keys
/// `{prefix}_locked`, `{prefix}_readonly` and `{prefix}_error`.
fn write_error(path: &Path, e: &std::io::Error, prefix: &str) -> String {
    // Windows: ERROR_SHARING_VIOLATION (32) / ERROR_LOCK_VIOLATION (33).
    let locked = cfg!(windows) && matches!(e.raw_os_error(), Some(32) | Some(33));
    if locked {
        tf(&format!("{prefix}_locked"), &[&path.display()])
    } else if e.kind() == std::io::ErrorKind::PermissionDenied {
        tf(&format!("{prefix}_readonly"), &[&path.display()])
    } else {
        tf(&format!("{prefix}_error"), &[&path.display(), e])
    }
}

enum DeleteError {
    /// The line in the file is no longer the expected one.
    Changed,
    Io(std::io::Error),
}

/// Deletes `count` lines (with their line breaks) from line `idx` (0 =
/// first) if they are still `expected` (joined with `\n`, without `\r`).
/// The file is opened for writing before reading: if it is locked or
/// read-only it fails without having touched anything.
fn delete_lines_in_file(
    path: &Path,
    idx: usize,
    count: usize,
    expected: &str,
) -> Result<(), DeleteError> {
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(DeleteError::Io)?;
    let mut data = Vec::new();
    f.read_to_end(&mut data).map_err(DeleteError::Io)?;
    let mut start = 0;
    for _ in 0..idx {
        match data[start..].iter().position(|b| *b == b'\n') {
            Some(p) => start += p + 1,
            None => return Err(DeleteError::Changed),
        }
    }
    let mut end = start;
    let mut lines = Vec::with_capacity(count);
    for _ in 0..count.max(1) {
        if end >= data.len() {
            return Err(DeleteError::Changed);
        }
        let next = data[end..]
            .iter()
            .position(|b| *b == b'\n')
            .map_or(data.len(), |p| end + p + 1);
        let mut line = &data[end..next];
        while let Some((b'\n' | b'\r', rest)) = line.split_last() {
            line = rest;
        }
        lines.push(decode_bytes(line));
        end = next;
    }
    if lines.join("\n") != expected {
        return Err(DeleteError::Changed);
    }
    data.drain(start..end);
    f.seek(SeekFrom::Start(0)).map_err(DeleteError::Io)?;
    f.write_all(&data).map_err(DeleteError::Io)?;
    f.set_len(data.len() as u64).map_err(DeleteError::Io)?;
    Ok(())
}
