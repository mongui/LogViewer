use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Un archivo log habitual. Guarda la ruta + el regex que lo parsea
/// (el patrón literal, no el nombre del perfil: así sobrevive a customs).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Favorite {
    pub path: String,
    pub alias: String,
    pub pattern: String,
}

impl Favorite {
    pub fn new(path: &Path, pattern: &str) -> Self {
        let abs = path.to_string_lossy().to_string();
        let alias = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| abs.clone());
        Self {
            path: abs,
            alias,
            pattern: pattern.to_string(),
        }
    }

    pub fn path_buf(&self) -> PathBuf {
        PathBuf::from(&self.path)
    }

    pub fn display_name(&self) -> &str {
        if self.alias.is_empty() {
            &self.path
        } else {
            &self.alias
        }
    }

    pub fn exists(&self) -> bool {
        Path::new(&self.path).is_file()
    }
}

/// Nodo del árbol de favoritos: carpeta virtual o log.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum FavNode {
    #[serde(rename = "folder")]
    Folder {
        id: u64,
        name: String,
        collapsed: bool,
        children: Vec<FavNode>,
    },
    #[serde(rename = "log")]
    Log { id: u64, favorite: Favorite },
}

impl FavNode {
    pub fn id(&self) -> u64 {
        match self {
            FavNode::Folder { id, .. } => *id,
            FavNode::Log { id, .. } => *id,
        }
    }

    pub fn label(&self) -> String {
        match self {
            FavNode::Folder { name, .. } => name.clone(),
            FavNode::Log { favorite, .. } => favorite.display_name().to_string(),
        }
    }

    /// ¿Es `id` este nodo o uno de su subárbol?
    pub fn contains(&self, id: u64) -> bool {
        self.id() == id
            || matches!(self, FavNode::Folder { children, .. } if children.iter().any(|c| c.contains(id)))
    }
}

fn count_logs_in(nodes: &[FavNode]) -> usize {
    nodes
        .iter()
        .map(|n| match n {
            FavNode::Log { .. } => 1,
            FavNode::Folder { children, .. } => count_logs_in(children),
        })
        .sum()
}

/// Versión 2: `Favorite::pattern` vacío = sin perfil asignado (se abre con el
/// perfil por defecto). En la v1 todo favorito guardaba el regex activo al
/// añadirlo, casi siempre el Genérico, aunque nadie lo hubiera elegido.
pub const FAVORITES_VERSION: u32 = 2;

/// Fichero de configuración (JSON versionado).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FavoritesFile {
    pub version: u32,
    #[serde(default)]
    pub next_id: u64,
    #[serde(default)]
    pub roots: Vec<FavNode>,
}

impl Default for FavoritesFile {
    fn default() -> Self {
        Self {
            version: FAVORITES_VERSION,
            next_id: 1,
            roots: Vec::new(),
        }
    }
}

/// Formato legacy (lista plana con nombre de perfil en vez de patrón).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LegacyFavorite {
    #[serde(default)]
    path: String,
    #[serde(default)]
    alias: String,
    #[serde(default)]
    profile_name: String,
}

fn config_path() -> Option<std::path::PathBuf> {
    crate::paths::config_file("favorites.json")
}

fn resolve_legacy_pattern(profile_name: &str) -> String {
    let builtins = crate::profile::builtin_profiles();
    if let Some(p) = builtins.iter().find(|p| p.name == profile_name) {
        return p.pattern.clone();
    }
    // El favorito guardaba un "Custom": sin patrón recuperable, genérico.
    builtins
        .first()
        .map(|p| p.pattern.clone())
        .unwrap_or_default()
}

