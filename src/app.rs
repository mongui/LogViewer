use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;

use crate::favorites::{self, FavNode, Favorite, FavoritesFile};
use crate::i18n::{self, t, tf};
use crate::icons;
use crate::style;
use crate::profile::{self, LogProfile};
use crate::settings::{self, SavedTab, Settings};
use crate::tab::Tab;
use crate::watcher::FileNotifier;
use crate::window_state;

/// Payload del drag & drop del árbol de favoritos: id del nodo arrastrado.
#[derive(Debug, Clone)]
struct FavDrag {
    id: u64,
}

/// Fracción vertical (0.0 arriba, 1.0 abajo) del punto de soltado dentro
/// del rectángulo de la fila destino. Decide antes/después/dentro.
fn drop_fraction(ctx: &egui::Context, rect: &egui::Rect) -> f32 {
    ctx.pointer_interact_pos()
        .map(|pos| (pos.y - rect.top()) / rect.height().max(1.0))
        .unwrap_or(0.5)
}

/// Marca dónde caería el nodo arrastrado: una línea arriba/abajo de la fila
/// (ordenar) o un recuadro (dentro de una carpeta). Sin fondo en la fila.
fn paint_drop_hint(ui: &egui::Ui, rect: egui::Rect, frac: f32, folder: bool) {
    let stroke = egui::Stroke::new(2.0, ui.visuals().selection.stroke.color);
    let painter = ui.painter();
    if folder && (0.33..=0.66).contains(&frac) {
        painter.rect_stroke(rect, 4.0, stroke, egui::StrokeKind::Inside);
    } else {
        let y = if frac < if folder { 0.33 } else { 0.5 } {
            rect.top()
        } else {
            rect.bottom()
        };
        painter.hline(rect.x_range(), y, stroke);
    }
}

/// Acción pedida desde el menú contextual o el teclado de una fila.
enum FavAction {
    None,
    Open,
    Rename,
    Remove,
}

/// Estado de la modal "Gestionar perfiles".
#[derive(Default)]
struct ProfileManager {
    open: bool,
    /// Perfil de la lista que se está editando; `None` = uno nuevo sin guardar.
    selected: Option<usize>,
    name: String,
    pattern: String,
    /// Resultado del último guardado: (ok, mensaje).
    msg: Option<(bool, String)>,
}

pub struct LogViewerApp {
    /// Perfiles regex (lista compartida, persistida en profiles.json).
    profiles: Vec<LogProfile>,

    /// Pestañas abiertas + índice activo.
    tabs: Vec<Tab>,
    active_tab: usize,

    favorites: FavoritesFile,
    /// Nodo seleccionado del árbol (id). Vale para logs y carpetas.
    fav_selected: Option<u64>,
    renaming: Option<u64>,
    rename_buf: String,
    /// Modal "Nueva carpeta" visible.
    show_folder_modal: bool,
    profile_manager: ProfileManager,
    /// Arrastre en curso en el árbol (id) + etiqueta para la vista previa.
    /// El payload solo se arma tras mover >12px: así el doble click no se
    /// convierte en arrastre por el tembleque del ratón.
    fav_dragging: Option<u64>,
    fav_drag_label: String,
    /// Pulsación en curso sobre una fila: (id, posición inicial).
    fav_press: Option<(u64, egui::Pos2)>,
    /// Rectángulo del panel de favoritos en el último frame (`None` si está
    /// oculto) y si la última pulsación cayó dentro: F2/Supr solo actúan
    /// sobre el árbol en ese caso (no al pulsarlas con el foco en la tabla).
    fav_panel_rect: Option<egui::Rect>,
    fav_tree_active: bool,
    /// Nodo pendiente de confirmar en la modal "Quitar de favoritos".
    confirm_remove: Option<u64>,
    /// Pestaña (uid) cuyo archivo se va a vaciar, pendiente de confirmar.
    confirm_truncate: Option<u64>,

    /// Pausa global de todos los tails.
    paused: bool,
    /// Preferencias y sesión (idioma, pestañas abiertas…); `settings.json`.
    settings: Settings,

    /// Avisos del watcher (compartido: todos los watchers escriben aquí).
    notifier: FileNotifier,
    notify_rx: Receiver<()>,
    last_poll: Instant,
    /// Guardado del tamaño de ventana: último instante + último valor.
    last_win_save: Instant,
    saved_win: Option<(f32, f32, bool)>,
}

