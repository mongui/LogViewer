use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender};

use crate::filter::CompiledFilter;
use crate::store::Row;

/// Filas evaluadas entre comprobaciones de "¿ya hay una petición más nueva?".
const CHECK_EVERY: usize = 64 * 1024;

/// Petición UI → worker: recalcular el filtro sobre `rows`, que la UI
/// comparte sin copiarlas. Solo para recálculos completos (cambio de filtro o
/// datos reemplazados); las filas que llegan después las filtra la UI de
/// forma incremental (ver `Tab::advance`).
pub struct WorkerReq {
    pub rows: Arc<Vec<Row>>,
    pub epoch: u64,
    pub filter_rev: u64,
    pub filter: CompiledFilter,
}

/// Resultado worker → UI. Se acepta solo si `(epoch, filter_rev)` es el
/// recálculo que la UI espera; si no, es obsoleto y se ignora.
pub struct WorkerRes {
    pub epoch: u64,
    pub filter_rev: u64,
    /// Filas evaluadas: `0..covered`. Las posteriores las evalúa la UI.
    pub covered: usize,
    pub indices: Vec<usize>,
}

pub fn worker_loop(req_rx: Receiver<WorkerReq>, res_tx: Sender<WorkerRes>) {
    'next: while let Ok(mut req) = req_rx.recv() {
        // Ráfagas: solo importa la última petición.
        while let Ok(newer) = req_rx.try_recv() {
            req = newer;
        }
        let mut indices = Vec::new();
        for (i, row) in req.rows.iter().enumerate() {
            // Si llega otra petición a mitad, esta ya es obsoleta: se abandona.
            if i % CHECK_EVERY == 0 && i > 0 && !req_rx.is_empty() {
                continue 'next;
            }
            if req.filter.matches(row) {
                indices.push(i);
            }
        }
        let res = WorkerRes {
            epoch: req.epoch,
            filter_rev: req.filter_rev,
            covered: req.rows.len(),
            indices,
        };
        // Suelta las filas antes de avisar: así la UI puede volver a añadir
        // directamente al Vec compartido (ver `LogStore::compact`).
        drop(req);
        if res_tx.send(res).is_err() {
            break; // UI cerrada
        }
    }
}