pub fn load_favorites() -> FavoritesFile {
    let Some(p) = config_path() else {
        return FavoritesFile::default();
    };
    let Ok(data) = std::fs::read_to_string(&p) else {
        return FavoritesFile::default();
    };
    // 1. Formato nuevo (árbol).
    if let Ok(mut ff) = serde_json::from_str::<FavoritesFile>(&data) {
        if ff.version == 1 || ff.version == FAVORITES_VERSION {
            // Sanea next_id por si el fichero se editó a mano.
            let max = max_id(&ff.roots);
            ff.next_id = ff.next_id.max(max + 1).max(1);
            let mut changed = ff.upgrade_patterns();
            if ff.version == 1 {
                ff.unassign_generic_patterns();
                ff.version = FAVORITES_VERSION;
                changed = true;
            }
            if changed {
                save_favorites(&ff);
            }
            return ff;
        }
    }
    // 2. Formato legacy (lista plana): migra a raíces del árbol.
    if let Ok(legacy) = serde_json::from_str::<Vec<LegacyFavorite>>(&data) {
        let mut ff = FavoritesFile::default();
        for l in legacy {
            if l.path.trim().is_empty() {
                continue;
            }
            let alias = if l.alias.is_empty() {
                Path::new(&l.path)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| l.path.clone())
            } else {
                l.alias
            };
            let id = ff.alloc_id();
            ff.roots.push(FavNode::Log {
                id,
                favorite: Favorite {
                    path: l.path,
                    alias,
                    pattern: resolve_legacy_pattern(&l.profile_name),
                },
            });
        }
        save_favorites(&ff);
        return ff;
    }
    FavoritesFile::default()
}

pub fn save_favorites(favs: &FavoritesFile) {
    // Los tests no escriben la configuración real del usuario.
    if cfg!(test) {
        return;
    }
    let Some(p) = config_path() else { return };
    if let Ok(json) = serde_json::to_string_pretty(favs) {
        let _ = std::fs::write(p, json);
    }
}

fn max_id(nodes: &[FavNode]) -> u64 {
    let mut m = 0;
    for n in nodes {
        m = m.max(n.id());
        if let FavNode::Folder { children, .. } = n {
            m = m.max(max_id(children));
        }
    }
    m
}

