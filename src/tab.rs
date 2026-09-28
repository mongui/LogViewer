use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, TryRecvError};

use crate::i18n::{t, tf};
use crate::filter::{CompiledFilter, FilterState, LevelCounts};
use crate::filter_worker::{self, WorkerReq, WorkerRes};
use crate::loader::{self, JobMsg};
use crate::profile::{self, CompiledProfile, LogProfile};
use crate::store::{LogStore, Probe, Row};
use crate::watcher::{FileNotifier, watch_file};

/// Debounce del tecleo en filtros: evita recalcular el filtro por tecla.
pub(crate) const FILTER_DEBOUNCE: Duration = Duration::from_millis(150);
/// Ficheros (y deltas de un append) desde este tamaño se leen en segundo plano.
const BG_READ_BYTES: u64 = 8 * 1024 * 1024;
/// Desde estas filas, el reparseo al cambiar de perfil va en segundo plano.
const BG_REPARSE_ROWS: usize = 100_000;
/// Hasta estas filas el filtro se recalcula en el acto en la UI; con más lo
/// hace el worker y la UI sigue respondiendo.
const SYNC_FILTER_ROWS: usize = 50_000;
/// Filas procesadas entre comprobaciones del presupuesto de tiempo.
const ADVANCE_CHUNK: usize = 4096;

static NEXT_TAB_UID: AtomicU64 = AtomicU64::new(1);

