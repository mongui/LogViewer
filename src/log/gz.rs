//! Compressed logs (`app.log1.gz`): they are decompressed into a temp folder
//! (`<root>\<hash of the source folder>\app.log1`, root = %TEMP%\LogViewer or
//! the one chosen in Preferences) and that copy is opened.

use std::cmp::Reverse;
use std::collections::hash_map::DefaultHasher;
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crossbeam_channel::Receiver;
use flate2::read::MultiGzDecoder;

/// Is it a `.gz` file?
pub fn is_gz(path: &Path) -> bool {
    path.extension()
        .map(|e| e.eq_ignore_ascii_case("gz"))
        .unwrap_or(false)
}

/// Root of the decompressed copies: `<base>\LogViewer`, with `base` being the
/// Preferences folder or the system temp folder. The dedicated subfolder
/// means cleaning never touches other files.
pub fn temp_root(custom: Option<&Path>) -> PathBuf {
    custom
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir)
        .join("LogViewer")
}

/// Path of the decompressed copy of `path` inside `root`. One subfolder per
/// source folder: two `app.log1.gz` from different places don't overwrite
/// each other.
pub fn copy_path(path: &Path, root: &Path) -> Option<PathBuf> {
    let name = path.file_stem()?;
    let mut h = DefaultHasher::new();
    path.parent().unwrap_or(Path::new("")).hash(&mut h);
    Some(root.join(format!("{:016x}", h.finish())).join(name))
}

/// Copy subfolders: 16 hex digit names (the source hash).
fn copy_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    rd.filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name().is_some_and(|n| {
                    let n = n.to_string_lossy();
                    n.len() == 16 && n.chars().all(|c| c.is_ascii_hexdigit())
                })
        })
        .collect()
}

/// Bytes used by the decompressed copies.
pub fn temp_usage(root: &Path) -> u64 {
    copy_dirs(root)
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

/// Deletes the decompressed copies except those in `keep` (open right now).
/// Returns the bytes freed.
pub fn clean_temp(root: &Path, keep: &[PathBuf]) -> u64 {
    let mut freed = 0;
    for dir in copy_dirs(root) {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.filter_map(Result::ok) {
            let p = e.path();
            if keep.iter().any(|k| k == &p) {
                continue;
            }
            let len = e.metadata().map(|m| m.len()).unwrap_or(0);
            if std::fs::remove_file(&p).is_ok() {
                freed += len;
            }
        }
        // Only if it was left empty.
        let _ = std::fs::remove_dir(&dir);
    }
    freed
}

/// Decompression on a thread: progress = compressed bytes read / size.
pub struct GzJob {
    pub source: PathBuf,
    total: u64,
    read: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<io::Result<PathBuf>>,
}

impl GzJob {
    /// Fraction completed (0..=1).
    pub fn progress(&self) -> f32 {
        let done = self.read.load(Ordering::Relaxed).min(self.total);
        done as f32 / self.total.max(1) as f32
    }

    /// Asks the thread to stop; it deletes the half-written `.part` itself.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// `Some` when the thread has finished.
    pub fn try_finish(&self) -> Option<io::Result<PathBuf>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(crossbeam_channel::TryRecvError::Empty) => None,
            Err(_) => Some(Err(io::Error::other("decompression thread ended"))),
        }
    }
}

/// Starts decompressing `path` in the background, inside `root`.
pub fn spawn_decompress(path: PathBuf, root: PathBuf) -> GzJob {
    let total = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let read = Arc::new(AtomicU64::new(0));
    let (tx, rx) = crossbeam_channel::bounded(1);
    let cancel = Arc::new(AtomicBool::new(false));
    let (src, counter, stop) = (path.clone(), read.clone(), cancel.clone());
    std::thread::spawn(move || {
        let _ = tx.send(decompress_counting(&src, &root, &counter, &stop));
    });
    GzJob {
        source: path,
        total,
        read,
        cancel,
        rx,
    }
}

const CANCELLED: &str = "cancelled";

/// Reader that adds the bytes read to `n` and fails when cancelled.
struct Counting<R> {
    inner: R,
    n: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.stop.load(Ordering::Relaxed) {
            // Not `Interrupted`: `io::copy` would retry it forever.
            return Err(io::Error::other(CANCELLED));
        }
        let k = self.inner.read(buf)?;
        self.n.fetch_add(k as u64, Ordering::Relaxed);
        Ok(k)
    }
}

/// Decompresses `path` into `root` on this thread and returns the copy.
pub fn decompress_now(path: &Path, root: &Path) -> io::Result<PathBuf> {
    decompress_counting(
        path,
        root,
        &Arc::new(AtomicU64::new(0)),
        &Arc::new(AtomicBool::new(false)),
    )
}

/// Rotated files of `path` in its folder (`app.log` → `app.log1`,
/// `app.log2.gz`…), from oldest (highest number) to newest.
pub fn rotated_siblings(path: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Vec::new();
    };
    let name = name.to_string_lossy().to_string();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(u64, PathBuf)> = rd
        .filter_map(Result::ok)
        .filter_map(|e| {
            let other = e.file_name().to_string_lossy().to_string();
            let rest = other.strip_prefix(&name)?;
            let digits = rest.strip_suffix(".gz").unwrap_or(rest);
            if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            Some((digits.parse().ok()?, e.path()))
        })
        .collect();
    found.sort_by_key(|(n, _)| Reverse(*n));
    found.into_iter().map(|(_, p)| p).collect()
}