impl FavoritesFile {
    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        id
    }

    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    /// Sustituye los patrones predefinidos antiguos (con bugs) guardados en
    /// los favoritos por los actuales. Devuelve si cambió algo.
    pub fn upgrade_patterns(&mut self) -> bool {
        fn rec(nodes: &mut [FavNode]) -> bool {
            let mut changed = false;
            for n in nodes.iter_mut() {
                match n {
                    FavNode::Log { favorite, .. } => {
                        if let Some(p) = crate::profile::upgrade_legacy_pattern(&favorite.pattern) {
                            favorite.pattern = p;
                            changed = true;
                        }
                    }
                    FavNode::Folder { children, .. } => changed |= rec(children),
                }
            }
            changed
        }
        rec(&mut self.roots)
    }

    /// Migración v1 → v2: el patrón Genérico se guardaba por inercia (era el
    /// activo al añadir el favorito), así que pasa a "sin perfil asignado".
    pub fn unassign_generic_patterns(&mut self) {
        let generic = crate::profile::builtin_profiles()
            .into_iter()
            .next()
            .map(|p| p.pattern)
            .unwrap_or_default();
        fn rec(nodes: &mut [FavNode], generic: &str) {
            for n in nodes.iter_mut() {
                match n {
                    FavNode::Log { favorite, .. } if favorite.pattern == generic => {
                        favorite.pattern.clear();
                    }
                    FavNode::Log { .. } => {}
                    FavNode::Folder { children, .. } => rec(children, generic),
                }
            }
        }
        rec(&mut self.roots, &generic);
    }

    pub fn count_logs(&self) -> usize {
        count_logs_in(&self.roots)
    }

    /// Logs que se quitarían con el nodo `id`: 1 si es un log, los de todo su
    /// subárbol si es una carpeta.
    pub fn count_logs_under(&self, id: u64) -> usize {
        match self.find(id) {
            Some(FavNode::Log { .. }) => 1,
            Some(FavNode::Folder { children, .. }) => count_logs_in(children),
            None => 0,
        }
    }

    pub fn find(&self, id: u64) -> Option<&FavNode> {
        fn rec<'a>(nodes: &'a [FavNode], id: u64) -> Option<&'a FavNode> {
            for n in nodes {
                if n.id() == id {
                    return Some(n);
                }
                if let FavNode::Folder { children, .. } = n {
                    if let Some(f) = rec(children, id) {
                        return Some(f);
                    }
                }
            }
            None
        }
        rec(&self.roots, id)
    }

    pub fn find_mut(&mut self, id: u64) -> Option<&mut FavNode> {
        fn rec<'a>(nodes: &'a mut [FavNode], id: u64) -> Option<&'a mut FavNode> {
            for n in nodes.iter_mut() {
                if n.id() == id {
                    return Some(n);
                }
                if let FavNode::Folder { children, .. } = n {
                    if let Some(f) = rec(children, id) {
                        return Some(f);
                    }
                }
            }
            None
        }
        rec(&mut self.roots, id)
    }

    pub fn favorite(&self, id: u64) -> Option<&Favorite> {
        match self.find(id) {
            Some(FavNode::Log { favorite, .. }) => Some(favorite),
            _ => None,
        }
    }

    /// `(parent_id, índice dentro del padre)`. Raíz → `(None, idx)`.
    pub fn locate(&self, id: u64) -> Option<(Option<u64>, usize)> {
        fn rec(nodes: &[FavNode], id: u64, parent: Option<u64>) -> Option<(Option<u64>, usize)> {
            for (i, n) in nodes.iter().enumerate() {
                if n.id() == id {
                    return Some((parent, i));
                }
                if let FavNode::Folder { id: fid, children, .. } = n {
                    if let Some(r) = rec(children, id, Some(*fid)) {
                        return Some(r);
                    }
                }
            }
            None
        }
        rec(&self.roots, id, None)
    }

    /// ¿Está `id` dentro del subárbol de `ancestor` (incluido él mismo)?
    pub fn is_within(&self, ancestor: u64, id: u64) -> bool {
        if ancestor == id {
            return true;
        }
        let Some(node) = self.find(ancestor) else {
            return false;
        };
        let FavNode::Folder { children, .. } = node else {
            return false;
        };
        fn rec(nodes: &[FavNode], id: u64) -> bool {
            nodes.iter().any(|n| {
                n.id() == id
                    || matches!(n, FavNode::Folder { children, .. } if rec(children, id))
            })
        }
        rec(children, id)
    }

    fn children_mut(&mut self, parent: Option<u64>) -> Option<&mut Vec<FavNode>> {
        match parent {
            None => Some(&mut self.roots),
            Some(pid) => match self.find_mut(pid) {
                Some(FavNode::Folder { children, .. }) => Some(children),
                _ => None,
            },
        }
    }

    /// Extrae el nodo (con su subárbol) del árbol.
    pub fn remove(&mut self, id: u64) -> Option<FavNode> {
        let (parent, idx) = self.locate(id)?;
        let children = self.children_mut(parent)?;
        if idx < children.len() {
            Some(children.remove(idx))
        } else {
            None
        }
    }

    pub fn insert_at(&mut self, parent: Option<u64>, index: usize, node: FavNode) {
        if let Some(children) = self.children_mut(parent) {
            let idx = index.min(children.len());
            children.insert(idx, node);
        } else {
            // Padre desaparecido: a raíz para no perder el nodo.
            self.roots.push(node);
        }
    }

    /// Añade al final de la carpeta (`None` = raíz).
    pub fn push_into(&mut self, parent: Option<u64>, node: FavNode) {
        if let Some(children) = self.children_mut(parent) {
            children.push(node);
        } else {
            self.roots.push(node);
        }
    }

    /// Mueve `id` justo antes de `target`. Falso si es ilegal o no existen.
    pub fn move_before(&mut self, id: u64, target: u64) -> bool {
        if id == target || self.is_within(id, target) {
            return false;
        }
        let node = match self.remove(id) {
            Some(n) => n,
            None => return false,
        };
        let Some((parent, idx)) = self.locate(target) else {
            self.roots.push(node);
            return false;
        };
        self.insert_at(parent, idx, node);
        true
    }

    /// Mueve `id` justo después de `target`.
    pub fn move_after(&mut self, id: u64, target: u64) -> bool {
        if id == target || self.is_within(id, target) {
            return false;
        }
        let node = match self.remove(id) {
            Some(n) => n,
            None => return false,
        };
        let Some((parent, idx)) = self.locate(target) else {
            self.roots.push(node);
            return false;
        };
        self.insert_at(parent, idx + 1, node);
        true
    }

    /// Mueve `id` al final de la carpeta (`None` = raíz).
    pub fn move_into(&mut self, id: u64, folder: Option<u64>) -> bool {
        if let Some(fid) = folder {
            if id == fid || self.is_within(id, fid) {
                return false;
            }
            if !matches!(self.find(fid), Some(FavNode::Folder { .. })) {
                return false;
            }
        }
        let node = match self.remove(id) {
            Some(n) => n,
            None => return false,
        };
        let end = match self.children_mut(folder) {
            Some(c) => c.len(),
            None => {
                self.roots.push(node);
                return false;
            }
        };
        self.insert_at(folder, end, node);
        true
    }

    pub fn rename(&mut self, id: u64, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        match self.find_mut(id) {
            Some(FavNode::Folder { name: n, .. }) => {
                *n = name.to_string();
                true
            }
            Some(FavNode::Log { favorite, .. }) => {
                favorite.alias = name.to_string();
                true
            }
            None => false,
        }
    }

    pub fn set_collapsed(&mut self, id: u64, collapsed: bool) {
        if let Some(FavNode::Folder { collapsed: c, .. }) = self.find_mut(id) {
            *c = collapsed;
        }
    }

    /// ¿Existe ya un log con esta ruta en el árbol?
    pub fn contains_path(&self, path: &Path) -> bool {
        fn rec(nodes: &[FavNode], path: &Path) -> bool {
            nodes.iter().any(|n| match n {
                FavNode::Log { favorite, .. } => same_path(&favorite.path, path),
                FavNode::Folder { children, .. } => rec(children, path),
            })
        }
        rec(&self.roots, path)
    }
}