/// Filas visibles de una pestaña.
enum Visible {
    /// Sin filtro: todas (sin vector de índices).
    All,
    /// Índices (en el store) de las filas que pasan el filtro, en orden.
    Indices(Vec<usize>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobKind {
    /// Carga completa: al abrir el fichero se reemplazan las filas.
    Load,
    /// Delta grande de un append: las filas se añaden al final.
    Append,
    /// Reparseo con otro perfil: las filas ya salieron del store.
    Reparse,
}

/// Lectura o reparseo en segundo plano (ver `loader`).
struct Job {
    kind: JobKind,
    rx: Receiver<JobMsg>,
    /// Para el progreso: bytes a leer (lecturas) o filas (reparseo).
    total: u64,
    done: u64,
    /// ¿Ya cambió las filas? Si falla después, hay que releer de cero.
    applied: bool,
    /// Fragmento pendiente entregado al hilo (append), por si falla sin
    /// haber aplicado nada.
    pending_before: Vec<u8>,
}

/// Una pestaña: un archivo log abierto con su propio store, regex, filtros,
/// watcher y worker de filtrado. Todo lo que antes vivía en la app y era
/// "del archivo actual" vive aquí.
pub struct Tab {
    pub store: LogStore,
    pub compiled: CompiledProfile,
    pub selected_profile: usize,
    pub custom_pattern: String,
    pub regex_error: Option<String>,

    pub filter: FilterState,
    pub query_error: Option<String>,
    /// Conteo por nivel para el combo (se actualiza en `advance`).
    pub levels: LevelCounts,

    pub current_file: Option<PathBuf>,
    pub file_len: u64,
    pub follow_tail: bool,
    pub scroll_to_bottom_req: bool,
    pub selected_cell: Option<(usize, usize)>,
    pub open_fav_id: Option<u64>,
    pub status: String,
    /// Identificador único: da a cada pestaña su propio estado de tabla en
    /// egui (scroll y anchos de columna).
    pub uid: u64,
    /// Offset vertical del scroll en el frame anterior, para saber si el
    /// scroll se movió (ver sincronización de `follow_tail`).
    pub last_scroll_y: f32,
    /// Columnas del grid ocultas en este archivo (por nombre de columna).
    pub hidden_columns: std::collections::BTreeSet<String>,
    /// Columna (índice en la tabla, 0 = `#`) que se está autoajustando y
    /// frames que quedan: egui necesita uno para medir y otro para aplicar.
    pub autosize: Option<(usize, u8)>,
    /// El scroll se movió mientras se arrastraba: al soltar se sincroniza
    /// `follow_tail` con la posición final.
    pub scroll_dragged: bool,
    /// La vista del grid estaba al final en el último frame.
    pub at_bottom: bool,
    /// Frames que quedan en los que el scroll cuenta como del usuario (tras
    /// girar la rueda sigue moviéndose unos frames por el desplazamiento suave).
    pub user_scroll_frames: u8,

    /// Filas visibles con el filtro vigente; evaluadas hasta `filter_upto`.
    visible: Visible,
    filter_upto: usize,
    /// Filas ya contadas en `levels`.
    levels_upto: usize,
    /// Tras reemplazar los datos: al terminar de contar niveles, limpiar el
    /// filtro de nivel si ese nivel ya no existe (p. ej. al cambiar de perfil).
    clamp_pending: bool,
    /// Filtro compilado vigente: el de `applied_filter_rev`.
    active: CompiledFilter,
    filter_rev: u64,
    applied_filter_rev: u64,
    filter_edit_at: Option<Instant>,

    fw_tx: Sender<WorkerReq>,
    fw_rx: Receiver<WorkerRes>,
    /// Recálculo del worker que se espera: `(epoch, filter_rev)`.
    in_flight: Option<(u64, u64)>,
    worker_dead: bool,

    job: Option<Job>,
    /// Umbrales de segundo plano (las constantes; los tests los bajan).
    bg_read_bytes: u64,
    bg_reparse_rows: usize,

    _watcher: Option<notify::RecommendedWatcher>,
}

impl Tab {
    pub fn new(compiled: CompiledProfile) -> Self {
        let (fw_req_tx, fw_req_rx) = crossbeam_channel::unbounded();
        let (fw_res_tx, fw_res_rx) = crossbeam_channel::unbounded();
        std::thread::Builder::new()
            .name("filter-worker".to_string())
            .spawn(move || filter_worker::worker_loop(fw_req_rx, fw_res_tx))
            .expect("no se pudo lanzar el hilo filter-worker");
        let mut tab = Self {
            store: LogStore::new(),
            custom_pattern: compiled.pattern.clone(),
            compiled,
            selected_profile: 0,
            regex_error: None,
            filter: FilterState::default(),
            query_error: None,
            levels: LevelCounts::default(),
            current_file: None,
            file_len: 0,
            follow_tail: true,
            scroll_to_bottom_req: false,
            selected_cell: None,
            open_fav_id: None,
            status: t("status.no_file"),
            uid: NEXT_TAB_UID.fetch_add(1, Ordering::Relaxed),
            last_scroll_y: 0.0,
            hidden_columns: Default::default(),
            autosize: None,
            scroll_dragged: false,
            at_bottom: true,
            user_scroll_frames: 0,
            visible: Visible::All,
            filter_upto: 0,
            levels_upto: 0,
            clamp_pending: false,
            active: CompiledFilter::default(),
            filter_rev: 0,
            applied_filter_rev: 0,
            filter_edit_at: None,
            fw_tx: fw_req_tx,
            fw_rx: fw_res_rx,
            in_flight: None,
            worker_dead: false,
            job: None,
            bg_read_bytes: BG_READ_BYTES,
            bg_reparse_rows: BG_REPARSE_ROWS,
            _watcher: None,
        };
        tab.filter.ensure_columns(tab.compiled.columns.len());
        tab
    }

    pub fn title(&self) -> String {
        match &self.current_file {
            Some(p) => p
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| p.display().to_string()),
            None => t("tabs.untitled"),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.current_file.is_none()
    }

    // ---------- archivos ----------

    pub fn open_file(&mut self, path: PathBuf, notifier: &FileNotifier) {
        // Una lectura anterior de esta pestaña ya no interesa.
        self.job = None;
        let size = match std::fs::File::open(&path).and_then(|f| f.metadata()) {
            Ok(m) => m.len(),
            Err(e) => {
                self.status = tf("status.open_failed", &[&path.display(), &e]);
                return;
            }
        };
        if size >= self.bg_read_bytes {
            // Grande: se lee en segundo plano y las filas llegan por lotes.
            self.start_read(&path, JobKind::Load, size);
        } else {
            match self.store.load_file(&path, &self.compiled) {
                Ok(len) => {
                    self.file_len = len;
                    self.status =
                        tf("status.opened", &[&path.display(), &self.store.len(), &len]);
                    self.on_data_replaced();
                }
                Err(e) => {
                    self.status = tf("status.open_failed", &[&path.display(), &e]);
                    return;
                }
            }
        }
        // Si viene de favorito, el patrón ya se aplicó antes de cargar
        // (ver LogViewerApp::open_path).
        self.current_file = Some(path.clone());
        // (re)arma el watcher solo para el archivo de esta pestaña.
        // Todos los watchers avisan por el mismo canal global.
        match watch_file(path, notifier.clone()) {
            Ok(w) => self._watcher = Some(w),
            Err(e) => {
                self.status = tf("status.no_watcher", &[&e]);
            }
        }
        // Al abrir, saltar al final si el follow está activo.
        self.scroll_to_bottom_req = true;
    }

    /// Lee solo el delta (append) o recarga si hubo truncate/rotate.
    /// La pausa global la comprueba el llamante.
    pub fn poll_file_changes(&mut self) {
        // Con una lectura en segundo plano en curso se espera a que acabe: el
        // siguiente poll recoge lo que haya llegado mientras.
        if self.job.is_some() {
            return;
        }
        let Some(path) = self.current_file.clone() else {
            return;
        };
        // Atajo barato (sin abrir el fichero) para el caso habitual.
        let Ok(meta) = std::fs::metadata(&path) else {
            self.status = tf("status.gone", &[&path.display()]);
            return;
        };
        if meta.len() == self.file_len {
            return;
        }
        match self.store.probe(&path, self.file_len) {
            Ok(Probe::Unchanged) => {}
            Ok(Probe::Replaced) => self.reload(&path),
            Ok(Probe::Grew(delta)) if delta >= self.bg_read_bytes => {
                self.start_read(&path, JobKind::Append, meta.len());
            }
            Ok(Probe::Grew(_)) => {
                match self
                    .store
                    .append_from_offset(&path, self.file_len, &self.compiled)
                {
                    Ok(nl) => {
                        self.file_len = nl;
                        self.status = tf("status.lines_bytes", &[&self.store.len(), &nl]);
                    }
                    Err(e) => self.status = tf("status.append_error", &[&e]),
                }
            }
            Err(e) => self.status = tf("status.read_error", &[&path.display(), &e]),
        }
    }

    /// Recarga completa tras truncado/rotado. Si no se puede leer, las filas
    /// actuales se conservan y el próximo poll lo reintenta.
    fn reload(&mut self, path: &Path) {
        self.job = None;
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if size >= self.bg_read_bytes {
            self.start_read(path, JobKind::Load, size);
            return;
        }
        match self.store.load_file(path, &self.compiled) {
            Ok(nl) => {
                self.file_len = nl;
                self.status = tf("status.reloaded", &[&self.store.len()]);
                self.on_data_replaced();
            }
            Err(e) => self.status = tf("status.reload_error", &[&e]),
        }
    }

    // ---------- lectura y reparseo en segundo plano ----------

    /// Lanza la lectura en segundo plano: `Load` lee todo desde el principio
    /// y reemplaza las filas al abrir el fichero; `Append` lee desde
    /// `file_len` continuando la línea pendiente.
    fn start_read(&mut self, path: &Path, kind: JobKind, size: u64) {
        let (from, pending, expect_head) = if kind == JobKind::Append {
            (
                self.file_len,
                self.store.take_pending(),
                Some(self.store.head().to_vec()),
            )
        } else {
            (0, Vec::new(), None)
        };
        let rx = loader::spawn_read(
            path.to_path_buf(),
            from,
            pending.clone(),
            expect_head,
            self.compiled.clone(),
        );
        self.job = Some(Job {
            kind,
            rx,
            total: size.saturating_sub(from),
            done: 0,
            applied: false,
            pending_before: pending,
        });
        self.update_job_status();
    }

    /// ¿Hay una lectura o reparseo en segundo plano en curso?
    pub fn is_loading(&self) -> bool {
        self.job.is_some()
    }

    /// Recoge lo que haya producido el hilo de lectura/reparseo, hasta agotar
    /// `budget`. Devuelve si sigue en curso.
    pub fn pump_job(&mut self, budget: Duration) -> bool {
        let start = Instant::now();
        while let Some(job) = &self.job {
            let msg = match job.rx.try_recv() {
                Ok(msg) => msg,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    JobMsg::Failed(t("status.loader_died"))
                }
            };
            self.on_job_msg(msg);
            if start.elapsed() >= budget {
                break;
            }
        }
        if self.job.is_some() {
            self.update_job_status();
            true
        } else {
            false
        }
    }

    fn on_job_msg(&mut self, msg: JobMsg) {
        let Some(kind) = self.job.as_ref().map(|j| j.kind) else {
            return;
        };
        match msg {
            JobMsg::Opened { head } => {
                if kind == JobKind::Load {
                    if let Some(job) = self.job.as_mut() {
                        job.applied = true;
                    }
                    self.store.reset_for_load(head);
                    self.on_data_replaced();
                } else {
                    self.store.refresh_head(head);
                }
            }
            JobMsg::Batch { rows, done } => {
                self.store.extend(rows);
                if let Some(job) = self.job.as_mut() {
                    job.done = done;
                    job.applied = true;
                }
            }
            JobMsg::Done { offset, pending } => {
                self.job = None;
                if kind != JobKind::Reparse {
                    self.file_len = offset;
                    self.store.set_pending(pending);
                }
                self.status = match kind {
                    JobKind::Load => {
                        let path = self
                            .current_file
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default();
                        tf("status.opened", &[&path, &self.store.len(), &offset])
                    }
                    JobKind::Append => tf("status.lines_bytes", &[&self.store.len(), &offset]),
                    JobKind::Reparse => tf("status.profile_applied", &[&self.store.len()]),
                };
            }
            JobMsg::Replaced => {
                // El append se encontró otro fichero (rotado): recarga completa.
                self.job = None;
                if let Some(path) = self.current_file.clone() {
                    self.reload(&path);
                }
            }
            JobMsg::Failed(e) => {
                self.status = tf("status.job_error", &[&e]);
                match self.job.take() {
                    Some(job) if job.applied => {
                        // Filas tocadas a medias: se empieza de cero y el
                        // próximo poll relee el fichero entero.
                        self.store.clear();
                        self.file_len = 0;
                        self.on_data_replaced();
                    }
                    Some(job) if job.kind == JobKind::Append => {
                        self.store.set_pending(job.pending_before);
                    }
                    _ => {}
                }
            }
        }
    }

    fn update_job_status(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        let pct = job.done.min(job.total) * 100 / job.total.max(1);
        let what = match job.kind {
            JobKind::Load => t("status.job_loading"),
            JobKind::Append => t("status.job_append"),
            JobKind::Reparse => t("status.job_reparse"),
        };
        self.status = tf("status.progress", &[&what, &pct, &self.store.len()]);
    }

    // ---------- perfiles ----------

    /// Perfil cuyo patrón es el que está en uso: `selected_profile` si
    /// coincide (desempata perfiles con el mismo patrón) o el primero que
    /// coincida. `None` = regex propio que no es ningún perfil.
    pub fn current_profile(&self, profiles: &[LogProfile]) -> Option<usize> {
        let pattern = &self.compiled.pattern;
        if profiles
            .get(self.selected_profile)
            .is_some_and(|p| &p.pattern == pattern)
        {
            return Some(self.selected_profile);
        }
        profiles.iter().position(|p| &p.pattern == pattern)
    }

    pub fn apply_selected_profile(&mut self, profiles: &[LogProfile]) {
        let Some(p) = profiles.get(self.selected_profile).cloned() else {
            return;
        };
        match profile::compile_profile(&p) {
            Ok(c) => {
                self.compiled = c;
                self.custom_pattern = p.pattern.clone();
                self.regex_error = None;
                self.after_profile_change();
            }
            Err(e) => self.regex_error = Some(e.to_string()),
        }
    }

    pub fn apply_custom_pattern(&mut self) {
        let p = LogProfile {
            name: "Custom".to_string(),
            pattern: self.custom_pattern.clone(),
        };
        match profile::compile_profile(&p) {
            Ok(c) => {
                self.compiled = c;
                self.regex_error = None;
                self.after_profile_change();
            }
            Err(e) => self.regex_error = Some(e.to_string()),
        }
    }

    /// Aplica un patrón regex: selecciona el preset que lo contenga o
    /// lo usa como custom. No toca favoritos (solo lectura).
    pub fn apply_pattern_string(&mut self, profiles: &[LogProfile], pattern: &str) {
        if let Some(i) = profiles.iter().position(|p| p.pattern == pattern) {
            self.selected_profile = i;
            self.apply_selected_profile(profiles);
        } else {
            self.custom_pattern = pattern.to_string();
            self.apply_custom_pattern();
        }
    }

    pub fn after_profile_change(&mut self) {
        self.filter.ensure_columns(self.compiled.columns.len());
        // Las columnas (y la de nivel) pueden haber cambiado: recompila el filtro.
        self.recompile_filter();
        if self.job.is_some() {
            // Había una lectura o reparseo a medias con el perfil anterior:
            // se abandona y se relee el fichero con el nuevo.
            self.job = None;
            if let Some(path) = self.current_file.clone() {
                self.reload(&path);
                return;
            }
        }
        if self.store.len() >= self.bg_reparse_rows {
            // Muchas filas: se re-parsean en segundo plano y llegan por lotes.
            let (base, overflow) = self.store.take_rows();
            let total = (base.len() + overflow.len()) as u64;
            self.job = Some(Job {
                kind: JobKind::Reparse,
                rx: loader::spawn_reparse(base, overflow, self.compiled.clone()),
                total,
                done: 0,
                applied: true,
                pending_before: Vec::new(),
            });
            self.update_job_status();
        } else {
            // Re-parsea sin releer disco. Conserva la línea a medias
            // (`pending`): vaciar el store la perdía y su final llegaba como
            // fila rota.
            self.store.reparse_with(&self.compiled);
        }
        self.on_data_replaced();
    }

    // ---------- filtros ----------

    /// Llamar tras cada edición del filtro (tecleo, combo, checkbox).
    /// Aplica debounce: el recálculo real ocurre 150ms después de la última tecla.
    pub fn mark_filter_changed(&mut self) {
        self.filter_rev += 1;
        self.filter_edit_at = Some(Instant::now());
    }

    /// Aplica el filtro pendiente si ya cumplió el debounce. Devuelve true si
    /// hay que volver a despertar para aplicarlo más tarde.
    pub fn flush_filter_debounce(&mut self) -> bool {
        if self.filter_rev == self.applied_filter_rev {
            return false;
        }
        let due = self
            .filter_edit_at
            .map(|t| t.elapsed() >= FILTER_DEBOUNCE)
            .unwrap_or(true);
        if due {
            self.recompile_filter();
            self.restart_filter();
            false
        } else {
            true
        }
    }

    /// Tiempo restante de debounce (para programar el repintado).
    pub fn debounce_remaining(&self) -> Option<Duration> {
        if self.filter_rev == self.applied_filter_rev {
            return None;
        }
        self.filter_edit_at
            .map(|t| FILTER_DEBOUNCE.saturating_sub(t.elapsed()))
    }

    /// Compila el filtro editado; el error del regex de búsqueda, si lo hay,
    /// queda en `query_error`.
    fn recompile_filter(&mut self) {
        let (active, error) = CompiledFilter::new(&self.filter, self.compiled.level_column());
        self.active = active;
        self.query_error = error;
        self.applied_filter_rev = self.filter_rev;
        self.filter_edit_at = None;
    }

    /// Las filas se reemplazaron (carga, recarga, reparseo): los índices
    /// anteriores ya no valen. Reinicia selección, niveles y filtro.
    fn on_data_replaced(&mut self) {
        self.selected_cell = None;
        self.levels.clear();
        self.levels_upto = 0;
        self.clamp_pending = true;
        self.visible = Visible::Indices(Vec::new());
        self.restart_filter();
    }

    /// Rehace `visible` desde cero con el filtro vigente. Con muchas filas lo
    /// calcula el worker sin copiarlas ni bloquear la UI (mientras, se sigue
    /// mostrando el resultado anterior); con pocas, se hace en el acto.
    fn restart_filter(&mut self) {
        self.in_flight = None;
        if self.active.is_empty() {
            self.visible = Visible::All;
            self.filter_upto = self.store.len();
            return;
        }
        self.filter_upto = 0;
        if self.store.len() > SYNC_FILTER_ROWS && !self.worker_dead {
            let req = WorkerReq {
                rows: self.store.snapshot(),
                epoch: self.store.epoch,
                filter_rev: self.applied_filter_rev,
                filter: self.active.clone(),
            };
            if self.fw_tx.send(req).is_ok() {
                self.in_flight = Some((self.store.epoch, self.applied_filter_rev));
                return;
            }
            // El worker murió: se filtra por tramos en la UI (`advance`).
            self.worker_dead = true;
        }
        self.visible = Visible::Indices(Vec::new());
        if self.store.len() <= SYNC_FILTER_ROWS {
            self.advance_filter(Instant::now(), Duration::MAX);
        }
    }

    /// Recoge resultados del worker; acepta solo el recálculo que se espera.
    pub fn drain_worker_results(&mut self) {
        loop {
            match self.fw_rx.try_recv() {
                Ok(res) => {
                    if self.in_flight == Some((res.epoch, res.filter_rev)) {
                        self.in_flight = None;
                        self.visible = Visible::Indices(res.indices);
                        // Las filas llegadas después las filtra `advance`.
                        self.filter_upto = res.covered;
                    }
                    // Si no coincide, es obsoleto: ya se pidió otro recálculo.
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    // El worker murió: se filtra por tramos en la UI.
                    self.worker_dead = true;
                    if self.in_flight.take().is_some() {
                        self.visible = Visible::Indices(Vec::new());
                        self.filter_upto = 0;
                    }
                    break;
                }
            }
        }
        // Si el worker soltó las filas, las llegadas mientras vuelven al Vec
        // compartido.
        self.store.compact();
    }

    /// Trabajo incremental por frame sobre las filas aún sin procesar
    /// (appends, lotes de una carga o lo que quedó tras un recálculo del
    /// worker): cuenta niveles y aplica el filtro vigente hasta agotar
    /// `budget`. Devuelve si queda trabajo pendiente.
    pub fn advance(&mut self, budget: Duration) -> bool {
        let start = Instant::now();
        let len = self.store.len();
        // 1. Niveles (no dependen del filtro).
        let level_col = self.compiled.level_column();
        while self.levels_upto < len && start.elapsed() < budget {
            let end = (self.levels_upto + ADVANCE_CHUNK).min(len);
            if let Some(col) = level_col {
                for i in self.levels_upto..end {
                    if let Some(row) = self.store.row(i) {
                        self.levels.add(row.cell(col));
                    }
                }
            }
            self.levels_upto = end;
        }
        if self.clamp_pending && self.levels_upto == len && self.job.is_none() {
            self.clamp_pending = false;
            self.clamp_level_filter();
        }
        // 2. Filtro.
        self.advance_filter(start, budget);
        self.levels_upto < self.store.len() || self.filter_pending()
    }

    /// Aplica el filtro vigente a las filas desde `filter_upto` hasta agotar
    /// el presupuesto (salvo que se espere un recálculo del worker).
    fn advance_filter(&mut self, start: Instant, budget: Duration) {
        if self.in_flight.is_some() {
            return;
        }
        let len = self.store.len();
        match &mut self.visible {
            Visible::All => self.filter_upto = len,
            Visible::Indices(indices) => {
                while self.filter_upto < len && start.elapsed() < budget {
                    let end = (self.filter_upto + ADVANCE_CHUNK).min(len);
                    for i in self.filter_upto..end {
                        if self.store.row(i).is_some_and(|r| self.active.matches(r)) {
                            indices.push(i);
                        }
                    }
                    self.filter_upto = end;
                }
            }
        }
    }

    fn filter_pending(&self) -> bool {
        self.in_flight.is_none()
            && matches!(self.visible, Visible::Indices(_))
            && self.filter_upto < self.store.len()
    }

    /// Si el nivel elegido ya no existe en los datos (p. ej. tras cambiar de
    /// perfil), lo limpia. Solo al terminar de contar tras reemplazar datos.
    fn clamp_level_filter(&mut self) {
        if let Some(lvl) = &self.filter.level
            && !self.levels.contains(lvl)
        {
            self.filter.level = None;
            self.filter_rev += 1;
            self.recompile_filter();
            self.restart_filter();
        }
    }

    /// ¿Hay filtrado pendiente? Para mostrar "Filtrando…" y repintar.
    pub fn is_filtering(&self) -> bool {
        self.in_flight.is_some()
            || self.filter_rev != self.applied_filter_rev
            || self.filter_pending()
    }

    /// Número de filas visibles (todas, si no hay filtro).
    pub fn visible_len(&self) -> usize {
        match &self.visible {
            Visible::All => self.store.len(),
            Visible::Indices(v) => v.len(),
        }
    }

    /// Índice en el store de la fila visible `i`.
    pub fn visible_row(&self, i: usize) -> Option<usize> {
        match &self.visible {
            Visible::All => (i < self.store.len()).then_some(i),
            Visible::Indices(v) => v.get(i).copied(),
        }
    }

    // ---------- vaciar el archivo ----------

    /// Vacía el archivo en disco (lo deja en 0 bytes) y recarga la pestaña.
    /// Falla, sin tocar nada, si el archivo no se puede escribir o si otro
    /// proceso lo tiene abierto sin permitir escrituras (Windows).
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
            Err(e) => self.status = truncate_error(&path, &e),
        }
    }

    // ---------- copiar / exportar ----------

    /// Texto de la celda seleccionada (o línea raw si es la columna `#`).
    pub fn selected_text(&self) -> Option<String> {
        let (si, ci) = self.selected_cell?;
        let row = self.store.row(si)?;
        let text = if ci == usize::MAX {
            row.raw()
        } else {
            row.cell(ci)
        };
        Some(text.to_string())
    }

    /// Copia `text` y muestra `status_key` (literal) en la barra de estado.
    pub fn copy_to_clipboard(&mut self, ctx: &egui::Context, text: String, status_key: &str) {
        ctx.copy_text(text);
        self.status = t(status_key);
    }

    pub fn export_tsv(&mut self) {
        let n = self.visible_len();
        if n == 0 {
            self.status = t("status.nothing_export");
            return;
        }
        if n > 100_000 {
            let ans = rfd::MessageDialog::new()
                .set_title(t("dlg.export_title"))
                .set_description(tf("dlg.export_many", &[&n]))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if ans != rfd::MessageDialogResult::Yes {
                return;
            }
        }
        let Some(dest) = rfd::FileDialog::new()
            .add_filter("TSV", &["tsv"])
            .set_file_name(t("dlg.export_file"))
            .save_file()
        else {
            return;
        };
        let rows = (0..n)
            .filter_map(|i| self.visible_row(i))
            .filter_map(|idx| Some((idx, self.store.row(idx)?)));
        match Self::write_tsv(&dest, &self.compiled.columns, rows) {
            Ok(n) => self.status = tf("status.exported", &[&n, &dest.display()]),
            Err(e) => self.status = tf("status.export_error", &[&e]),
        }
    }

    /// Escribe `rows` (índice en el store, fila) como TSV con cabecera.
    pub fn write_tsv<'a>(
        dest: &Path,
        columns: &[String],
        rows: impl Iterator<Item = (usize, &'a Row)>,
    ) -> std::io::Result<usize> {
        use std::io::Write as _;
        fn clean(s: &str) -> String {
            s.replace(['\t', '\r', '\n'], " ")
        }
        let f = std::fs::File::create(dest)?;
        let mut w = std::io::BufWriter::with_capacity(256 * 1024, f);
        writeln!(w, "#\t{}", columns.join("\t"))?;
        let mut written = 0;
        for (idx, r) in rows {
            write!(w, "{}\t", idx + 1)?;
            for (ci, c) in r.cells().enumerate() {
                if ci > 0 {
                    write!(w, "\t")?;
                }
                write!(w, "{}", clean(c))?;
            }
            writeln!(w)?;
            written += 1;
        }
        w.flush()?;
        Ok(written)
    }
}

