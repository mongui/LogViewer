//! Background thread that recomputes a filter over all the rows of a tab.

use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender};

use super::filter::CompiledFilter;
use super::store::Row;

/// Rows evaluated between checks for "is there a newer request already?".
const CHECK_EVERY: usize = 64 * 1024;

/// UI → worker request: recompute the filter over `rows`, which the UI shares
/// without copying them. Only for full recomputations (filter change or data
/// replaced); rows arriving later are filtered incrementally by the UI (see
/// `Tab::advance`).
pub struct WorkerReq {
    pub rows: Arc<Vec<Row>>,
    pub epoch: u64,
    pub filter_rev: u64,
    pub filter: CompiledFilter,
}

/// Worker → UI result. Accepted only if `(epoch, filter_rev)` is the
/// recomputation the UI is waiting for; otherwise it is stale and ignored.
pub struct WorkerRes {
    pub epoch: u64,
    pub filter_rev: u64,
    /// Rows evaluated: `0..covered`. Later ones are evaluated by the UI.
    pub covered: usize,
    pub indices: Vec<usize>,
}

pub fn worker_loop(req_rx: Receiver<WorkerReq>, res_tx: Sender<WorkerRes>) {
    'next: while let Ok(mut req) = req_rx.recv() {
        // Bursts: only the latest request matters.
        while let Ok(newer) = req_rx.try_recv() {
            req = newer;
        }
        let mut indices = Vec::new();
        for (i, row) in req.rows.iter().enumerate() {
            // If another request arrives halfway, this one is stale: drop it.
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
        // Release the rows before notifying: this way the UI can append
        // directly to the shared Vec again (see `LogStore::compact`).
        drop(req);
        if res_tx.send(res).is_err() {
            break; // UI closed
        }
    }
}