impl LogViewerApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::icons::install(&cc.egui_ctx);
        crate::style::apply(&cc.egui_ctx);
        let settings = settings::load_settings();
        i18n::set_language(&settings.language);
        let profiles = profile::load_profiles(&settings.deleted_builtins);
        let first = settings
            .default_profile
            .as_ref()
            .and_then(|name| profiles.iter().position(|p| &p.name == name))
            .unwrap_or(0);
        let compiled =
            profile::compile_profile(&profiles[first]).expect("default profile must compile");
        let (tx, rx) = crossbeam_channel::unbounded();
        let mut app = Self {
            profiles,
            tabs: vec![{
                let mut tab = Tab::new(compiled);
                tab.selected_profile = first;
                tab
            }],
            active_tab: 0,
            favorites: favorites::load_favorites(),
            fav_selected: None,
            renaming: None,
            rename_buf: String::new(),
            show_folder_modal: false,
            profile_manager: ProfileManager::default(),
            fav_dragging: None,
            fav_drag_label: String::new(),
            fav_press: None,
            fav_panel_rect: None,
            fav_tree_active: false,
            confirm_remove: None,
            confirm_truncate: None,
            paused: false,
            settings,
            notifier: FileNotifier::new(tx, cc.egui_ctx.clone()),
            notify_rx: rx,
            last_poll: Instant::now(),
            last_win_save: Instant::now(),
            saved_win: None,
        };
        app.restore_session();
        app
    }

    fn active_tab(&self) -> &Tab {
        &self.tabs[self.active_tab]
    }

    fn active_tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active_tab]
    }

    // ---------- sesión ----------

    /// Reabre las pestañas que quedaron abiertas al cerrar (las que ya no
    /// existen en disco se omiten).
    fn restore_session(&mut self) {
        let saved = self.settings.tabs.clone();
        let active = self.settings.active_tab;
        let mut opened = 0;
        let mut new_active = 0;
        for (i, st) in saved.iter().enumerate() {
            let path = PathBuf::from(&st.path);
            if !path.is_file() {
                continue;
            }
            if opened > 0 {
                self.spawn_tab_like_active();
            }
            let idx = self.active_tab;
            let fav_id = st.fav_id.filter(|id| self.favorites.favorite(*id).is_some());
            self.tabs[idx].open_fav_id = fav_id;
            let profiles = &self.profiles;
            self.tabs[idx].apply_pattern_string(profiles, &st.pattern);
            let notifier = self.notifier.clone();
            self.tabs[idx].open_file(path, &notifier);
            self.load_hidden_columns(idx);
            if i == active {
                new_active = idx;
            }
            opened += 1;
        }
        self.active_tab = new_active.min(self.tabs.len() - 1);
    }

    /// Estado actual para `settings.json` (pestañas con archivo abierto).
    fn session_snapshot(&self) -> Settings {
        let mut s = self.settings.clone();
        s.tabs.clear();
        s.active_tab = 0;
        for (i, tab) in self.tabs.iter().enumerate() {
            let Some(path) = &tab.current_file else {
                continue;
            };
            if i == self.active_tab {
                s.active_tab = s.tabs.len();
            }
            s.tabs.push(SavedTab {
                path: path.to_string_lossy().to_string(),
                pattern: tab.compiled.pattern.clone(),
                fav_id: tab.open_fav_id,
            });
        }
        s
    }

    /// Guarda `settings.json` si la sesión cambió.
    fn save_session_if_changed(&mut self) {
        let snap = self.session_snapshot();
        if snap != self.settings {
            settings::save_settings(&snap);
            self.settings = snap;
        }
    }

    // ---------- pestañas ----------

    /// Crea una pestaña vacía que hereda el regex de la activa y la activa.
    fn spawn_tab_like_active(&mut self) {
        let i = self.active_tab;
        let mut nt = Tab::new(self.tabs[i].compiled.clone());
        nt.selected_profile = self.tabs[i].selected_profile;
        self.tabs.push(nt);
        self.active_tab = self.tabs.len() - 1;
    }

    /// Cierra la pestaña idx. Nunca deja cero pestañas: al cerrar la última
    /// la sustituye por una vacía.
    fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            let compiled = self.tabs[0].compiled.clone();
            self.tabs[0] = Tab::new(compiled);
            self.active_tab = 0;
            return;
        }
        self.tabs.remove(idx);
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        } else if idx < self.active_tab {
            self.active_tab -= 1;
        }
    }

    /// Abre una ruta: reutiliza la pestaña activa si está vacía, si no crea
    /// una nueva heredando el regex. `fav_id` aplica además su patrón guardado.
    fn open_path(&mut self, path: PathBuf, fav_id: Option<u64>) {
        let pattern = fav_id
            .and_then(|id| self.favorites.favorite(id))
            .map(|f| f.pattern.clone())
            // Vacío = favorito sin perfil asignado: se usa el perfil por defecto.
            .filter(|p| !p.is_empty());
        let reuse = self.tabs.get(self.active_tab).map(|t| t.is_empty()).unwrap_or(true);
        if !reuse {
            self.spawn_tab_like_active();
        }
        let i = self.active_tab;
        self.fav_selected = fav_id;
        self.tabs[i].open_fav_id = fav_id;
        if let Some(p) = pattern {
            let profiles = &self.profiles;
            self.tabs[i].apply_pattern_string(profiles, &p);
        } else if let Some(idx) = self.default_profile_index() {
            // Sin regex propio (no es un favorito): el perfil por defecto.
            if self.tabs[i].current_profile(&self.profiles) != Some(idx) {
                let profiles = &self.profiles;
                self.tabs[i].selected_profile = idx;
                self.tabs[i].apply_selected_profile(profiles);
            }
        }
        let notifier = self.notifier.clone();
        self.tabs[i].open_file(path, &notifier);
        self.load_hidden_columns(i);
    }

    /// Índice del perfil por defecto, si hay uno y sigue existiendo.
    fn default_profile_index(&self) -> Option<usize> {
        let name = self.settings.default_profile.as_ref()?;
        self.profiles.iter().position(|p| &p.name == name)
    }

    /// Marca (o desmarca, con `None`) el perfil `idx` como perfil por defecto.
    fn set_default_profile(&mut self, idx: Option<usize>) {
        self.settings.default_profile = idx
            .and_then(|i| self.profiles.get(i))
            .map(|p| p.name.clone());
        settings::save_settings(&self.settings);
    }

    /// Abre un favorito aplicando el regex guardado con él.
    fn open_favorite(&mut self, id: u64) {
        let path = match self.favorites.favorite(id) {
            Some(f) => f.path_buf(),
            None => return,
        };
        self.open_path(path, Some(id));
    }

    fn open_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(t("dlg.logs"), &["log", "txt", "out", "err"])
            .add_filter(t("dlg.all"), &["*"])
            .pick_file()
        {
            self.open_path(path, None);
        }
    }

    /// Sincroniza el regex guardado del favorito abierto en la pestaña `i`
    /// (si lo hay) tras cambiar de perfil/patrón. `assign`: el usuario eligió
    /// ese perfil para el log, así que queda asignado; si no (p. ej. se editó
    /// el perfil en el gestor), solo se actualizan favoritos ya asignados.
    fn sync_fav_pattern(&mut self, i: usize, assign: bool) {
        let (fid, pat) = match self.tabs.get(i) {
            Some(t) => match t.open_fav_id {
                Some(fid) => (fid, t.compiled.pattern.clone()),
                None => return,
            },
            None => return,
        };
        let mut changed = false;
        if let Some(FavNode::Log { favorite, .. }) = self.favorites.find_mut(fid) {
            if favorite.pattern != pat && (assign || !favorite.pattern.is_empty()) {
                favorite.pattern = pat;
                changed = true;
            }
        }
        if changed {
            favorites::save_favorites(&self.favorites);
        }
    }

    /// Aplica el perfil seleccionado de la lista a la pestaña activa.
    fn active_apply_selected(&mut self) {
        let i = self.active_tab;
        let profiles = &self.profiles;
        self.tabs[i].apply_selected_profile(profiles);
        self.sync_fav_pattern(i, true);
    }

    /// Aplica el regex custom de la pestaña activa.
    fn active_apply_custom(&mut self) {
        let i = self.active_tab;
        self.tabs[i].apply_custom_pattern();
        self.sync_fav_pattern(i, true);
    }

    // ---------- favoritos: altas ----------

    fn add_favorite_dialog(&mut self) {
        if let Some(paths) = rfd::FileDialog::new().pick_files() {
            let mut added = 0;
            for path in &paths {
                let before = self.favorites.count_logs();
                self.add_favorite(path);
                if self.favorites.count_logs() > before {
                    added += 1;
                }
            }
            if paths.len() > 1 {
                self.active_tab_mut().status = tf("fav.added_many", &[&added, &paths.len()]);
            }
        }
    }

    /// Carpeta destino para altas: carpeta seleccionada, o padre del log
    /// seleccionado, o raíz (`None`).
    fn fav_add_target(&self) -> Option<u64> {
        let sel = self.fav_selected?;
        match self.favorites.find(sel) {
            Some(FavNode::Folder { .. }) => Some(sel),
            Some(FavNode::Log { .. }) => self.favorites.locate(sel)?.0,
            None => None,
        }
    }

    fn add_favorite(&mut self, path: &Path) {
        if self.favorites.contains_path(path) {
            self.active_tab_mut().status = t("fav.already");
            return;
        }
        // Sin perfil asignado: se abrirá con el perfil por defecto hasta que el
        // usuario le elija uno (ver `sync_fav_pattern`).
        let target = self.fav_add_target();
        let id = self.favorites.alloc_id();
        self.favorites.push_into(
            target,
            FavNode::Log {
                id,
                favorite: Favorite::new(path, ""),
            },
        );
        self.fav_selected = Some(id);
        favorites::save_favorites(&self.favorites);
        self.active_tab_mut().status = tf("fav.added", &[&path.display()]);
    }

    fn add_folder_named(&mut self, name: &str) {
        let target = self.fav_add_target();
        let id = self.favorites.alloc_id();
        self.favorites.push_into(
            target,
            FavNode::Folder {
                id,
                name: name.to_string(),
                collapsed: false,
                children: Vec::new(),
            },
        );
        self.fav_selected = Some(id);
        self.renaming = None;
        favorites::save_favorites(&self.favorites);
        self.active_tab_mut().status = tf("fav.folder_created", &[&name]);
    }

    /// Pide confirmación antes de quitar el nodo (ver modal en `ui`).
    fn request_remove_favorite(&mut self, id: u64) {
        self.fav_selected = Some(id);
        self.renaming = None;
        self.confirm_remove = Some(id);
    }

    /// Quita el nodo (con todo su subárbol si es carpeta). Solo tras confirmar.
    fn remove_favorite(&mut self, id: u64) {
        if let Some(node) = self.favorites.remove(id) {
            let msg = tf("fav.removed", &[&node.label()]);
            self.active_tab_mut().status = msg;
            // Si alguna pestaña tenía abierto ese favorito (o un log de la
            // carpeta quitada), desvincula.
            for tab in &mut self.tabs {
                if tab.open_fav_id.is_some_and(|fid| node.contains(fid)) {
                    tab.open_fav_id = None;
                }
            }
            if self.fav_selected.is_some_and(|sel| node.contains(sel)) {
                self.fav_selected = None;
            }
        }
        self.renaming = None;
        favorites::save_favorites(&self.favorites);
    }

    // ---------- modal Gestionar perfiles ----------

    fn open_profile_manager(&mut self) {
        let current = self.active_tab().current_profile(&self.profiles);
        self.profile_manager = ProfileManager {
            open: true,
            ..Default::default()
        };
        match current {
            Some(idx) => self.pm_select(idx),
            None => self.pm_new(),
        }
    }

    /// Rellena los campos con el perfil `idx` de la lista.
    fn pm_select(&mut self, idx: usize) {
        let Some(p) = self.profiles.get(idx) else {
            return;
        };
        let pm = &mut self.profile_manager;
        pm.selected = Some(idx);
        pm.name = p.name.clone();
        pm.pattern = p.pattern.clone();
        pm.msg = None;
    }

    /// Campos para un perfil nuevo, partiendo del regex en uso.
    fn pm_new(&mut self) {
        let pm = &mut self.profile_manager;
        pm.selected = None;
        pm.name = t("pm.new_name");
        pm.pattern.clear();
        pm.msg = None;
    }

    // ---- detector de columnas (src/detect.rs): para quitarlo, borrar esta
    // función, el botón "Detectar" de `profile_manager_ui`, `mod detect;`
    // en main.rs y las claves `detect.*` de los .ini ----

    /// Propone un regex para el log de la pestaña activa y lo carga en los
    /// campos de la modal (sin guardarlo): si encaja un perfil existente, lo
    /// selecciona; si no, rellena un perfil nuevo con el regex deducido.
    fn pm_detect(&mut self) {
        let tab = self.active_tab();
        if tab.store.is_empty() {
            self.profile_manager.msg = Some((false, t("detect.no_file")));
            return;
        }
        let Some(d) = crate::detect::detect(tab.store.iter().map(|r| r.raw()), &self.profiles)
        else {
            self.profile_manager.msg = Some((false, t("detect.nothing")));
            return;
        };
        let cols = d.columns.join(" | ");
        let msg = match d.existing.as_ref().and_then(|n| {
            self.profiles.iter().position(|p| &p.name == n)
        }) {
            Some(idx) => {
                self.pm_select(idx);
                tf("detect.existing", &[&self.profiles[idx].name, &d.matched, &d.sample])
            }
            None => {
                let pm = &mut self.profile_manager;
                pm.selected = None;
                pm.name = t("detect.new_name");
                pm.pattern = d.pattern;
                tf("detect.found", &[&cols, &d.matched, &d.sample])
            }
        };
        self.profile_manager.msg = Some((true, msg));
    }
    // ---- fin detector de columnas ----

    /// Sube (`-1`) o baja (`+1`) el perfil seleccionado en la lista. Las
    /// pestañas siguen apuntando al mismo perfil.
    fn pm_move(&mut self, delta: isize) {
        let Some(from) = self.profile_manager.selected else {
            return;
        };
        let Some(to) = from.checked_add_signed(delta).filter(|&i| i < self.profiles.len()) else {
            return;
        };
        self.profiles.swap(from, to);
        for tab in &mut self.tabs {
            if tab.selected_profile == from {
                tab.selected_profile = to;
            } else if tab.selected_profile == to {
                tab.selected_profile = from;
            }
        }
        self.profile_manager.selected = Some(to);
        profile::save_profiles(&self.profiles);
    }

    /// Valida y guarda el perfil de los campos (nuevo o existente). Las
    /// pestañas que usaban ese perfil pasan a usar su nueva versión.
    fn pm_save(&mut self) {
        let name = self.profile_manager.name.trim().to_string();
        let pattern = self.profile_manager.pattern.clone();
        let selected = self.profile_manager.selected;
        let fail = |app: &mut Self, msg: String| app.profile_manager.msg = Some((false, msg));
        if name.is_empty() {
            return fail(self, t("pm.name_empty"));
        }
        if self
            .profiles
            .iter()
            .enumerate()
            .any(|(i, p)| Some(i) != selected && p.name == name)
        {
            return fail(self, t("pm.name_taken"));
        }
        let compiled = match profile::compile_profile(&LogProfile {
            name: name.clone(),
            pattern: pattern.clone(),
        }) {
            Ok(c) => c,
            Err(e) => return fail(self, tf("regex.invalid", &[&e])),
        };
        // Pestañas que usan el perfil editado (antes de cambiarlo).
        let users: Vec<usize> = match selected {
            Some(idx) => (0..self.tabs.len())
                .filter(|&i| self.tabs[i].current_profile(&self.profiles) == Some(idx))
                .collect(),
            None => Vec::new(),
        };
        let was_default = selected.is_some() && selected == self.default_profile_index();
        let idx = match selected {
            Some(idx) if idx < self.profiles.len() => {
                self.profiles[idx] = LogProfile { name, pattern };
                idx
            }
            _ => {
                self.profiles.push(LogProfile { name, pattern });
                self.profiles.len() - 1
            }
        };
        profile::save_profiles(&self.profiles);
        if was_default {
            // Renombrado: la marca de perfil por defecto sigue al perfil.
            self.set_default_profile(Some(idx));
        }
        self.profile_manager.selected = Some(idx);
        for i in users {
            let profiles = &self.profiles;
            self.tabs[i].selected_profile = idx;
            self.tabs[i].apply_selected_profile(profiles);
            self.sync_fav_pattern(i, false);
        }
        // Prueba el regex con una muestra de las filas cargadas.
        let tab = self.active_tab();
        let total = tab.store.len();
        let sample = total.min(2000);
        let hits = tab
            .store
            .iter()
            .take(sample)
            .filter(|r| compiled.regex.is_match(r.raw()))
            .count();
        let cols = compiled.columns.join(" | ");
        let detail = if total == 0 {
            tf("pm.valid_no_file", &[&cols])
        } else {
            tf("pm.valid", &[&cols, &hits, &sample])
        };
        self.profile_manager.msg = Some((true, format!("{} {detail}", t("pm.saved"))));
    }

    /// Guarda el perfil de los campos y lo aplica a la pestaña activa (queda
    /// marcado en el combo de Perfil). Si no se puede guardar, no aplica nada.
    fn pm_save_and_apply(&mut self) {
        self.pm_save();
        let saved = matches!(self.profile_manager.msg, Some((true, _)));
        if let (true, Some(idx)) = (saved, self.profile_manager.selected) {
            self.tabs[self.active_tab].selected_profile = idx;
            self.active_apply_selected();
        }
    }

    /// Elimina el perfil seleccionado (nunca el último). Las pestañas que lo
    /// usaban conservan su regex, que pasa a mostrarse como propio.
    fn pm_delete(&mut self) {
        let Some(idx) = self.profile_manager.selected else {
            return;
        };
        if self.profiles.len() <= 1 {
            self.profile_manager.msg = Some((false, t("pm.last_one")));
            return;
        }
        if self.default_profile_index() == Some(idx) {
            self.set_default_profile(None);
        }
        let removed = self.profiles.remove(idx);
        if profile::builtin_profiles().iter().any(|b| b.name == removed.name)
            && !self.settings.deleted_builtins.contains(&removed.name)
        {
            self.settings.deleted_builtins.push(removed.name.clone());
            settings::save_settings(&self.settings);
        }
        profile::save_profiles(&self.profiles);
        for tab in &mut self.tabs {
            if tab.selected_profile > idx {
                tab.selected_profile -= 1;
            } else if tab.selected_profile == idx {
                tab.selected_profile = 0;
            }
        }
        self.pm_select(idx.min(self.profiles.len() - 1));
        self.profile_manager.msg = Some((true, tf("pm.deleted", &[&removed.name])));
    }

    fn profile_manager_ui(&mut self, ctx: &egui::Context) {
        if !self.profile_manager.open {
            return;
        }
        let mut select: Option<usize> = None;
        let (mut new, mut delete, mut save, mut close) = (false, false, false, false);
        let mut save_apply = false;
        let default_idx = self.default_profile_index();
        let mut toggle_default: Option<bool> = None;
        let mut move_by: isize = 0;
        let mut detect = false; // detector de columnas
        let m = egui::Modal::new(egui::Id::new("profile_manager")).show(ctx, |ui| {
            ui.set_width(760.0);
            ui.heading(t("pm.title"));
            ui.separator();
            ui.horizontal_top(|ui| {
                // Izquierda: lista de perfiles + Nuevo / Eliminar.
                ui.vertical(|ui| {
                    ui.set_width(240.0);
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("pm_list")
                            // Alto fijo: con auto_shrink desactivado en
                            // vertical la lista ocupaba todo el alto y la
                            // modal crecía sin fin en cada frame.
                            .min_scrolled_height(320.0)
                            .max_height(320.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                for (i, p) in self.profiles.iter().enumerate() {
                                    let sel = self.profile_manager.selected == Some(i);
                                    let label = if Some(i) == default_idx {
                                        icons::with(icons::STAR, &p.name)
                                    } else {
                                        p.name.clone()
                                    };
                                    if ui.selectable_label(sel, label).clicked() {
                                        select = Some(i);
                                    }
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        if ui.button(icons::with(icons::ADD, &t("pm.new"))).clicked() {
                            new = true;
                        }
                        let can_delete = self.profile_manager.selected.is_some();
                        if ui
                            .add_enabled(can_delete, egui::Button::new(icons::with(icons::DELETE, &t("pm.delete"))))
                            .clicked()
                        {
                            delete = true;
                        }
                        // Reordenar: subir / bajar el seleccionado.
                        let sel = self.profile_manager.selected;
                        let last = self.profiles.len().saturating_sub(1);
                        if ui
                            .add_enabled(sel.is_some_and(|i| i > 0), egui::Button::new(icons::ARROW_UP))
                            .on_hover_text(t("pm.move_up"))
                            .clicked()
                        {
                            move_by = -1;
                        }
                        if ui
                            .add_enabled(sel.is_some_and(|i| i < last), egui::Button::new(icons::ARROW_DOWN))
                            .on_hover_text(t("pm.move_down"))
                            .clicked()
                        {
                            move_by = 1;
                        }
                    });
                });
                // Hueco fijo entre columnas: un `separator()` vertical ocupa
                // todo el alto disponible y hacía crecer la modal sin fin.
                ui.add_space(12.0);
                // Derecha: nombre, regex y Guardar.
                ui.vertical(|ui| {
                    let pm = &mut self.profile_manager;
                    ui.label(t("pm.name"));
                    ui.add(
                        style::input(&mut pm.name).desired_width(f32::INFINITY),
                    );
                    ui.add_space(4.0);
                    ui.label(t("pm.regex"));
                    ui.add(
                        egui::TextEdit::multiline(&mut pm.pattern)
                            .desired_rows(8)
                            .desired_width(f32::INFINITY)
                            .code_editor()
                            .hint_text(t("pm.regex_hint")),
                    );
                    if let Some((ok, msg)) = &pm.msg {
                        let color = if *ok {
                            egui::Color32::LIGHT_GREEN
                        } else {
                            egui::Color32::RED
                        };
                        ui.colored_label(color, msg);
                    } else if pm.selected.is_none() {
                        ui.small(t("pm.select_hint"));
                    }
                    ui.horizontal(|ui| {
                        if ui.button(t("pm.save")).clicked() {
                            save = true;
                        }
                        if ui
                            .button(t("pm.save_apply"))
                            .on_hover_text(t("pm.save_apply_tip"))
                            .clicked()
                        {
                            save_apply = true;
                        }
                        // Detector de columnas (src/detect.rs).
                        if ui
                            .button(icons::with(icons::DETECT, &t("detect.button")))
                            .on_hover_text(t("detect.tip"))
                            .clicked()
                        {
                            detect = true;
                        }
                        // Solo para perfiles ya guardados.
                        if let Some(sel) = pm.selected {
                            let mut is_default = default_idx == Some(sel);
                            if ui
                                .checkbox(&mut is_default, t("pm.default"))
                                .on_hover_text(t("pm.default_tip"))
                                .changed()
                            {
                                toggle_default = Some(is_default);
                            }
                        }
                    });
                });
            });
            ui.separator();
            // Fila de alto fijo: `with_layout` centrado en vertical reclama
            // todo el alto disponible y hacía crecer la modal en cada frame.
            let row = egui::vec2(ui.available_width(), style::CONTROL_HEIGHT);
            ui.allocate_ui_with_layout(
                row,
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    if ui.button(t("pm.close")).clicked() {
                        close = true;
                    }
                },
            );
        });
        if detect {
            self.pm_detect();
        }
        if move_by != 0 {
            self.pm_move(move_by);
        }
        if let Some(on) = toggle_default {
            let sel = self.profile_manager.selected;
            self.set_default_profile(if on { sel } else { None });
        }
        if let Some(i) = select {
            self.pm_select(i);
        }
        if new {
            self.pm_new();
        }
        if delete {
            self.pm_delete();
        }
        if save {
            self.pm_save();
        }
        if save_apply {
            self.pm_save_and_apply();
        }
        if close || m.should_close() {
            self.profile_manager.open = false;
        }
    }

    // ---------- árbol de favoritos (UI) ----------

    /// Guarda favoritos + mensaje de estado en la pestaña activa.
    fn fav_saved_msg(&mut self, msg: String) {
        favorites::save_favorites(&self.favorites);
        self.active_tab_mut().status = msg;
    }

    /// Fila del árbol arrastrable con umbral amplio: el payload de dnd solo
    /// se arma tras mover el puntero >12px desde la pulsación, así el click
    /// y el doble click funcionan aunque tiemble el pulso.
    fn fav_draggable_label(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        id: u64,
        selected: bool,
        label: String,
        tip: String,
    ) -> egui::Response {
        let resp = ui.selectable_label(selected, label.clone()).on_hover_text(tip);
        // 1. Captura el origen en el primer frame de la pulsación sobre la fila.
        let press_started = resp.is_pointer_button_down_on()
            || (resp.hovered() && ctx.input(|i| i.pointer.primary_pressed()));
        if press_started && self.fav_press.is_none() {
            if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
                self.fav_press = Some((id, pos));
            }
        }
        // 2. Si la pulsación nació en esta fila y el cursor ya se alejó
        // >12px con el botón aún abajo, arma el payload de arrastre.
        if let Some((press_id, origin)) = self.fav_press {
            if press_id == id && ctx.input(|i| i.pointer.primary_down()) {
                let far_enough = ctx
                    .input(|i| i.pointer.hover_pos())
                    .is_some_and(|pos| origin.distance(pos) > 12.0);
                if far_enough && self.fav_dragging != Some(id) {
                    self.fav_dragging = Some(id);
                    self.fav_drag_label = label;
                }
            }
        }
        // 3. Publica el payload cada frame mientras dure el arrastre para
        // que las filas destino lo vean y lo reciban al soltar.
        if self.fav_dragging == Some(id) {
            egui::DragAndDrop::set_payload(ctx, FavDrag { id });
        }
        resp
    }

    /// Render de un nodo del árbol por id (sin retener préstamos del árbol,
    /// para poder mutarlo en drops y renombres durante el mismo frame).
    fn fav_node_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, id: u64) {
        enum Kind {
            Folder {
                name: String,
                collapsed: bool,
                children: Vec<u64>,
            },
            Log {
                alias: String,
                path: PathBuf,
                exists: bool,
            },
        }
        let kind = match self.favorites.find(id) {
            Some(FavNode::Folder {
                name,
                collapsed,
                children,
                ..
            }) => Kind::Folder {
                name: name.clone(),
                collapsed: *collapsed,
                children: children.iter().map(|n| n.id()).collect(),
            },
            Some(FavNode::Log { favorite, .. }) => Kind::Log {
                alias: favorite.display_name().to_string(),
                path: favorite.path_buf(),
                exists: favorite.exists(),
            },
            None => return,
        };
        match kind {
            Kind::Log { alias, path, exists } => {
                self.fav_log_ui(ui, ctx, id, &alias, &path, exists)
            }
            Kind::Folder {
                name,
                collapsed,
                children,
            } => self.fav_folder_ui(ui, ctx, id, &name, collapsed, &children),
        }
    }

    fn fav_log_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        id: u64,
        alias: &str,
        path: &Path,
        exists: bool,
    ) {
        let label = format!("{}{}", alias, if exists { String::new() } else { format!("  {}", icons::WARNING) });
        let selected = self.fav_selected == Some(id);
        let path_tip = path.display().to_string();
        let resp = self.fav_draggable_label(ui, ctx, id, selected, label, path_tip);
        if resp.clicked() {
            self.fav_selected = Some(id);
            self.renaming = None;
        }
        if resp.double_clicked() {
            self.open_fav_path(id, path);
        }
        match self.fav_menus(&resp, ctx, id, false) {
            FavAction::Open => self.open_fav_path(id, path),
            FavAction::Rename => self.fav_begin_rename(id, alias),
            FavAction::Remove => self.request_remove_favorite(id),
            FavAction::None => {}
        }
        self.fav_rename_ui(ui, ctx, id);
        // Soltar sobre un log: mitad superior = ordenar antes, inferior = después.
        let frac = drop_fraction(ctx, &resp.rect);
        if resp
            .dnd_hover_payload::<FavDrag>()
            .is_some_and(|p| p.id != id)
        {
            paint_drop_hint(ui, resp.rect, frac, false);
        }
        if let Some(p) = resp.dnd_release_payload::<FavDrag>()
            && p.id != id
        {
            let ok = if frac < 0.5 {
                self.favorites.move_before(p.id, id)
            } else {
                self.favorites.move_after(p.id, id)
            };
            if ok {
                self.fav_saved_msg(tf("fav.moved_near", &[&alias]));
            }
        }
    }

    fn fav_folder_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        id: u64,
        name: &str,
        collapsed: bool,
        children: &[u64],
    ) {
        let arrow = if collapsed { icons::CHEVRON_RIGHT } else { icons::EXPAND_MORE };
        let selected = self.fav_selected == Some(id);
        let count = children.len();
        ui.horizontal(|ui| {
            if ui.small_button(arrow).clicked() {
                self.favorites.set_collapsed(id, !collapsed);
                favorites::save_favorites(&self.favorites);
            }
            let label = format!("{name} ({count})");
            let resp = self.fav_draggable_label(ui, ctx, id, selected, label, t("fav.folder_tip"));
            if resp.clicked() {
                self.fav_selected = Some(id);
                self.renaming = None;
            }
            if resp.double_clicked() {
                self.favorites.set_collapsed(id, !collapsed);
                favorites::save_favorites(&self.favorites);
            }
            match self.fav_menus(&resp, ctx, id, true) {
                FavAction::Open => {}
                FavAction::Rename => self.fav_begin_rename(id, name),
                FavAction::Remove => self.request_remove_favorite(id),
                FavAction::None => {}
            }
            // Soltar sobre carpeta: tercios superior/inferior = ordenar,
            // centro = mover dentro.
            let frac = drop_fraction(ctx, &resp.rect);
            if resp
                .dnd_hover_payload::<FavDrag>()
                .is_some_and(|p| p.id != id)
            {
                paint_drop_hint(ui, resp.rect, frac, true);
            }
            if let Some(p) = resp.dnd_release_payload::<FavDrag>()
                && p.id != id
            {
                let (ok, msg) = if frac < 0.33 {
                    (
                        self.favorites.move_before(p.id, id),
                        tf("fav.moved_before", &[&name]),
                    )
                } else if frac > 0.66 {
                    (
                        self.favorites.move_after(p.id, id),
                        tf("fav.moved_after", &[&name]),
                    )
                } else {
                    (
                        self.favorites.move_into(p.id, Some(id)),
                        tf("fav.moved_into", &[&name]),
                    )
                };
                if ok {
                    self.fav_saved_msg(msg);
                }
            }
        });
        self.fav_rename_ui(ui, ctx, id);
        if !collapsed {
            ui.indent(("favindent", id), |ui| {
                for cid in children {
                    self.fav_node_ui(ui, ctx, *cid);
                }
            });
        }
    }

    /// Menú contextual + F2/Eliminar de una fila. Devuelve la acción pedida
    /// (el llamante la ejecuta, evitando préstamos cruzados).
    fn fav_menus(
        &mut self,
        resp: &egui::Response,
        ctx: &egui::Context,
        id: u64,
        is_folder: bool,
    ) -> FavAction {
        let mut act = FavAction::None;
        resp.context_menu(|ui| {
            if !is_folder && ui.button(t("fav.menu_open")).clicked() {
                act = FavAction::Open;
                ui.close();
            }
            let rename_txt = if is_folder {
                t("fav.menu_rename_folder")
            } else {
                t("fav.menu_rename_alias")
            };
            if ui.button(rename_txt).clicked() {
                act = FavAction::Rename;
                ui.close();
            }
            if ui.button(t("fav.menu_remove")).clicked() {
                act = FavAction::Remove;
                ui.close();
            }
        });
        // Teclado solo si la fila está seleccionada, la última pulsación fue
        // dentro del panel (Supr en la tabla no debe tocar favoritos) y no se
        // está editando un nombre (para no borrar el nodo al teclear Supr en
        // el editor) ni confirmando otro borrado.
        if self.fav_selected == Some(id)
            && self.fav_tree_active
            && self.confirm_remove.is_none()
            && self.renaming != Some(id)
            && !ctx.egui_wants_keyboard_input()
            && ctx.input(|inp| inp.key_pressed(egui::Key::F2) || inp.key_pressed(egui::Key::Delete))
        {
            if ctx.input(|inp| inp.key_pressed(egui::Key::F2)) {
                act = FavAction::Rename;
            } else {
                act = FavAction::Remove;
            }
        }
        act
    }

    fn fav_begin_rename(&mut self, id: u64, current: &str) {
        self.fav_selected = Some(id);
        self.renaming = Some(id);
        self.rename_buf = current.to_string();
    }

    /// Editor inline de nombre/alias (Enter/OK confirma, Esc/X cancela).
    fn fav_rename_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, id: u64) {
        if self.renaming != Some(id) {
            return;
        }
        let mut done = false;
        let mut cancel = false;
        ui.add(style::input(&mut self.rename_buf));
        if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            done = true;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        ui.horizontal(|ui| {
            if ui.small_button(t("fav.ok")).clicked() {
                done = true;
            }
            if ui.small_button(t("fav.cancel_x")).clicked() {
                cancel = true;
            }
        });
        if done {
            let nb = self.rename_buf.trim().to_string();
            if self.favorites.rename(id, &nb) {
                self.fav_saved_msg(tf("fav.renamed", &[&nb]));
            }
            self.renaming = None;
        } else if cancel {
            self.renaming = None;
        }
    }

    fn open_fav_path(&mut self, id: u64, path: &Path) {
        if path.is_file() {
            self.open_favorite(id);
        } else {
            self.active_tab_mut().status = tf("fav.not_found", &[&path.display()]);
        }
    }

    // ---------- bloques de la UI ----------

    fn favorites_panel_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading(t("fav.title"));
        ui.horizontal_wrapped(|ui| {
            if ui.button(icons::with(icons::NOTE_ADD, &t("fav.add_log"))).clicked() {
                self.add_favorite_dialog();
            }
            if ui.button(icons::with(icons::NEW_FOLDER, &t("fav.add_folder"))).clicked() {
                self.show_folder_modal = true;
                self.rename_buf.clear();
            }
            let can_remove = self.fav_selected.is_some();
            if ui
                .add_enabled(can_remove, egui::Button::new(icons::with(icons::DELETE, &t("fav.remove"))))
                .clicked()
                && let Some(id) = self.fav_selected
            {
                self.request_remove_favorite(id);
            }
        });
        ui.separator();
        if self.favorites.is_empty() {
            ui.label(t("fav.empty"));
        }
        // La lista ocupa todo el alto disponible del panel.
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let root_ids: Vec<u64> = self.favorites.roots.iter().map(|n| n.id()).collect();
                for id in root_ids {
                    self.fav_node_ui(ui, ctx, id);
                }
                // El hueco restante hasta abajo: soltar aquí mueve a la raíz.
                let rest = ui.allocate_response(
                    egui::vec2(ui.available_width(), ui.available_height().max(12.0)),
                    egui::Sense::hover(),
                );
                if rest.dnd_hover_payload::<FavDrag>().is_some() {
                    paint_drop_hint(ui, rest.rect, 0.0, false);
                }
                if let Some(p) = rest.dnd_release_payload::<FavDrag>()
                    && self.favorites.move_into(p.id, None)
                {
                    self.fav_saved_msg(t("fav.moved_root"));
                }
            });
    }

    fn top_bar_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (fav_icon, fav_tip) = if self.settings.show_favorites {
                (icons::CHEVRON_LEFT, t("top.hide_favorites"))
            } else {
                (icons::CHEVRON_RIGHT, t("top.show_favorites"))
            };
            if ui.button(fav_icon).on_hover_text(fav_tip).clicked() {
                self.settings.show_favorites = !self.settings.show_favorites;
                settings::save_settings(&self.settings);
            }
            if ui.button(icons::with(icons::FOLDER_OPEN, &t("top.open_log"))).clicked() {
                self.open_dialog();
            }
            {
                let i = self.active_tab;
                let was_follow = self.tabs[i].follow_tail;
                ui.checkbox(&mut self.tabs[i].follow_tail, t("top.follow_tail"));
                if self.tabs[i].follow_tail && !was_follow {
                    // Al reactivar, volver al final una vez.
                    self.tabs[i].scroll_to_bottom_req = true;
                }
            }
            ui.checkbox(&mut self.paused, t("top.pause"));
            if ui.button(icons::with(icons::GO_END, &t("top.go_end"))).clicked() {
                let tab = &mut self.tabs[self.active_tab];
                tab.follow_tail = true;
                tab.scroll_to_bottom_req = true;
            }
            if ui.button(icons::with(icons::EXPORT, &t("top.export_tsv"))).clicked() {
                self.tabs[self.active_tab].export_tsv();
            }
            let has_file = self.tabs[self.active_tab].current_file.is_some();
            if ui
                .add_enabled(has_file, egui::Button::new(icons::with(icons::CLEAR_LOG, &t("top.clear_log"))))
                .on_hover_text(t("top.clear_log_tip"))
                .clicked()
            {
                self.confirm_truncate = Some(self.tabs[self.active_tab].uid);
            }
            {
                let tab = &self.tabs[self.active_tab];
                let state = if tab.is_loading() {
                    format!(" {}", t("top.loading"))
                } else if tab.is_filtering() {
                    format!(" {}", t("top.filtering"))
                } else {
                    String::new()
                };
                ui.label(format!(
                    "{}{state}",
                    tf("top.counts", &[&tab.visible_len(), &tab.store.len()])
                ));
            }
            // Idioma, pegado a la derecha.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let current = i18n::language();
                let name = i18n::LANGUAGES
                    .iter()
                    .find(|(c, _, _)| *c == current)
                    .map(|(_, n, _)| *n)
                    .unwrap_or(current);
                let mut chosen = current;
                style::combo(ui, |ui| {
                    egui::ComboBox::from_id_salt("language_combo")
                        .selected_text(icons::with(icons::LANGUAGE, name))
                        .show_ui(ui, |ui| {
                            for (code, lang_name, _) in i18n::LANGUAGES {
                                ui.selectable_value(&mut chosen, *code, *lang_name);
                            }
                        })
                        .response
                        .on_hover_text(t("top.language"));
                });
                if chosen != current {
                    i18n::set_language(chosen);
                    self.settings.language = chosen.to_string();
                    settings::save_settings(&self.settings);
                }
            });
        });
    }

    /// Tira de pestañas + botón Ocultar/Mostrar controles a la derecha.
    fn tabs_strip_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let toggle_w = 90.0;
            let mut clicked_tab: Option<usize> = None;
            let mut close_idx: Option<usize> = None;
            let mut open_empty = false;
            egui::ScrollArea::horizontal()
                .max_width((ui.available_width() - toggle_w).max(50.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (i, tab) in self.tabs.iter().enumerate() {
                            let selected = i == self.active_tab;
                            let mut title = tab.title();
                            if tab.is_filtering() || tab.is_loading() {
                                title.push('…');
                            }
                            // Nombre + botón de cerrar pegados, a la misma altura.
                            let (resp, close) = ui
                                .scope(|ui| {
                                    ui.spacing_mut().item_spacing.x = 1.0;
                                    let resp = ui.selectable_label(selected, title).on_hover_text(
                                        match &tab.current_file {
                                            Some(p) => p.display().to_string(),
                                            None => t("tabs.empty_tip"),
                                        },
                                    );
                                    // Botón estrecho: poco relleno lateral.
                                    ui.spacing_mut().button_padding.x = 2.0;
                                    let close = ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(icons::CLOSE).size(13.0),
                                            )
                                            .frame_when_inactive(false)
                                            .min_size(egui::vec2(18.0, resp.rect.height())),
                                        )
                                        .on_hover_text(t("tabs.close_tip"));
                                    (resp, close)
                                })
                                .inner;
                            if close.clicked() {
                                close_idx = Some(i);
                            }
                            if resp.clicked() {
                                clicked_tab = Some(i);
                            }
                            // Botón central (rueda) sobre el nombre: cierra.
                            if resp.middle_clicked() {
                                close_idx = Some(i);
                            }
                            if resp.double_clicked() && tab.current_file.is_none() {
                                clicked_tab = Some(i);
                                open_empty = true;
                            }
                            ui.add_space(6.0);
                        }
                    });
                });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (icon, label) = if self.settings.show_controls {
                    (icons::EXPAND_LESS, t("tabs.hide_controls"))
                } else {
                    (icons::EXPAND_MORE, t("tabs.show_controls"))
                };
                if ui
                    .button(icons::with(icon, &label))
                    .on_hover_text(t("tabs.controls_tip"))
                    .clicked()
                {
                    self.settings.show_controls = !self.settings.show_controls;
                    settings::save_settings(&self.settings);
                }
            });
            if let Some(i) = clicked_tab {
                self.active_tab = i;
            }
            if open_empty {
                self.open_dialog();
            }
            if let Some(i) = close_idx {
                self.close_tab(i);
            }
        });
    }

    /// Perfil, regex y filtros (nivel, búsqueda y por columna) de la pestaña activa.
    fn controls_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal_wrapped(|ui| {
            ui.label(t("profile.label"));
            // Perfil que corresponde al regex en uso; `None` = regex propio.
            let current = self.tabs[self.active_tab].current_profile(&self.profiles);
            let cur_name = current
                .and_then(|i| self.profiles.get(i))
                .map(|p| p.name.clone())
                .unwrap_or_else(|| t("profile.custom"));
            let mut new_sel = current;
            style::combo(ui, |ui| {
                egui::ComboBox::from_id_salt("profile_combo")
                    .selected_text(cur_name)
                    .show_ui(ui, |ui| {
                        for (i, p) in self.profiles.iter().enumerate() {
                            ui.selectable_value(&mut new_sel, Some(i), &p.name);
                        }
                    });
            });
            // Elegir un perfil lo aplica (también para volver de un regex propio).
            if new_sel != current
                && let Some(sel) = new_sel
            {
                self.tabs[self.active_tab].selected_profile = sel;
                self.active_apply_selected();
            }
            if ui.button(icons::with(icons::SETTINGS, &t("profile.manage"))).clicked() {
                self.open_profile_manager();
            }
        });
        let i = self.active_tab;
        ui.horizontal(|ui| {
            ui.label(t("regex.label"));
            let changed = ui
                .add(
                    style::input(&mut self.tabs[i].custom_pattern)
                        .desired_width(ui.available_width() - 40.0)
                        .code_editor()
                        .hint_text(t("regex.hint")),
                )
                .lost_focus()
                && ctx.input(|in_ii| in_ii.key_pressed(egui::Key::Enter));
            if changed {
                self.active_apply_custom();
            }
            if ui.button(icons::PLAY).on_hover_text(t("regex.apply_tip")).clicked() {
                self.active_apply_custom();
            }
        });
        {
            let tab = &self.tabs[i];
            if let Some(e) = &tab.regex_error {
                ui.colored_label(egui::Color32::RED, tf("regex.invalid", &[e]));
            } else {
                ui.small(tf("regex.columns", &[&tab.compiled.columns.join(" | ")]));
            }
        }
        // Filtros: nivel, búsqueda y por columna en la misma línea.
        let all = t("filter.all");
        let levels: Vec<(String, usize)> = self.tabs[i].levels.sorted().to_vec();
        let mut lvl = self.tabs[i].filter.level.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label(t("filter.level"));
            style::combo(ui, |ui| egui::ComboBox::from_id_salt("level_combo")
                .selected_text(lvl.clone().unwrap_or_else(|| all.clone()))
                .show_ui(ui, |ui| {
                    if ui.selectable_label(lvl.is_none(), &all).clicked() {
                        lvl = None;
                    }
                    for (name, count) in &levels {
                        let text = format!("{name} ({count})");
                        if ui
                            .selectable_label(lvl.as_deref() == Some(name), &text)
                            .clicked()
                        {
                            lvl = Some(name.clone());
                        }
                    }
                }));
            if lvl != self.tabs[i].filter.level {
                self.tabs[i].filter.level = lvl;
                self.tabs[i].mark_filter_changed();
            }
            ui.label(t("filter.search"));
            if ui
                .add(
                    style::input(&mut self.tabs[i].filter.query)
                        .desired_width(200.0)
                        .hint_text(t("filter.search_hint")),
                )
                .changed()
            {
                self.tabs[i].mark_filter_changed();
            }
            if ui
                .checkbox(&mut self.tabs[i].filter.use_regex, t("filter.regex"))
                .changed()
            {
                self.tabs[i].mark_filter_changed();
            }
            if ui
                .checkbox(&mut self.tabs[i].filter.case_sensitive, t("filter.case"))
                .changed()
            {
                self.tabs[i].mark_filter_changed();
            }
            ui.separator();
            ui.label(t("filter.columns"));
            let n = self.tabs[i].compiled.columns.len();
            self.tabs[i].filter.ensure_columns(n);
            let mut changed = false;
            for col_i in 0..n {
                let col = self.tabs[i].compiled.columns[col_i].clone();
                // Columna oculta en el grid: su filtro tampoco se muestra
                // (si tenía texto, se sigue aplicando).
                if self.tabs[i].hidden_columns.contains(&col) {
                    continue;
                }
                if ui
                    .add(
                        style::input(&mut self.tabs[i].filter.column_filters[col_i])
                            .desired_width(110.0)
                            .hint_text(col),
                    )
                    .changed()
                {
                    changed = true;
                }
            }
            if changed {
                self.tabs[i].mark_filter_changed();
            }
            // Ocultar/mostrar columnas del grid (también con click derecho
            // en la cabecera).
            let mut column_change = None;
            ui.menu_button(icons::with(icons::COLUMNS, &t("filter.columns_menu")), |ui| {
                column_change = self.columns_menu_ui(ui);
            });
            if let Some((name, hide)) = column_change {
                self.set_column_hidden(&name, hide);
            }
            if ui.button(t("filter.clear")).clicked() {
                let tab = &mut self.tabs[i];
                tab.filter.query.clear();
                tab.filter.level = None;
                for c in tab.filter.column_filters.iter_mut() {
                    c.clear();
                }
                tab.mark_filter_changed();
            }
        });
        if let Some(e) = &self.tabs[i].query_error {
            ui.colored_label(egui::Color32::RED, tf("filter.query_invalid", &[e]));
        }
    }

    /// Recupera las columnas ocultas guardadas para el archivo de la pestaña `i`.
    fn load_hidden_columns(&mut self, i: usize) {
        let hidden = self.tabs[i]
            .current_file
            .as_ref()
            .and_then(|p| {
                self.settings
                    .hidden_columns
                    .get(&p.to_string_lossy().to_string())
            })
            .cloned()
            .unwrap_or_default();
        self.tabs[i].hidden_columns = hidden;
    }

    /// Oculta o muestra una columna del grid en la pestaña activa y lo guarda
    /// por archivo en `settings.json`.
    fn set_column_hidden(&mut self, name: &str, hidden: bool) {
        let tab = &mut self.tabs[self.active_tab];
        if hidden {
            tab.hidden_columns.insert(name.to_string());
        } else {
            tab.hidden_columns.remove(name);
        }
        if let Some(path) = &tab.current_file {
            let key = path.to_string_lossy().to_string();
            if tab.hidden_columns.is_empty() {
                self.settings.hidden_columns.remove(&key);
            } else {
                self.settings
                    .hidden_columns
                    .insert(key, tab.hidden_columns.clone());
            }
            settings::save_settings(&self.settings);
        }
    }

    /// Casillas para ocultar/mostrar columnas (menú de la cabecera y botón).
    /// Devuelve el cambio pedido: (columna, ocultar).
    fn columns_menu_ui(&self, ui: &mut egui::Ui) -> Option<(String, bool)> {
        let tab = &self.tabs[self.active_tab];
        let visible = tab
            .compiled
            .columns
            .iter()
            .filter(|c| !tab.hidden_columns.contains(*c))
            .count();
        let mut change = None;
        for col in &tab.compiled.columns {
            let mut shown = !tab.hidden_columns.contains(col);
            // Siempre queda al menos una columna visible.
            let enabled = !shown || visible > 1;
            if ui
                .add_enabled(enabled, egui::Checkbox::new(&mut shown, col))
                .changed()
            {
                change = Some((col.clone(), !shown));
            }
        }
        change
    }

    fn table_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // Alto de fila del grid. Las celdas usan el mismo alto mínimo de
        // widget: si fuese mayor (los botones miden 24), la tabla calcula mal
        // el alto total y el scroll "vibra" al llegar al final.
        const ROW_H: f32 = 20.0;
        let i = self.active_tab;
        let uid = self.tabs[i].uid;
        // Columnas visibles (índices en `compiled.columns`).
        let vis: Vec<usize> = {
            let tab = &self.tabs[i];
            let v: Vec<usize> = (0..tab.compiled.columns.len())
                .filter(|&c| !tab.hidden_columns.contains(&tab.compiled.columns[c]))
                .collect();
            if v.is_empty() {
                (0..tab.compiled.columns.len()).collect()
            } else {
                v
            }
        };
        // Doble click en el borde derecho de una columna: autoajuste. egui_extras
        // 0.36 lo intenta pero busca el tirador con otro id y nunca lo detecta,
        // así que se lee aquí con el id correcto (`state_id` de la tabla). Se
        // mantiene dos frames: uno para medir el contenido y otro para aplicarlo.
        let autosize = self.tabs[i].autosize.take();
        let mut next_autosize = autosize
            .filter(|(_, frames)| *frames > 1)
            .map(|(c, f)| (c, f - 1));
        // Estado para la selección con click. Se lee antes y se aplica
        // después del body para no pelear con los préstamos del closure.
        let level_col = self.tabs[i].compiled.level_column();
        let query = self.tabs[i].filter.query.trim().to_string();
        let query_lower = query.to_lowercase();
        let query_is_regex = self.tabs[i].filter.use_regex;
        let query_case = self.tabs[i].filter.case_sensitive;
        let selected = self.tabs[i].selected_cell;
        let mut clicked: Option<(usize, usize)> = None;
        let mut copy_now: Option<String> = None;
        let mut column_change: Option<(String, bool)> = None;
        let follow = self.tabs[i].follow_tail;
        // Con el botón del ratón pulsado (arrastrando la barra) no se pega la
        // vista al final ni se toca Follow tail: si no, al acercarse al final
        // egui la pegaba abajo, el arrastre la despegaba y el grid "vibraba".
        let dragging = ctx.input(|inp| inp.pointer.any_down());
        // Rueda del ratón sobre el grid: el scroll que siga en los próximos
        // frames (desplazamiento suave) también cuenta como del usuario.
        let table_rect = ui.max_rect();
        let wheel = ctx.input(|inp| {
            inp.smooth_scroll_delta.y != 0.0
                && inp.pointer.hover_pos().is_some_and(|pos| table_rect.contains(pos))
        });
        if wheel {
            self.tabs[i].user_scroll_frames = 20;
        }
        let user_scrolling = self.tabs[i].user_scroll_frames > 0;
        // Con Follow tail, mientras la vista no esté abajo (se acaba de marcar
        // o llegan líneas) se apunta cada frame a la última fila *actual*: un
        // salto único se quedaba corto si llegaban líneas durante la animación.
        let jump = follow
            && self.tabs[i].visible_len() > 0
            && (self.tabs[i].scroll_to_bottom_req || !self.tabs[i].at_bottom)
            && !dragging
            && !user_scrolling;
        // Scroll horizontal: la última columna crece hasta su contenido y
        // puede superar el ancho de la ventana.
        let out = egui::ScrollArea::horizontal()
            .id_salt(("log_hscroll", uid))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().interact_size.y = ROW_H;
                let salt = ("log_table", uid);
                let state_id = ui.id().with(egui::IdSalt::new(salt));
                for c in 0..=vis.len() {
                    let id = state_id.with("resize_column").with(c);
                    if ctx.read_response(id).is_some_and(|r| r.double_clicked()) {
                        next_autosize = Some((c, 2));
                    }
                }
                let auto_col = autosize.map(|(c, _)| c);
                let mut builder = egui_extras::TableBuilder::new(ui)
                    // Estado propio por pestaña (scroll y anchos de columna): con
                    // el id por defecto todas las pestañas compartían el mismo.
                    .id_salt(salt)
                    .striped(true)
                    .resizable(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .min_scrolled_height(0.0)
                    // Pegado al final solo mientras ya esté abajo: si el usuario
                    // sube manualmente, egui lo "despega" y deja de robar el scroll.
                    .stick_to_bottom(follow && !dragging);
                builder = builder
                    .column(egui_extras::Column::auto().auto_size_this_frame(auto_col == Some(0)));
                for (k, &c) in vis.iter().enumerate() {
                    let col = &self.tabs[i].compiled.columns[c];
                    let column = if k + 1 == vis.len() {
                        // Última visible: tan ancha como su contenido (scroll
                        // horizontal) y, como mínimo, 220px.
                        egui_extras::Column::auto_with_initial_suggestion(600.0)
                            .at_least(220.0)
                            .resizable(true)
                    } else {
                        let w = if col.eq_ignore_ascii_case("timestamp") {
                            160.0
                        } else {
                            110.0
                        };
                        egui_extras::Column::initial(w).resizable(true).clip(true)
                    };
                    builder = builder.column(column.auto_size_this_frame(auto_col == Some(k + 1)));
                }
                // Salto forzado one-shot (abrir archivo, botón Final, reactivar
                // follow). Ya no se aplica en cada frame.
                if jump {
                    builder = builder.scroll_to_row(
                        self.tabs[i].visible_len().saturating_sub(1),
                        Some(egui::Align::BOTTOM),
                    );
                }
                builder
                    .header(ROW_H + 2.0, |mut header| {
                        let mut names = vec!["#".to_string()];
                        names.extend(vis.iter().map(|&c| self.tabs[i].compiled.columns[c].clone()));
                        for name in names {
                            let (_, resp) = header.col(|ui| {
                                ui.strong(&name);
                            });
                            // Click derecho en la cabecera: ocultar/mostrar columnas.
                            resp.interact(egui::Sense::click()).context_menu(|ui| {
                                if let Some(ch) = self.columns_menu_ui(ui) {
                                    column_change = Some(ch);
                                }
                            });
                        }
                    })
                    .body(|body| {
                        let tab = &self.tabs[i];
                        body.rows(ROW_H, tab.visible_len(), |mut row| {
                            let Some((store_idx, r)) = tab
                                .visible_row(row.index())
                                .and_then(|idx| Some((idx, tab.store.row(idx)?)))
                            else {
                                return;
                            };
                            row.col(|ui| {
                                let resp = ui.selectable_label(
                                    selected == Some((store_idx, usize::MAX)),
                                    egui::RichText::new(format!("{}", store_idx + 1)).monospace(),
                                );
                                if resp.clicked() {
                                    clicked = Some((store_idx, usize::MAX));
                                }
                                if resp.double_clicked() {
                                    copy_now = Some(r.raw().to_string());
                                }
                            });
                            for &ci in &vis {
                                let cell = r.cell(ci);
                                row.col(|ui| {
                                    let mut text = egui::RichText::new(cell);
                                    if Some(ci) == level_col {
                                        text = match cell {
                                            "ERROR" | "FATAL" => {
                                                text.color(egui::Color32::RED).strong()
                                            }
                                            "WARN" | "WARNING" => {
                                                text.color(egui::Color32::YELLOW).strong()
                                            }
                                            "DEBUG" | "TRACE" => text.color(egui::Color32::GRAY),
                                            "INFO" => text.color(egui::Color32::LIGHT_GREEN),
                                            _ => text,
                                        };
                                    }
                                    if !r.matched {
                                        text = text.italics();
                                    }
                                    // Query highlight simple: subraya celdas que contienen el texto
                                    if !query.is_empty() && !query_is_regex {
                                        let hit = if query_case {
                                            cell.contains(query.as_str())
                                        } else {
                                            cell.to_lowercase().contains(&query_lower)
                                        };
                                        if hit {
                                            text = text.background_color(egui::Color32::from_rgb(
                                                60, 60, 20,
                                            ));
                                        }
                                    }
                                    let resp = ui
                                        .selectable_label(selected == Some((store_idx, ci)), text);
                                    if resp.clicked() {
                                        clicked = Some((store_idx, ci));
                                    }
                                    if resp.double_clicked() {
                                        copy_now = Some(cell.to_string());
                                    }
                                });
                            }
                        });
                    })
            })
            .inner;
        self.tabs[i].autosize = next_autosize;
        if next_autosize.is_some() {
            ctx.request_repaint();
        }
        if let Some((name, hide)) = column_change {
            self.set_column_hidden(&name, hide);
        }
        if let Some(c) = clicked {
            self.tabs[i].selected_cell = Some(c);
        }
        if let Some(text) = copy_now {
            self.tabs[i].copy_to_clipboard(ctx, text, "status.copied_content");
        }
        self.tabs[i].scroll_to_bottom_req = false;
        // Sincroniza el checkbox con la posición del scroll, pero solo cuando
        // lo mueve el usuario (rueda, o arrastre de la barra al soltarla): si
        // sube se desmarca; si vuelve abajo se remarca. Los movimientos de la
        // propia app (saltar al final, pegarse abajo al llegar líneas) no lo
        // tocan: antes, a mitad del salto animado la vista aún no estaba abajo
        // y Follow tail se desmarcaba solo.
        let offset_y = out.state.offset.y;
        let moved = (offset_y - self.tabs[i].last_scroll_y).abs() > 0.5;
        let no_need_to_scroll = out.content_size.y <= out.inner_rect.height() + 1.0;
        // Margen de fila y media: tras la última fila queda el espaciado entre
        // filas, así que al saltar a ella no se llega al borde exacto.
        let at_bottom = no_need_to_scroll
            || offset_y + out.inner_rect.height() >= out.content_size.y - ROW_H * 1.5;
        let tab = &mut self.tabs[i];
        let drag_released = !dragging && tab.scroll_dragged;
        if (user_scrolling && moved) || drag_released {
            tab.follow_tail = at_bottom;
        }
        tab.at_bottom = at_bottom;
        tab.scroll_dragged = dragging && (moved || tab.scroll_dragged);
        tab.user_scroll_frames = tab.user_scroll_frames.saturating_sub(1);
        tab.last_scroll_y = offset_y;
    }

    fn folder_modal_ui(&mut self, ctx: &egui::Context) {
        if !self.show_folder_modal {
            return;
        }
        let mut create = false;
        let mut cancel = false;
        let m = egui::Modal::new(egui::Id::new("new_folder_modal")).show(ctx, |ui| {
            ui.heading(t("fav.new_folder_title"));
            ui.label(t("fav.new_folder_label"));
            let resp = ui.add(style::input(&mut self.rename_buf));
            resp.request_focus();
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                create = true;
            }
            let empty = self.rename_buf.trim().is_empty();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!empty, egui::Button::new(t("fav.create")))
                    .clicked()
                {
                    create = true;
                }
                if ui.button(t("fav.cancel")).clicked() {
                    cancel = true;
                }
            });
            if empty {
                ui.small(t("fav.name_needed"));
            }
        });
        if create {
            let name = self.rename_buf.trim().to_string();
            if !name.is_empty() {
                self.add_folder_named(&name);
                self.show_folder_modal = false;
            }
        } else if cancel || m.should_close() {
            self.show_folder_modal = false;
        }
    }

    /// Confirmación antes de vaciar el archivo de una pestaña.
    fn confirm_truncate_ui(&mut self, ctx: &egui::Context) {
        let Some(uid) = self.confirm_truncate else {
            return;
        };
        let Some(idx) = self.tabs.iter().position(|t| t.uid == uid) else {
            self.confirm_truncate = None;
            return;
        };
        let Some(path) = self.tabs[idx].current_file.clone() else {
            self.confirm_truncate = None;
            return;
        };
        let (mut confirm, mut cancel) = (false, false);
        let m = egui::Modal::new(egui::Id::new("confirm_truncate_modal")).show(ctx, |ui| {
            // Ancho acotado: las rutas largas se parten en varias líneas en vez
            // de ensanchar la ventana.
            ui.set_max_width(460.0);
            ui.heading(t("clear.title"));
            ui.add(egui::Label::new(tf("clear.question", &[&path.display()])).wrap());
            ui.horizontal(|ui| {
                if ui.button(icons::with(icons::CLEAR_LOG, &t("clear.confirm"))).clicked() {
                    confirm = true;
                }
                if ui.button(t("fav.cancel")).clicked() {
                    cancel = true;
                }
            });
        });
        if confirm {
            self.confirm_truncate = None;
            self.tabs[idx].truncate_file();
        } else if cancel || m.should_close() {
            self.confirm_truncate = None;
        }
    }

    fn confirm_remove_ui(&mut self, ctx: &egui::Context) {
        let Some(id) = self.confirm_remove else {
            return;
        };
        let question = match self.favorites.find(id) {
            Some(FavNode::Folder { name, .. }) => tf(
                "fav.remove_folder_q",
                &[name, &self.favorites.count_logs_under(id)],
            ),
            Some(FavNode::Log { favorite, .. }) => {
                tf("fav.remove_log_q", &[&favorite.display_name()])
            }
            None => {
                self.confirm_remove = None;
                return;
            }
        };
        let mut confirm = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("confirm_remove_modal"));
        let m = modal.show(ctx, |ui| {
            ui.heading(t("fav.remove_title"));
            ui.label(question);
            ui.small(t("fav.files_kept"));
            ui.horizontal(|ui| {
                if ui.button(t("fav.remove_confirm")).clicked() {
                    confirm = true;
                }
                if ui.button(t("fav.cancel")).clicked() {
                    cancel = true;
                }
            });
        });
        if confirm {
            self.confirm_remove = None;
            self.remove_favorite(id);
        } else if cancel || m.should_close() {
            self.confirm_remove = None;
        }
    }
}

