//! Lectura y reparseo en un hilo aparte: la UI recibe las filas por lotes,
//! sigue respondiendo y muestra el progreso con ficheros grandes.

use std::fs::File;
use std::io::{BufReader, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender};

use crate::profile::CompiledProfile;
use crate::store::{self, Row};

/// Filas por lote enviado a la UI.
const BATCH_ROWS: usize = 64 * 1024;

pub enum JobMsg {
    /// Fichero abierto (y, si era un append, sigue siendo el mismo). Lleva
    /// su huella: sus primeros bytes.
    Opened {
        head: Vec<u8>,
    },
    /// Filas nuevas y progreso: bytes leídos en esta lectura o filas hechas
    /// (reparseo) hasta ahora.
    Batch {
        rows: Vec<Row>,
        done: u64,
    },
    /// Fin. En lecturas: offset consumido y fragmento pendiente (línea a medias).
    Done {
        offset: u64,
        pending: Vec<u8>,
    },
    /// El fichero ya no es continuación de lo cargado: hay que recargar.
    Replaced,
    Failed(String),
}

/// Lee `path` desde `from` en segundo plano. `carry` es el fragmento
/// pendiente de la lectura anterior. Con `expect_head` (append) comprueba
/// antes que el principio del fichero no ha cambiado.
/// El canal no tiene límite a propósito: las filas acabarían en el store de
/// todos modos, y así la carga no se para si la UI deja de pintar (ventana
/// minimizada). Si la UI suelta el receptor, el hilo termina.
pub fn spawn_read(
    path: PathBuf,
    from: u64,
    mut carry: Vec<u8>,
    expect_head: Option<Vec<u8>>,
    compiled: CompiledProfile,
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
            let read = store::read_lines(
                &mut reader,
                &mut carry,
                &compiled,
                BATCH_ROWS,
                |rows, done| tx.send(JobMsg::Batch { rows, done }).is_ok(),
            )?;
            let _ = tx.send(JobMsg::Done {
                offset: from + read,
                pending: std::mem::take(&mut carry),
            });
            Ok(())
        };
        if let Err(e) = run(&tx) {
            let _ = tx.send(JobMsg::Failed(e.to_string()));
        }
    });
    rx
}

/// Re-parsea en segundo plano las filas sacadas del store con otro perfil.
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
        });
    });
    rx
}

fn spawn(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .name("log-loader".to_string())
        .spawn(f)
        .expect("no se pudo lanzar el hilo de carga");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{LogProfile, compile_profile};

    fn profile() -> CompiledProfile {
        compile_profile(&LogProfile {
            name: "t".to_string(),
            pattern: r"^(?P<msg>.*)$".to_string(),
        })
        .unwrap()
    }

    /// Todo lo que envía un hilo de carga hasta terminar.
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
                JobMsg::Done { offset, pending } => out.done = Some((offset, pending)),
                JobMsg::Replaced => out.replaced = true,
                JobMsg::Failed(e) => out.failed = Some(e),
            }
        }
        out
    }

    #[test]
    fn read_from_offset_continues_pending_line() {
        let p = std::env::temp_dir().join("logviewer_test_loader_read.log");
        std::fs::write(&p, b"abc\nde").unwrap();
        // Append desde el offset 4 con "x" pendiente de antes.
        let out = collect(spawn_read(
            p.clone(),
            4,
            b"x".to_vec(),
            Some(b"abc".to_vec()),
            profile(),
        ));
        assert!(!out.replaced && out.failed.is_none());
        assert!(out.rows.is_empty(), "\"xde\" sigue sin terminar");
        assert_eq!(out.done, Some((6, b"xde".to_vec())));
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn append_on_a_different_file_reports_replaced() {
        let p = std::env::temp_dir().join("logviewer_test_loader_replaced.log");
        std::fs::write(&p, b"nuevo contenido\n").unwrap();
        let out = collect(spawn_read(
            p.clone(),
            3,
            Vec::new(),
            Some(b"viejo".to_vec()),
            profile(),
        ));
        assert!(out.replaced);
        assert!(out.rows.is_empty() && out.done.is_none());
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn missing_file_reports_failure() {
        let p = std::env::temp_dir().join("logviewer_test_loader_no_existe.log");
        let out = collect(spawn_read(p, 0, Vec::new(), None, profile()));
        assert!(out.failed.is_some() && out.done.is_none());
    }
}
