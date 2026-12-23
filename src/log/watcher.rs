//! File change notifications through `notify`.

use std::path::PathBuf;
use std::time::Duration;

use crossbeam_channel::Sender;
use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};

/// "The file may have changed" notice: queues a tick for the app and wakes
/// the UI up. Without the repaint the notice would wait for the next frame
/// (up to 500 ms) and the watcher would add nothing over polling.
#[derive(Clone)]
pub struct FileNotifier {
    tx: Sender<()>,
    ctx: egui::Context,
}

impl FileNotifier {
    pub fn new(tx: Sender<()>, ctx: egui::Context) -> Self {
        Self { tx, ctx }
    }

    fn notify(&self) {
        let _ = self.tx.try_send(());
        self.ctx.request_repaint();
    }
}

/// Spawns a watcher that signals through `notifier` every time the file may
/// have changed. The app decides what to do by comparing sizes (append vs
/// truncate). The app also polls periodically as a fallback (network
/// drives, editors that replace the file without events).
pub fn watch_file(path: PathBuf, notifier: FileNotifier) -> notify::Result<RecommendedWatcher> {
    let mut watcher = RecommendedWatcher::new(
        move |res: notify::Result<Event>| match res {
            Ok(_ev) => {
                // No filtering by kind: any event triggers a cheap size
                // re-check. Avoids missing coalesced appends.
                notifier.notify();
            }
            Err(e) => {
                eprintln!("watch error: {e:?}");
            }
        },
        Config::default()
            .with_poll_interval(Duration::from_millis(500))
            .with_compare_contents(false),
    )?;
    // Watching the file itself works on Windows/Linux for appends. If it
    // fails (e.g. the file doesn't exist yet), watch the parent folder.
    if watcher.watch(&path, RecursiveMode::NonRecursive).is_err()
        && let Some(parent) = path.parent()
    {
        let _ = watcher.watch(parent, RecursiveMode::NonRecursive);
    }
    Ok(watcher)
}