impl eframe::App for LogViewerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        // 1. Eventos del watcher (drena el canal) + poll periódico fallback.
        // Un solo canal global: cualquier evento re-checkea todas las pestañas,
        // una sola vez por frame aunque se hayan acumulado varios eventos.
        let mut fs_event = false;
        while self.notify_rx.try_recv().is_ok() {
            fs_event = true;
        }
        let poll_due = self.last_poll.elapsed() > Duration::from_millis(500);
        if poll_due {
            self.last_poll = Instant::now();
        }
        if (fs_event || poll_due) && !self.paused {
            for tab in &mut self.tabs {
                tab.poll_file_changes();
            }
        }
        // 2. Debounce de los filtros (también en pestañas de fondo: si no, un
        // filtro editado justo antes de cambiar de pestaña quedaría pendiente).
        for tab in &mut self.tabs {
            if tab.flush_filter_debounce()
                && let Some(wait) = tab.debounce_remaining()
            {
                ctx.request_repaint_after(wait);
            }
        }
        // 3. Resultados de los workers, lotes de las lecturas en segundo plano
        // y trabajo incremental (niveles y filtro de las filas nuevas), en
        // todas las pestañas y con un presupuesto de tiempo por frame para
        // que la UI siga fluida con ficheros grandes.
        let mut busy = false;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let budget = if i == self.active_tab {
                Duration::from_millis(8)
            } else {
                Duration::from_millis(2)
            };
            tab.drain_worker_results();
            busy |= tab.pump_job(budget);
            busy |= tab.advance(budget);
        }
        if busy {
            ctx.request_repaint();
        }
        // Ctrl+C: copia la celda seleccionada del grid, salvo que un campo
        // de texto tenga el foco (entonces él gestiona su propio copiado).
        let wants_copy = ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::C));
        if wants_copy && !ctx.egui_wants_keyboard_input() {
            let tab = &mut self.tabs[self.active_tab];
            if let Some(text) = tab.selected_text() {
                tab.copy_to_clipboard(ctx, text, "status.copied_cell");
            }
        }
        // Repintar mientras haya cómputo en vuelo o tails activos.
        if self.tabs.iter().any(|t| t.is_filtering()) {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        // Repintar si hay follow para ver appends en tiempo real
        if !self.paused && self.tabs.iter().any(|t| t.current_file.is_some()) {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        // Persiste tamaño/maximizado y la sesión (pestañas abiertas) cada 2s
        // si cambiaron (cubre cierres y kills).
        if self.last_win_save.elapsed() > Duration::from_secs(2) {
            self.last_win_save = Instant::now();
            let cur = ctx.input(|i| {
                let vp = i.viewport();
                let (w, h) = vp
                    .inner_rect
                    .map(|r| (r.width(), r.height()))
                    .unwrap_or((0.0, 0.0));
                (w, h, vp.maximized.unwrap_or(false))
            });
            if cur.0 > 0.0 && self.saved_win != Some(cur) {
                self.saved_win = Some(cur);
                window_state::save_window_state(&window_state::WindowState {
                    width: cur.0,
                    height: cur.1,
                    maximized: cur.2,
                });
            }
            self.save_session_if_changed();
        }
        // Al cerrar la ventana, guarda la sesión al momento.
        if ctx.input(|i| i.viewport().close_requested()) {
            self.save_session_if_changed();
        }
        // Fin de cualquier pulsación/arrastre del árbol al soltar el botón.
        if ctx.input(|i| i.pointer.any_released()) {
            self.fav_dragging = None;
            self.fav_press = None;
        }
        // ¿La última pulsación fue dentro del panel de favoritos? (con el
        // rectángulo del frame anterior; decide si F2/Supr actúan en el árbol).
        if ctx.input(|i| i.pointer.any_pressed()) {
            let pos = ctx.input(|i| i.pointer.interact_pos());
            self.fav_tree_active = self
                .fav_panel_rect
                .zip(pos)
                .is_some_and(|(rect, pos)| rect.contains(pos));
        }

        // ============ Panel izquierdo: favoritos (árbol) ============
        if self.settings.show_favorites {
            let panel = egui::Panel::left("favorites_panel")
                .resizable(true)
                .default_size(self.settings.favorites_width)
                .show(ui, |ui| self.favorites_panel_ui(ui, ctx));
            self.fav_panel_rect = Some(panel.response.rect);
            // Guarda el ancho al terminar de redimensionar (al soltar el ratón).
            let width = panel.response.rect.width().round();
            if (width - self.settings.favorites_width).abs() >= 1.0
                && !ctx.input(|i| i.pointer.any_down())
            {
                self.settings.favorites_width = width;
                settings::save_settings(&self.settings);
            }
        } else {
            self.fav_panel_rect = None;
            self.fav_tree_active = false;
        }

        // Vista previa flotante del nodo arrastrado (junto al cursor).
        if let Some(drag_id) = self.fav_dragging
            && let Some(pos) = ctx.pointer_interact_pos()
        {
            egui::Area::new(egui::Id::new(("favdragtip", drag_id)))
                .order(egui::Order::Tooltip)
                .fixed_pos(pos + egui::vec2(14.0, 16.0))
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.label(&self.fav_drag_label);
                    });
                });
        }

        // ============ Modales ============
        self.folder_modal_ui(ctx);
        self.confirm_remove_ui(ctx);
        self.confirm_truncate_ui(ctx);
        self.profile_manager_ui(ctx);

        // ============ Barra superior ============
        egui::Panel::top("top_bar").show(ui, |ui| self.top_bar_ui(ui));

        // ============ Status bar ============
        egui::Panel::bottom("status_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                let tab = &self.tabs[self.active_tab];
                if let Some(p) = &tab.current_file {
                    ui.monospace(p.display().to_string());
                    ui.separator();
                }
                ui.label(&tab.status);
            });
        });

        // ============ Central: pestañas + controles + grid ============
        egui::CentralPanel::default().show(ui, |ui| {
            self.tabs_strip_ui(ui);
            ui.separator();
            if self.settings.show_controls {
                self.controls_ui(ui, ctx);
                ui.separator();
            }
            let i = self.active_tab;
            if self.tabs[i].store.is_empty() {
                let msg = if self.tabs[i].is_loading() {
                    t("central.loading")
                } else {
                    t("central.empty")
                };
                ui.centered_and_justified(|ui| {
                    ui.label(msg);
                });
                return;
            }
            self.table_ui(ui, ctx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tab::Tab;

    fn test_harness() -> LogViewerApp {
        // Predefinidos, no load_profiles(): los tests no deben escribir (ni
        // migrar) el profiles.json real del usuario.
        let profiles = profile::builtin_profiles();
        let compiled = profile::compile_profile(&profiles[0]).unwrap();
        let (notify_tx, notify_rx) = crossbeam_channel::unbounded();
        LogViewerApp {
            profiles,
            tabs: vec![Tab::new(compiled)],
            active_tab: 0,
            favorites: FavoritesFile::default(),
            fav_selected: None,
            renaming: None,
            rename_buf: String::new(),
            show_folder_modal: false,
            profile_manager: ProfileManager::default(),
            fav_dragging: None,
            fav_drag_label: String::new(),
            fav_press: None,
            fav_panel_rect: None,
            fav_tree_active: false,
            confirm_remove: None,
            confirm_truncate: None,
            paused: false,
            settings: Settings::default(),
            notifier: FileNotifier::new(notify_tx, egui::Context::default()),
            notify_rx,
            last_poll: Instant::now(),
            last_win_save: Instant::now(),
            saved_win: None,
        }
    }

    fn write_lines(path: &std::path::Path, n: usize, tag: &str) {
        std::fs::write(path, format!("2026-01-01 00:00:00 INFO {tag}\n").repeat(n)).unwrap();
    }

    #[test]
    fn reopening_smaller_file_resets_stale_filter_indices() {
        let mut app = test_harness();
        let dir = std::env::temp_dir();
        let a = dir.join("logviewer_test_reopen_a.log");
        let b = dir.join("logviewer_test_reopen_b.log");
        write_lines(&a, 7000, "x");
        write_lines(&b, 6484, "y");
        let tx = app.notifier.clone();
        app.tabs[0].open_file(a.clone(), &tx);
        assert_eq!(app.tabs[0].store.len(), 7000);
        // Un filtro activo: índices del fichero A (hasta 6999).
        app.tabs[0].filter.query = "2026".to_string();
        app.tabs[0].mark_filter_changed();
        std::thread::sleep(crate::tab::FILTER_DEBOUNCE);
        app.tabs[0].flush_filter_debounce();
        assert_eq!(app.tabs[0].visible_len(), 7000);
        // Simula un truncate al fichero B (más pequeño) en la misma pestaña.
        let tx = app.notifier.clone();
        app.tabs[0].open_file(b.clone(), &tx);
        let tab = &app.tabs[0];
        assert_eq!(tab.store.len(), 6484);
        assert_eq!(tab.visible_len(), 6484);
        let all_valid = (0..tab.visible_len()).all(|i| {
            tab.visible_row(i)
                .and_then(|idx| tab.store.row(idx))
                .is_some()
        });
        assert!(
            all_valid,
            "índices obsoletos del fichero anterior tras reabrir"
        );
        std::fs::remove_file(&a).ok();
        std::fs::remove_file(&b).ok();
    }

    #[test]
    fn opening_second_file_creates_new_tab_and_close_keeps_one() {
        let mut app = test_harness();
        let dir = std::env::temp_dir();
        let a = dir.join("logviewer_test_tabs_a.log");
        let b = dir.join("logviewer_test_tabs_b.log");
        write_lines(&a, 10, "a");
        write_lines(&b, 20, "b");
        // Primera apertura reutiliza la pestaña vacía.
        app.open_path(a.clone(), None);
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.tabs[0].store.len(), 10);
        // Segunda apertura crea pestaña nueva y la activa.
        app.open_path(b.clone(), None);
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.active_tab, 1);
        assert_eq!(app.tabs[1].store.len(), 20);
        // La primera conserva sus datos.
        assert_eq!(app.tabs[0].store.len(), 10);
        // Cerrar la activa vuelve a la anterior.
        app.close_tab(1);
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.active_tab, 0);
        // Cerrar la última no deja cero pestañas.
        app.close_tab(0);
        assert_eq!(app.tabs.len(), 1);
        assert!(app.tabs[0].is_empty());
        std::fs::remove_file(&a).ok();
        std::fs::remove_file(&b).ok();
    }

    #[test]
    fn session_snapshot_and_restore_reopen_tabs() {
        let mut app = test_harness();
        let dir = std::env::temp_dir();
        let a = dir.join("logviewer_test_session_a.log");
        let b = dir.join("logviewer_test_session_b.log");
        write_lines(&a, 3, "a");
        write_lines(&b, 4, "b");
        app.open_path(a.clone(), None);
        app.open_path(b.clone(), None);
        app.tabs[1].custom_pattern = r"^(?P<msg>.*)$".to_string();
        app.tabs[1].apply_custom_pattern();
        app.active_tab = 0;
        let snap = app.session_snapshot();
        assert_eq!(snap.tabs.len(), 2);
        assert_eq!(snap.active_tab, 0);
        // Nueva app con esa sesión (más una ruta que ya no existe).
        let mut restored = test_harness();
        restored.settings = snap;
        restored.settings.tabs.insert(
            0,
            SavedTab {
                path: dir.join("logviewer_no_existe.log").display().to_string(),
                pattern: ".*".to_string(),
                fav_id: None,
            },
        );
        restored.settings.active_tab = 2;
        restored.restore_session();
        assert_eq!(restored.tabs.len(), 2);
        assert_eq!(restored.tabs[0].store.len(), 3);
        assert_eq!(restored.tabs[1].store.len(), 4);
        assert_eq!(restored.tabs[1].compiled.columns, ["msg"]);
        assert_eq!(restored.active_tab, 1);
        std::fs::remove_file(&a).ok();
        std::fs::remove_file(&b).ok();
    }

    #[test]
    fn profile_manager_saves_edits_and_deletes() {
        let mut app = test_harness();
        let n = app.profiles.len();
        app.open_profile_manager();
        assert_eq!(app.profile_manager.selected, Some(0));
        // Nuevo perfil.
        app.pm_new();
        app.profile_manager.name = "Mío".to_string();
        app.profile_manager.pattern = r"^(?P<msg>.*)$".to_string();
        app.pm_save();
        assert_eq!(app.profiles.len(), n + 1);
        assert_eq!(app.profile_manager.selected, Some(n));
        // Nombre repetido: error y sin cambios.
        app.pm_select(1);
        app.profile_manager.name = "Mío".to_string();
        app.pm_save();
        assert!(matches!(app.profile_manager.msg, Some((false, _))));
        // Editar el perfil en uso actualiza la pestaña.
        app.pm_select(0);
        app.profile_manager.pattern = r"^(?P<level>\w+) (?P<msg>.*)$".to_string();
        app.pm_save();
        assert_eq!(app.tabs[0].compiled.columns, ["level", "msg"]);
        // Eliminar el nuevo.
        app.pm_select(n);
        app.pm_delete();
        assert_eq!(app.profiles.len(), n);
    }

    #[test]
    fn profile_manager_modal_keeps_its_height() {
        let mut app = test_harness();
        app.open_profile_manager();
        let ctx = egui::Context::default();
        let mut heights = Vec::new();
        for _ in 0..8 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let ctx = ui.ctx().clone();
                app.profile_manager_ui(&ctx);
            });
            out.textures_delta.clear();
            let rect = ctx.memory(|m| m.area_rect(egui::Id::new("profile_manager")));
            heights.push(rect.expect("la modal no se dibujó").height());
        }
        let last = heights[heights.len() - 1];
        assert!(
            (heights[3] - last).abs() < 1.0 && last < 1000.0,
            "la modal cambia de alto: {heights:?}"
        );
    }

    #[test]
    fn default_profile_applies_only_to_logs_without_their_own_regex() {
        let mut app = test_harness();
        let dir = std::env::temp_dir();
        let a = dir.join("logviewer_test_default_a.log");
        let b = dir.join("logviewer_test_default_b.log");
        write_lines(&a, 2, "a");
        write_lines(&b, 2, "b");
        let syslog = app.profiles.iter().position(|p| p.name == "Syslog").unwrap();
        app.set_default_profile(Some(syslog));
        // Un log normal: se abre con el perfil por defecto.
        app.open_path(a.clone(), None);
        assert_eq!(app.tabs[0].current_profile(&app.profiles), Some(syslog));
        // Un favorito trae su propio regex: se respeta.
        let fid = app.favorites.alloc_id();
        app.favorites.roots.push(FavNode::Log {
            id: fid,
            favorite: Favorite::new(&b, r"^(?P<msg>.*)$"),
        });
        app.open_path(b.clone(), Some(fid));
        assert_eq!(app.tabs[1].compiled.columns, ["msg"]);
        // Renombrar el perfil por defecto mantiene la marca; eliminarlo la quita.
        app.pm_select(syslog);
        app.profile_manager.name = "Syslog propio".to_string();
        app.pm_save();
        assert_eq!(app.settings.default_profile.as_deref(), Some("Syslog propio"));
        app.pm_delete();
        assert_eq!(app.settings.default_profile, None);
        std::fs::remove_file(&a).ok();
        std::fs::remove_file(&b).ok();
    }

    /// Dibuja solo el grid de la pestaña activa `frames` veces en una ventana
    /// de 1000x600 y devuelve el offset vertical tras cada frame.
    fn render_table(app: &mut LogViewerApp, ctx: &egui::Context, frames: usize) -> Vec<f32> {
        let mut offsets = Vec::new();
        for _ in 0..frames {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 600.0),
                )),
                // El tiempo avanza 1/60 s por frame (animaciones de scroll).
                time: Some(ctx.input(|i| i.time) + 1.0 / 60.0),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                app.table_ui(ui, &ctx);
            });
            out.textures_delta.clear();
            offsets.push(app.tabs[app.active_tab].last_scroll_y);
        }
        offsets
    }

    #[test]
    fn table_scroll_settles_at_the_bottom() {
        let mut app = test_harness();
        let p = std::env::temp_dir().join("logviewer_test_table_bottom.log");
        write_lines(&p, 3000, "fila");
        app.open_path(p.clone(), None);
        let tab = &mut app.tabs[0];
        tab.follow_tail = true;
        tab.scroll_to_bottom_req = true;
        let ctx = egui::Context::default();
        crate::style::apply(&ctx);
        let offsets = render_table(&mut app, &ctx, 30);
        let tail = &offsets[20..];
        assert!(
            tail.windows(2).all(|w| (w[0] - w[1]).abs() < 0.5),
            "el scroll no se estabiliza al final: {tail:?}"
        );
        assert!(tail[0] > 1000.0, "no llegó al final: {tail:?}");
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn autosize_uses_the_same_id_as_the_resize_handle() {
        // Si egui_extras cambia cómo calcula el id del tirador de columna, el
        // doble click para autoajustar dejaría de detectarse sin avisar.
        let mut app = test_harness();
        let p = std::env::temp_dir().join("logviewer_test_table_ids.log");
        write_lines(&p, 5, "fila");
        app.open_path(p.clone(), None);
        let ctx = egui::Context::default();
        let uid = app.tabs[0].uid;
        let mut found = false;
        for _ in 0..3 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let ctx = ui.ctx().clone();
                egui::ScrollArea::horizontal()
                    .id_salt(("log_hscroll", uid))
                    .show(ui, |ui| {
                        let state_id = ui.id().with(egui::IdSalt::new(("log_table", uid)));
                        found |= ctx
                            .read_response(state_id.with("resize_column").with(1))
                            .is_some();
                    });
                app.table_ui(ui, &ctx);
            });
            out.textures_delta.clear();
        }
        assert!(found, "no se encuentra el tirador de la columna 1");
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn hidden_columns_are_kept_per_file() {
        let mut app = test_harness();
        let dir = std::env::temp_dir();
        let a = dir.join("logviewer_test_hidden_a.log");
        let b = dir.join("logviewer_test_hidden_b.log");
        write_lines(&a, 2, "a");
        write_lines(&b, 2, "b");
        app.open_path(a.clone(), None);
        app.set_column_hidden("timestamp", true);
        app.open_path(b.clone(), None);
        assert!(app.tabs[1].hidden_columns.is_empty(), "solo en el archivo A");
        // Al reabrir A (p. ej. en otra sesión) vuelven a estar ocultas.
        app.close_tab(0);
        app.open_path(a.clone(), None);
        assert!(app.tabs[1].hidden_columns.contains("timestamp"));
        app.set_column_hidden("timestamp", false);
        assert!(app.settings.hidden_columns.is_empty());
        std::fs::remove_file(&a).ok();
        std::fs::remove_file(&b).ok();
    }

    #[test]
    fn profiles_can_be_reordered() {
        let mut app = test_harness();
        let (a, b) = (app.profiles[0].name.clone(), app.profiles[1].name.clone());
        app.tabs[0].selected_profile = 0;
        app.pm_select(0);
        app.pm_move(-1); // ya es el primero: no se mueve
        assert_eq!(app.profiles[0].name, a);
        app.pm_move(1);
        assert_eq!((app.profiles[0].name.clone(), app.profiles[1].name.clone()), (b, a));
        assert_eq!(app.profile_manager.selected, Some(1));
        assert_eq!(app.tabs[0].selected_profile, 1, "la pestaña sigue a su perfil");
        app.pm_new();
        assert!(app.profile_manager.pattern.is_empty(), "Nuevo deja el regex vacío");
    }

    #[test]
    fn default_profile_applies_to_favorites_without_assigned_profile() {
        let mut app = test_harness();
        let p = std::env::temp_dir().join("logviewer_test_default_fav.log");
        write_lines(&p, 2, "a");
        let syslog = app.profiles.iter().position(|p| p.name == "Syslog").unwrap();
        app.set_default_profile(Some(syslog));
        // Favorito migrado de la v1 con el patrón Genérico: pasa a sin asignar.
        let generic = profile::builtin_profiles()[0].pattern.clone();
        let fid = app.favorites.alloc_id();
        app.favorites.roots.push(FavNode::Log {
            id: fid,
            favorite: Favorite::new(&p, &generic),
        });
        app.favorites.unassign_generic_patterns();
        app.open_path(p.clone(), Some(fid));
        assert_eq!(app.tabs[0].current_profile(&app.profiles), Some(syslog));
        // Elegir otro perfil en esa pestaña se lo asigna al favorito.
        app.tabs[0].selected_profile = 0;
        app.active_apply_selected();
        assert_eq!(app.favorites.favorite(fid).unwrap().pattern, generic);
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn follow_tail_stays_on_and_reaches_the_end_while_the_log_grows() {
        use std::io::Write;
        let mut app = test_harness();
        let p = std::env::temp_dir().join("logviewer_test_follow_growing.log");
        write_lines(&p, 2000, "inicial");
        app.open_path(p.clone(), None);
        let ctx = egui::Context::default();
        crate::style::apply(&ctx);
        // El usuario estaba arriba y sin follow.
        app.tabs[0].follow_tail = false;
        render_table(&mut app, &ctx, 3);
        // Marca Follow tail (lo mismo que hace el checkbox de la barra).
        app.tabs[0].follow_tail = true;
        app.tabs[0].scroll_to_bottom_req = true;
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        for frame in 0..80 {
            if frame % 2 == 0 {
                // Llegan líneas nuevas mientras tanto.
                for k in 0..5 {
                    writeln!(f, "2026-01-01 00:00:01 INFO nueva {frame} {k}").unwrap();
                }
                f.flush().unwrap();
                app.tabs[0].poll_file_changes();
                app.tabs[0].advance(std::time::Duration::from_millis(50));
            }
            render_table(&mut app, &ctx, 1);
            assert!(app.tabs[0].follow_tail, "Follow tail se desmarcó en el frame {frame}");
        }
        // Tras dejar de llegar líneas, la vista termina pegada al final.
        render_table(&mut app, &ctx, 40);
        let tab = &app.tabs[0];
        assert!(tab.follow_tail);
        assert!(tab.at_bottom, "no está al final");
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn wheel_up_unchecks_follow_and_wheel_to_the_end_rechecks_it() {
        let mut app = test_harness();
        let p = std::env::temp_dir().join("logviewer_test_follow_wheel.log");
        write_lines(&p, 3000, "fila");
        app.open_path(p.clone(), None);
        let ctx = egui::Context::default();
        crate::style::apply(&ctx);
        render_table(&mut app, &ctx, 20);
        assert!(app.tabs[0].follow_tail && app.tabs[0].at_bottom);
        let wheel = |app: &mut LogViewerApp, dy: f32, frames: usize| {
            for f in 0..frames {
                let mut events = vec![egui::Event::PointerMoved(egui::pos2(500.0, 300.0))];
                if f < frames / 2 {
                    events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, dy),
                        modifiers: Default::default(),
                        phase: egui::TouchPhase::Move,
                    });
                }
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 600.0),
                    )),
                    events,
                    time: Some(ctx.input(|i| i.time) + 1.0 / 60.0),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    let ctx = ui.ctx().clone();
                    app.table_ui(ui, &ctx);
                });
                out.textures_delta.clear();
            }
        };
        wheel(&mut app, 3000.0, 30); // hacia arriba
        assert!(!app.tabs[0].follow_tail, "subir con la rueda desmarca Follow tail");
        wheel(&mut app, -200_000.0, 60); // hasta el final
        assert!(app.tabs[0].follow_tail, "volver al final lo remarca");
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn clear_log_modal_stays_narrow_with_long_paths() {
        let mut app = test_harness();
        let dir = std::env::temp_dir().join("logviewer_test_una_carpeta_con_nombre_bastante_largo");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("salidaEstandar_aa08a_AdminServer_con_un_nombre_de_archivo_largo.log");
        write_lines(&p, 2, "a");
        app.open_path(p.clone(), None);
        app.confirm_truncate = Some(app.tabs[0].uid);
        let ctx = egui::Context::default();
        crate::style::apply(&ctx);
        for _ in 0..3 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let ctx = ui.ctx().clone();
                app.confirm_truncate_ui(&ctx);
            });
            out.textures_delta.clear();
        }
        let rect = ctx
            .memory(|m| m.area_rect(egui::Id::new("confirm_truncate_modal")))
            .expect("la modal no se dibujó");
        assert!(rect.width() < 520.0, "demasiado ancha: {}", rect.width());
        std::fs::remove_file(&p).ok();
        std::fs::remove_dir(&dir).ok();
    }

    // Detector de columnas (src/detect.rs).
    #[test]
    fn detect_button_fills_the_profile_manager() {
        let mut app = test_harness();
        app.open_profile_manager();
        app.pm_detect();
        assert!(matches!(app.profile_manager.msg, Some((false, _))), "sin archivo");
        let dir = std::env::temp_dir();
        let p = dir.join("logviewer_test_detect_custom.log");
        // Formato propio que no está en los perfiles predefinidos.
        let lines: String = (0..30)
            .map(|i| format!("2026/09/28 10:15:{i:02} | 10.0.0.{i} | INFO | mensaje {i}\n"))
            .collect();
        std::fs::write(&p, lines).unwrap();
        app.open_path(p.clone(), None);
        app.pm_detect();
        let pm = &app.profile_manager;
        assert_eq!(pm.selected, None, "propone un perfil nuevo, sin guardarlo");
        assert!(pm.pattern.contains("(?P<level>"), "{}", pm.pattern);
        assert!(pm.pattern.contains("(?P<ip>"), "{}", pm.pattern);
        assert!(matches!(pm.msg, Some((true, _))));
        let n = app.profiles.len();
        // Un log que encaja en un perfil existente: lo selecciona.
        let q = dir.join("logviewer_test_detect_spring.log");
        let spring: String = (0..30)
            .map(|i| format!("2026-09-26 10:00:{i:02}.100  INFO 1234 --- [main] com.example.App : paso {i}\n"))
            .collect();
        std::fs::write(&q, spring).unwrap();
        app.open_path(q.clone(), None);
        app.pm_detect();
        let idx = app.profile_manager.selected.expect("perfil existente");
        assert_eq!(app.profiles[idx].name, "Spring Boot");
        assert_eq!(app.profiles.len(), n, "no guarda nada por sí solo");
        std::fs::remove_file(&p).ok();
        std::fs::remove_file(&q).ok();
    }

    #[test]
    fn save_and_apply_applies_the_profile_to_the_active_tab() {
        let mut app = test_harness();
        app.open_profile_manager();
        app.pm_new();
        app.profile_manager.name = "Solo mensaje".to_string();
        app.profile_manager.pattern = r"^(?P<msg>.*)$".to_string();
        app.pm_save_and_apply();
        let idx = app.profiles.iter().position(|p| p.name == "Solo mensaje").unwrap();
        assert_eq!(app.tabs[0].current_profile(&app.profiles), Some(idx));
        assert_eq!(app.tabs[0].compiled.columns, ["msg"]);
        // Regex inválido: no se guarda ni se aplica.
        app.pm_new();
        app.profile_manager.name = "Roto".to_string();
        app.profile_manager.pattern = "(".to_string();
        app.pm_save_and_apply();
        assert!(app.profiles.iter().all(|p| p.name != "Roto"));
        assert_eq!(app.tabs[0].current_profile(&app.profiles), Some(idx));
    }
}