/// Normaliza para comparar duplicados (mayúsculas en Win, separadores).
pub fn same_path(a: &str, b: &Path) -> bool {
    let pa = Path::new(a);
    #[cfg(windows)]
    {
        pa.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    }
    #[cfg(not(windows))]
    {
        pa == b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_with(contents: &str) -> FavoritesFile {
        let mut ff = FavoritesFile::default();
        for (i, name) in contents.split(',').enumerate() {
            let id = ff.alloc_id();
            ff.roots.push(FavNode::Log {
                id,
                favorite: Favorite {
                    path: format!("/tmp/{name}.log"),
                    alias: format!("log{i}"),
                    pattern: ".*".to_string(),
                },
            });
        }
        ff
    }

    #[test]
    fn move_before_reorders_within_same_parent() {
        let mut ff = file_with("a,b,c");
        let ids: Vec<u64> = ff.roots.iter().map(|n| n.id()).collect();
        assert!(ff.move_before(ids[2], ids[0]));
        let order: Vec<u64> = ff.roots.iter().map(|n| n.id()).collect();
        assert_eq!(order, vec![ids[2], ids[0], ids[1]]);
    }

    #[test]
    fn move_into_folder_and_back_to_root() {
        let mut ff = file_with("a,b");
        let fid = ff.alloc_id();
        ff.roots.push(FavNode::Folder {
            id: fid,
            name: "f".to_string(),
            collapsed: false,
            children: vec![],
        });
        let log = ff.roots[0].id();
        assert!(ff.move_into(log, Some(fid)));
        assert_eq!(ff.locate(log), Some((Some(fid), 0)));
        assert!(ff.move_into(log, None));
        assert_eq!(ff.locate(log).map(|(p, _)| p), Some(None));
    }

    #[test]
    fn cannot_move_folder_into_itself_or_descendant() {
        let mut ff = FavoritesFile::default();
        let f1 = ff.alloc_id();
        let log = ff.alloc_id();
        ff.roots.push(FavNode::Folder {
            id: f1,
            name: "f1".to_string(),
            collapsed: false,
            children: vec![FavNode::Log {
                id: log,
                favorite: Favorite {
                    path: "/tmp/x.log".to_string(),
                    alias: "x".to_string(),
                    pattern: ".*".to_string(),
                },
            }],
        });
        assert!(!ff.move_into(f1, Some(f1)));
        assert!(!ff.move_into(f1, Some(log))); // ni a un no-carpeta
        // mover la carpeta a raíz (no-op legal vía move_into None)
        assert!(ff.move_into(f1, None));
    }

    #[test]
    fn upgrade_patterns_replaces_legacy_builtins_in_folders() {
        let (name, old) = crate::profile::LEGACY_BUILTIN_PATTERNS[0];
        let current = crate::profile::builtin_profiles()
            .into_iter()
            .find(|p| p.name == name)
            .map(|p| p.pattern)
            .unwrap();
        let mut ff = file_with("custom");
        let fid = ff.alloc_id();
        let lid = ff.alloc_id();
        ff.roots.push(FavNode::Folder {
            id: fid,
            name: "f".to_string(),
            collapsed: false,
            children: vec![FavNode::Log {
                id: lid,
                favorite: Favorite {
                    path: "/tmp/old.log".to_string(),
                    alias: "old".to_string(),
                    pattern: old.to_string(),
                },
            }],
        });
        assert!(ff.upgrade_patterns());
        let pattern = |ff: &FavoritesFile, id| ff.favorite(id).map(|f| f.pattern.clone());
        assert_eq!(pattern(&ff, lid), Some(current));
        // El patrón propio del usuario no se toca.
        let custom_id = ff.roots[0].id();
        assert_eq!(pattern(&ff, custom_id).as_deref(), Some(".*"));
        assert!(!ff.upgrade_patterns(), "segunda pasada sin cambios");
    }

    #[test]
    fn count_logs_under_and_contains_cover_the_subtree() {
        let mut ff = file_with("a");
        let outer = ff.alloc_id();
        let inner = ff.alloc_id();
        let (l1, l2) = (ff.alloc_id(), ff.alloc_id());
        let log = |id: u64| FavNode::Log {
            id,
            favorite: Favorite {
                path: format!("/tmp/{id}.log"),
                alias: String::new(),
                pattern: ".*".to_string(),
            },
        };
        ff.roots.push(FavNode::Folder {
            id: outer,
            name: "outer".to_string(),
            collapsed: false,
            children: vec![
                log(l1),
                FavNode::Folder {
                    id: inner,
                    name: "inner".to_string(),
                    collapsed: true,
                    children: vec![log(l2)],
                },
            ],
        });
        assert_eq!(ff.count_logs_under(outer), 2);
        assert_eq!(ff.count_logs_under(inner), 1);
        assert_eq!(ff.count_logs_under(l1), 1);
        assert_eq!(ff.count_logs_under(999), 0);
        let node = ff.remove(outer).unwrap();
        assert!(node.contains(outer) && node.contains(l2));
        assert!(!node.contains(ff.roots[0].id()));
    }

    #[test]
    fn legacy_migration_resolves_pattern() {
        let legacy = r#"[{"path":"/tmp/a.log","alias":"a","profile_name":"Syslog"}]"#;
        let parsed: Vec<LegacyFavorite> = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed[0].profile_name, "Syslog");
        let pat = resolve_legacy_pattern("Syslog");
        assert!(pat.contains("?P<host>"), "debe resolver al patrón Syslog");
        let pat2 = resolve_legacy_pattern("Custom");
        assert!(!pat2.is_empty());
    }
}