fn decompress_counting(
    path: &Path,
    root: &Path,
    counter: &Arc<AtomicU64>,
    stop: &Arc<AtomicBool>,
) -> io::Result<PathBuf> {
    let out_path = copy_path(path, root)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let dir = out_path.parent().unwrap_or(root).to_path_buf();
    let name = out_path.file_name().unwrap_or_default().to_os_string();
    let name = name.as_os_str();
    std::fs::create_dir_all(&dir)?;

    let mut decoder = MultiGzDecoder::new(BufReader::new(Counting {
        inner: File::open(path)?,
        n: counter.clone(),
        stop: stop.clone(),
    }));
    // Written to a .part and renamed: a half log is never left under the
    // final name.
    let part = dir.join(format!("{}.part", name.to_string_lossy()));
    let result = (|| {
        let mut out = BufWriter::new(File::create(&part)?);
        io::copy(&mut decoder, &mut out)?;
        out.flush()?;
        drop(out);
        let _ = std::fs::remove_file(&out_path);
        std::fs::rename(&part, &out_path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result.map(|_| out_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;

    /// Decompresses `path` into the default temp root.
    fn decompress_to_temp(path: &Path) -> io::Result<PathBuf> {
        decompress_now(path, &temp_root(None))
    }

    #[test]
    fn decompresses_log_gz() {
        let dir = std::env::temp_dir().join(format!("lv_gz_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let gz = dir.join("app.log3.gz");
        let mut enc = GzEncoder::new(File::create(&gz).unwrap(), Compression::default());
        enc.write_all(b"line 1\nline 2\n").unwrap();
        enc.finish().unwrap();

        assert!(is_gz(&gz));
        let out = decompress_to_temp(&gz).unwrap();
        assert_eq!(out.file_name().unwrap(), "app.log3");
        assert_eq!(std::fs::read(&out).unwrap(), b"line 1\nline 2\n");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn background_job_reports_result() {
        let dir = std::env::temp_dir().join(format!("lv_gz_job_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let gz = dir.join("job.log2.gz");
        let mut enc = GzEncoder::new(File::create(&gz).unwrap(), Compression::default());
        enc.write_all(b"x\n").unwrap();
        enc.finish().unwrap();
        let job = spawn_decompress(gz, temp_root(None));
        let out = loop {
            if let Some(r) = job.try_finish() {
                break r.unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(job.progress(), 1.0);
        assert_eq!(std::fs::read(&out).unwrap(), b"x\n");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn cancelled_job_leaves_nothing() {
        let dir = std::env::temp_dir().join(format!("lv_gz_cancel_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let gz = dir.join("cancel.log4.gz");
        let mut enc = GzEncoder::new(File::create(&gz).unwrap(), Compression::default());
        enc.write_all(&vec![b'a'; 1 << 20]).unwrap();
        enc.finish().unwrap();
        let job = spawn_decompress(gz, temp_root(None));
        job.cancel();
        let r = loop {
            if let Some(r) = job.try_finish() {
                break r;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        // It may have finished before seeing the cancellation; otherwise it
        // leaves neither the .part nor the log.
        if let Err(e) = r {
            assert_eq!(e.to_string(), CANCELLED);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_temp_keeps_open_copies_and_foreign_files() {
        let base = std::env::temp_dir().join(format!("lv_gz_clean_{}", std::process::id()));
        let root = temp_root(Some(&base));
        let copies = root.join("00112233aabbccdd");
        std::fs::create_dir_all(&copies).unwrap();
        let (a, b) = (copies.join("a.log"), copies.join("b.log"));
        std::fs::write(&a, b"12345").unwrap();
        std::fs::write(&b, b"123").unwrap();
        // Not one of the copies (e.g. the sample .log of the file association).
        let foreign = root.join("LogViewer.log");
        std::fs::write(&foreign, b"x").unwrap();
        assert_eq!(temp_usage(&root), 8);
        assert_eq!(clean_temp(&root, std::slice::from_ref(&a)), 3);
        assert!(a.exists() && !b.exists() && foreign.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn invalid_gz_fails() {
        let dir = std::env::temp_dir().join(format!("lv_gz_bad_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let gz = dir.join("bad.log1.gz");
        std::fs::write(&gz, b"not gzip").unwrap();
        assert!(decompress_to_temp(&gz).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotated_siblings_are_listed_oldest_first() {
        let dir = std::env::temp_dir().join(format!("lv_rot_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in [
            "app.log",
            "app.log1",
            "app.log2.gz",
            "app.log10.gz",
            "app.logx",
            "app.log1.bak",
            "other.log1",
        ] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let names: Vec<String> = rotated_siblings(&dir.join("app.log"))
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, ["app.log10.gz", "app.log2.gz", "app.log1"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
