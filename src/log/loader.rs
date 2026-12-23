//! Reading and reparsing on a separate thread: the UI receives the rows in
//! batches, stays responsive and shows progress with large files.

use std::fs::File;
use std::io::{BufReader, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender};

use super::profile::CompiledProfile;
use super::store::{self, Row};

/// Rows per batch sent to the UI.
const BATCH_ROWS: usize = 64 * 1024;

pub enum JobMsg {
    /// File opened (and, for an append, it is still the same file). Carries
    /// its fingerprint: its first bytes.
    Opened {
        head: Vec<u8>,
    },
    /// New rows and progress: bytes read in this read, or rows done
    /// (reparse), so far.
    Batch {
        rows: Vec<Row>,
        done: u64,
    },
    /// End. For reads: consumed offset and pending fragment (half line).
    Done {
        offset: u64,
        pending: Vec<u8>,
        /// Complete physical lines read in total (numbering).
        lines: u64,
    },
    /// The file is no longer a continuation of what was loaded: reload.
    Replaced,
    Failed(String),
}

/// Reads `path` from `from` in the background. `carry` is the pending
/// fragment of the previous read. With `expect_head` (append) it first checks
/// that the beginning of the file hasn't changed.
/// The channel is unbounded on purpose: the rows would end up in the store
/// anyway, and this way loading doesn't stop if the UI stops painting
/// (minimized window). If the UI drops the receiver, the thread ends.
pub fn spawn_read(
    path: PathBuf,
    from: u64,
    mut carry: Vec<u8>,
    expect_head: Option<Vec<u8>>,
    compiled: CompiledProfile,
    next_line: u64,
    continues: bool,
) -> Receiver<JobMsg> {
    let (tx, rx) = crossbeam_channel::unbounded();
    spawn(move || {
        let mut run = |tx: &Sender<JobMsg>| -> std::io::Result<()> {
            let mut file = File::open(&path)?;
            let head = store::read_head(&mut file)?;
            if expect_head.as_ref().is_some_and(|h| !head.starts_with(h)) {
                let _ = tx.send(JobMsg::Replaced);
                return Ok(());
            }
            if tx.send(JobMsg::Opened { head }).is_err() {
                return Ok(());
            }
            file.seek(SeekFrom::Start(from))?;
            let mut reader = BufReader::with_capacity(256 * 1024, file);
            let mut grouper = store::Grouper::new(&compiled, next_line, continues);
            let read = store::read_lines(
                &mut reader,
                &mut carry,
                &mut grouper,
                BATCH_ROWS,
                |rows, done| tx.send(JobMsg::Batch { rows, done }).is_ok(),
            )?;
            let _ = tx.send(JobMsg::Done {
                offset: from + read,
                pending: std::mem::take(&mut carry),
                lines: grouper.next_line,
            });
            Ok(())
        };
        if let Err(e) = run(&tx) {
            let _ = tx.send(JobMsg::Failed(e.to_string()));
        }
    });
    rx
}

/// Reparses in the background the rows taken out of the store with another
/// profile.
pub fn spawn_reparse(
    base: Arc<Vec<Row>>,
    overflow: Vec<Row>,
    compiled: CompiledProfile,
) -> Receiver<JobMsg> {
    let (tx, rx) = crossbeam_channel::unbounded();
    spawn(move || {
        let mut batch = Vec::new();
        let mut done = 0u64;
        for row in store::reparse_iter(base, overflow, &compiled) {
            batch.push(row);
            done += 1;
            if batch.len() >= BATCH_ROWS
                && tx
                    .send(JobMsg::Batch {
                        rows: std::mem::take(&mut batch),
                        done,
                    })
                    .is_err()
            {
                return;
            }
        }
        if !batch.is_empty() && tx.send(JobMsg::Batch { rows: batch, done }).is_err() {
            return;
        }
        let _ = tx.send(JobMsg::Done {
            offset: 0,
            pending: Vec::new(),
            lines: 0,
        });
    });
    rx
}

fn spawn(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .name("log-loader".to_string())
        .spawn(f)
        .expect("failed to spawn the loader thread");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{compiled, tmp};

    fn profile() -> CompiledProfile {
        compiled(r"^(?P<msg>.*)$")
    }

    /// Everything a loader thread sends until it finishes.
    #[derive(Default)]
    struct Outcome {
        rows: Vec<String>,
        done: Option<(u64, Vec<u8>)>,
        replaced: bool,
        failed: Option<String>,
    }

    fn collect(rx: Receiver<JobMsg>) -> Outcome {
        let mut out = Outcome::default();
        for msg in rx {
            match msg {
                JobMsg::Opened { .. } => {}
                JobMsg::Batch { rows, .. } => out.rows.extend(rows.into_iter().map(Row::into_raw)),
                JobMsg::Done {
                    offset, pending, ..
                } => out.done = Some((offset, pending)),
                JobMsg::Replaced => out.replaced = true,
                JobMsg::Failed(e) => out.failed = Some(e),
            }
        }
        out
    }

    #[test]
    fn read_from_offset_continues_pending_line() {
        let p = tmp("loader_read.log");
        std::fs::write(&p, b"abc\nde").unwrap();
        // Append from offset 4 with "x" pending from before.
        let out = collect(spawn_read(
            p.clone(),
            4,
            b"x".to_vec(),
            Some(b"abc".to_vec()),
            profile(),
            0,
            false,
        ));
        assert!(!out.replaced && out.failed.is_none());
        assert!(out.rows.is_empty(), "\"xde\" is still unfinished");
        assert_eq!(out.done, Some((6, b"xde".to_vec())));
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn append_on_a_different_file_reports_replaced() {
        let p = tmp("loader_replaced.log");
        std::fs::write(&p, b"new content\n").unwrap();
        let out = collect(spawn_read(
            p.clone(),
            3,
            Vec::new(),
            Some(b"old".to_vec()),
            profile(),
            0,
            false,
        ));
        assert!(out.replaced);
        assert!(out.rows.is_empty() && out.done.is_none());
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn missing_file_reports_failure() {
        let p = tmp("loader_missing.log");
        let out = collect(spawn_read(p, 0, Vec::new(), None, profile(), 0, false));
        assert!(out.failed.is_some() && out.done.is_none());
    }
}