/// Mensaje legible de por qué no se pudo vaciar `path`.
fn truncate_error(path: &Path, e: &std::io::Error) -> String {
    // Windows: ERROR_SHARING_VIOLATION (32) / ERROR_LOCK_VIOLATION (33).
    let locked = cfg!(windows) && matches!(e.raw_os_error(), Some(32) | Some(33));
    if locked {
        tf("status.truncate_locked", &[&path.display()])
    } else if e.kind() == std::io::ErrorKind::PermissionDenied {
        tf("status.truncate_readonly", &[&path.display()])
    } else {
        tf("status.truncate_error", &[&path.display(), e])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_line;

    fn notifier() -> FileNotifier {
        let (tx, _rx) = crossbeam_channel::unbounded();
        FileNotifier::new(tx, egui::Context::default())
    }

    fn generic_tab() -> Tab {
        Tab::new(profile::compile_profile(&profile::builtin_profiles()[0]).unwrap())
    }

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("logviewer_test_tab_{name}"))
    }

    fn append(p: &Path, bytes: &[u8]) {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(p).unwrap();
        f.write_all(bytes).unwrap();
    }

    /// Hace lo que la app hace cada frame hasta que no quede trabajo.
    fn settle(tab: &mut Tab) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            tab.drain_worker_results();
            let loading = tab.pump_job(Duration::MAX);
            let pending = tab.advance(Duration::MAX);
            let debounce = tab.flush_filter_debounce();
            if !loading && !pending && !debounce && !tab.is_filtering() {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "la pestaña no termina: {}",
                tab.status
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn visible_raws(tab: &Tab) -> Vec<String> {
        (0..tab.visible_len())
            .map(|i| {
                tab.store
                    .row(tab.visible_row(i).unwrap())
                    .unwrap()
                    .raw()
                    .to_string()
            })
            .collect()
    }

    fn apply_filter_now(tab: &mut Tab) {
        tab.mark_filter_changed();
        tab.filter_edit_at = None; // sin esperar el debounce
        tab.flush_filter_debounce();
    }

    #[test]
    fn profile_change_keeps_partial_line() {
        let p = tmp("partial.log");
        std::fs::write(
            &p,
            b"2026-01-01 00:00:00 INFO a\n2026-01-01 00:00:01 INFO pa",
        )
        .unwrap();
        let mut tab = generic_tab();
        tab.open_file(p.clone(), &notifier());
        assert_eq!(tab.store.len(), 1);
        tab.custom_pattern = r"^(?P<msg>.*)$".to_string();
        tab.apply_custom_pattern();
        assert!(tab.regex_error.is_none());
        // Llega el final de la línea que estaba a medias al cambiar de perfil.
        append(&p, b"rtial\n");
        tab.poll_file_changes();
        assert_eq!(tab.store.len(), 2);
        assert_eq!(
            tab.store.row(1).unwrap().raw(),
            "2026-01-01 00:00:01 INFO partial"
        );
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn rotation_to_bigger_file_reloads() {
        let p = tmp("rotate.log");
        std::fs::write(
            &p,
            b"2026-01-01 00:00:00 INFO old 1\n2026-01-01 00:00:00 INFO old 2\n",
        )
        .unwrap();
        let mut tab = generic_tab();
        tab.open_file(p.clone(), &notifier());
        assert_eq!(tab.store.len(), 2);
        // Rotado: el fichero nuevo ya es más grande que lo leído.
        let new: String = (0..5)
            .map(|i| format!("2026-01-02 00:00:00 WARNING new {i}\n"))
            .collect();
        std::fs::write(&p, new).unwrap();
        tab.poll_file_changes();
        assert_eq!(tab.store.len(), 5);
        assert!(tab.store.row(0).unwrap().raw().ends_with("new 0"));
        assert!((0..tab.visible_len()).all(|i| tab.visible_row(i).is_some_and(|r| r < 5)));
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn worker_filter_covers_rows_appended_meanwhile() {
        let p = tmp("worker.log");
        let n = SYNC_FILTER_ROWS + 20_000;
        let lines: String = (0..n)
            .map(|i| {
                let level = if i % 3 == 0 { "ERROR" } else { "INFO" };
                format!("2026-01-01 00:00:00 {level} n{i}\n")
            })
            .collect();
        std::fs::write(&p, lines).unwrap();
        let mut tab = generic_tab();
        tab.open_file(p.clone(), &notifier());
        settle(&mut tab);
        tab.filter.level = Some("ERROR".to_string());
        apply_filter_now(&mut tab);
        assert!(tab.in_flight.is_some(), "con muchas filas filtra el worker");
        // Llegan líneas mientras el worker calcula: no deben perderse.
        append(
            &p,
            b"2026-01-01 00:00:01 ERROR nueva\n2026-01-01 00:00:01 INFO otra\n",
        );
        tab.poll_file_changes();
        settle(&mut tab);
        let expected: Vec<usize> = (0..tab.store.len())
            .filter(|&i| tab.store.row(i).unwrap().cell(1) == "ERROR")
            .collect();
        let got: Vec<usize> = (0..tab.visible_len())
            .map(|i| tab.visible_row(i).unwrap())
            .collect();
        assert_eq!(got.len(), n.div_ceil(3) + 1);
        assert_eq!(got, expected);
        assert_eq!(
            visible_raws(&tab).last().unwrap(),
            "2026-01-01 00:00:01 ERROR nueva"
        );
        // Quitar el filtro vuelve a mostrar todo sin recalcular.
        tab.filter.level = None;
        apply_filter_now(&mut tab);
        assert_eq!(tab.visible_len(), tab.store.len());
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn levels_are_counted_incrementally() {
        let p = tmp("levels.log");
        std::fs::write(
            &p,
            b"2026-01-01 00:00:00 INFO a\n2026-01-01 00:00:00 ERROR b\n  at stack\n",
        )
        .unwrap();
        let mut tab = generic_tab();
        tab.open_file(p.clone(), &notifier());
        settle(&mut tab);
        let count = |tab: &mut Tab, level: &str| {
            tab.levels
                .sorted()
                .iter()
                .find(|(l, _)| l == level)
                .map(|(_, n)| *n)
        };
        assert_eq!(count(&mut tab, "INFO"), Some(1));
        assert_eq!(count(&mut tab, crate::filter::EMPTY_LEVEL), Some(1));
        append(
            &p,
            b"2026-01-01 00:00:01 WARNING c\n2026-01-01 00:00:01 INFO d\n",
        );
        tab.poll_file_changes();
        settle(&mut tab);
        assert_eq!(count(&mut tab, "WARNING"), Some(1));
        assert_eq!(count(&mut tab, "INFO"), Some(2));
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn profile_without_level_clears_level_filter() {
        let p = tmp("clamp.log");
        std::fs::write(
            &p,
            b"2026-01-01 00:00:00 ERROR a\n2026-01-01 00:00:00 INFO b\n",
        )
        .unwrap();
        let mut tab = generic_tab();
        tab.open_file(p.clone(), &notifier());
        settle(&mut tab);
        tab.filter.level = Some("ERROR".to_string());
        apply_filter_now(&mut tab);
        assert_eq!(tab.visible_len(), 1);
        tab.custom_pattern = r"^(?P<msg>.*)$".to_string();
        tab.apply_custom_pattern();
        settle(&mut tab);
        assert_eq!(tab.filter.level, None);
        assert_eq!(tab.visible_len(), 2);
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn background_load_and_append_match_sync_semantics() {
        let p = tmp("bg.log");
        std::fs::write(
            &p,
            b"2026-01-01 00:00:00 INFO a\n2026-01-01 00:00:00 INFO b\n2026-01-01 00:00:00 INFO pa",
        )
        .unwrap();
        let mut tab = generic_tab();
        tab.bg_read_bytes = 1; // todo en segundo plano
        tab.open_file(p.clone(), &notifier());
        assert!(tab.is_loading());
        settle(&mut tab);
        assert_eq!(tab.store.len(), 2, "la línea a medias no se muestra");
        assert_eq!(tab.file_len, std::fs::metadata(&p).unwrap().len());
        append(&p, b"rcial\n2026-01-01 00:00:01 WARNING c\n");
        tab.poll_file_changes();
        assert!(tab.is_loading(), "delta ≥ umbral: en segundo plano");
        settle(&mut tab);
        assert_eq!(
            visible_raws(&tab),
            [
                "2026-01-01 00:00:00 INFO a",
                "2026-01-01 00:00:00 INFO b",
                "2026-01-01 00:00:00 INFO parcial",
                "2026-01-01 00:00:01 WARNING c",
            ]
        );
        assert_eq!(tab.file_len, std::fs::metadata(&p).unwrap().len());
        // Rotado a un fichero mayor: se detecta y se recarga en segundo plano.
        let new: String = (0..6)
            .map(|i| format!("2026-01-02 00:00:00 ERROR otro {i}\n"))
            .collect();
        std::fs::write(&p, new).unwrap();
        tab.poll_file_changes();
        settle(&mut tab);
        assert_eq!(tab.store.len(), 6);
        assert!(visible_raws(&tab)[0].ends_with("otro 0"));
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn background_reparse_keeps_partial_line_and_filter() {
        let p = tmp("bg_reparse.log");
        std::fs::write(
            &p,
            b"2026-01-01 00:00:00 INFO a\n2026-01-01 00:00:00 ERROR b\n2026-01-01 00:00:00 INFO pa",
        )
        .unwrap();
        let mut tab = generic_tab();
        tab.bg_reparse_rows = 1; // reparseo siempre en segundo plano
        tab.open_file(p.clone(), &notifier());
        tab.filter.query = "error".to_string();
        apply_filter_now(&mut tab);
        tab.custom_pattern = r"^(?P<ts>\S+ \S+) (?P<msg>.*)$".to_string();
        tab.apply_custom_pattern();
        assert!(tab.is_loading());
        settle(&mut tab);
        assert_eq!(tab.compiled.columns, ["ts", "msg"]);
        assert_eq!(visible_raws(&tab), ["2026-01-01 00:00:00 ERROR b"]);
        assert_eq!(tab.store.row(0).unwrap().cell(1), "INFO a");
        append(&p, b"rcial error\n");
        tab.poll_file_changes();
        settle(&mut tab);
        assert_eq!(visible_raws(&tab).len(), 2);
        assert_eq!(tab.store.row(2).unwrap().cell(1), "INFO parcial error");
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn current_profile_detects_custom_regex_and_duplicates() {
        let mut profiles = profile::builtin_profiles();
        let mut tab = generic_tab();
        assert_eq!(tab.current_profile(&profiles), Some(0));
        tab.custom_pattern = r"^(?P<msg>.*)$".to_string();
        tab.apply_custom_pattern();
        assert_eq!(tab.current_profile(&profiles), None, "regex propio");
        // Dos perfiles con el mismo patrón: manda el seleccionado.
        profiles.push(LogProfile {
            name: "Copia".to_string(),
            pattern: profiles[0].pattern.clone(),
        });
        let copy = profiles.len() - 1;
        tab.selected_profile = copy;
        tab.apply_selected_profile(&profiles);
        assert_eq!(tab.current_profile(&profiles), Some(copy));
        // Si el seleccionado no es el del patrón en uso, el primero que coincida.
        tab.selected_profile = 3;
        assert_eq!(tab.current_profile(&profiles), Some(0));
    }

    #[test]
    fn tabs_get_distinct_uids() {
        assert_ne!(generic_tab().uid, generic_tab().uid);
    }

    #[test]
    fn tsv_export_writes_header_and_sanitizes_cells() {
        let c = profile::compile_profile(&LogProfile {
            name: "t".to_string(),
            pattern: r"^(?P<level>\w+) (?P<msg>.*)$".to_string(),
        })
        .unwrap();
        let columns = c.columns.clone();
        let rows = [
            parse_line("INFO hola\tmundo".to_string(), &c),
            parse_line("ERROR línea\rpartida".to_string(), &c),
        ];
        let dest = std::env::temp_dir().join("logviewer_test_export.tsv");
        let n = Tab::write_tsv(&dest, &columns, rows.iter().enumerate()).unwrap();
        assert_eq!(n, 2);
        let content = std::fs::read_to_string(&dest).unwrap();
        assert!(content.starts_with("#\tlevel\tmsg\n"));
        assert!(content.contains("hola mundo"), "el tabulador debe sanearse");
        for (i, line) in content.lines().enumerate() {
            assert_eq!(
                line.matches('\t').count(),
                2,
                "línea {i} con tabs internos sin sanear"
            );
        }
        assert_eq!(content.lines().count(), 3, "sin saltos internos");
        std::fs::remove_file(&dest).ok();
    }

    #[test]
    fn truncate_empties_the_file_and_reloads() {
        let p = tmp("truncate.log");
        std::fs::write(&p, b"2026-01-01 00:00:00 INFO a\n2026-01-01 00:00:00 INFO b\n").unwrap();
        let mut tab = generic_tab();
        tab.open_file(p.clone(), &notifier());
        assert_eq!(tab.store.len(), 2);
        tab.truncate_file();
        assert_eq!(std::fs::metadata(&p).unwrap().len(), 0);
        assert_eq!(tab.store.len(), 0);
        // Solo lectura: no se toca y se explica.
        std::fs::write(&p, b"x\n").unwrap();
        let mut perms = std::fs::metadata(&p).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&p, perms.clone()).unwrap();
        tab.truncate_file();
        assert_eq!(std::fs::metadata(&p).unwrap().len(), 2);
        assert_eq!(tab.status, tf("status.truncate_readonly", &[&p.display()]));
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(&p, perms).unwrap();
        std::fs::remove_file(&p).ok();
    }
}
