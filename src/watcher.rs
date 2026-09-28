use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::PathBuf;
use std::time::Duration;

/// Aviso de "el fichero puede haber cambiado": encola un tick para la app y
/// despierta la UI. Sin el repintado, el aviso esperaría al siguiente frame
/// (hasta 500 ms) y el watcher no aportaría nada frente al poll.
#[derive(Clone)]
pub struct FileNotifier {
    tx: crossbeam_channel::Sender<()>,
    ctx: egui::Context,
}

impl FileNotifier {
    pub fn new(tx: crossbeam_channel::Sender<()>, ctx: egui::Context) -> Self {
        Self { tx, ctx }
    }

    fn notify(&self) {
        let _ = self.tx.try_send(());
        self.ctx.request_repaint();
    }
}

/// Spawnea un watcher que avisa por `notifier` cada vez que el fichero puede
/// haber cambiado. La app decide qué hacer comparando tamaños (append vs
/// truncate). Además la app hace poll periódico como fallback (unidades de
/// red, editores que reemplazan el fichero sin eventos).
pub fn watch_file(path: PathBuf, notifier: FileNotifier) -> notify::Result<RecommendedWatcher> {
    let mut watcher = RecommendedWatcher::new(
        move |res: notify::Result<Event>| match res {
            Ok(_ev) => {
                // No filtramos por tipo: cualquier evento dispara re-check
                // barato por tamaño. Evita perderse appends fusiones.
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
    // Observar el fichero directamente funciona en Win/Linux para appends.
    // Si falla (p.ej. fichero aún no existe), observar el directorio padre.
    if watcher.watch(&path, RecursiveMode::NonRecursive).is_err() {
        if let Some(parent) = path.parent() {
            let _ = watcher.watch(parent, RecursiveMode::NonRecursive);
        }
    }
    Ok(watcher)
}
