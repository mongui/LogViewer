//! Frequent logs (`favorites.json`): a tree of virtual folders and logs, each
//! log with the profile it opens with.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::paths;
use crate::log::profile::{self, LogProfile};

const FILE: &str = "favorites.json";

/// A frequent log file: its path and the profile it is parsed with.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Favorite {
    pub path: String,
    pub alias: String,
    /// Profile it opens with (id, see `LogProfile::id`). `None` and no
    /// `pattern` = unassigned: it opens with the default profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<u64>,
    /// Own regex: only for logs in Custom (empty when using a profile).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pattern: String,
}

impl Favorite {
    pub fn new(path: &Path) -> Self {
        let abs = path.to_string_lossy().to_string();
        let alias = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| abs.clone());
        Self {
            path: abs,
            alias,
            profile_id: None,
            pattern: String::new(),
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

/// Node of the favorites tree: a virtual folder or a log.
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

    /// Is `id` this node or one in its subtree?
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

/// Version 3: the profile is stored by id (`Favorite::profile_id`) and the
/// regex only for logs in Custom. Version 2 stored the profile's literal
/// regex; version 1 also stored the active one when the log was added (almost
/// always the generic one) even if nobody had chosen it.
pub const FAVORITES_VERSION: u32 = 3;

/// Config file (versioned JSON).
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

/// Legacy format (flat list with a profile name instead of a pattern).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LegacyFavorite {
    #[serde(default)]
    path: String,
    #[serde(default)]
    alias: String,
    #[serde(default)]
    profile_name: String,
}

fn resolve_legacy_pattern(profile_name: &str) -> String {
    let name = profile::upgrade_legacy_name(profile_name).unwrap_or(profile_name);
    let builtins = profile::builtin_profiles();
    if let Some(p) = builtins.iter().find(|p| p.name == name) {
        return p.pattern.clone();
    }
    // The favorite stored a "Custom": no recoverable pattern, use the generic one.
    builtins
        .first()
        .map(|p| p.pattern.clone())
        .unwrap_or_default()
}

pub fn load_favorites() -> FavoritesFile {
    // 1. Current format (tree).
    if let Some(mut ff) = paths::load_json::<FavoritesFile>(FILE)
        && (1..=FAVORITES_VERSION).contains(&ff.version)
    {
        // Fix next_id in case the file was edited by hand.
        let max = max_id(&ff.roots);
        ff.next_id = ff.next_id.max(max + 1).max(1);
        let mut changed = ff.upgrade_patterns();
        if ff.version == 1 {
            ff.unassign_generic_patterns();
        }
        if ff.version < FAVORITES_VERSION {
            // v2 → v3: moving from regex to profile id is done by
            // `assign_profile_ids` on startup (it needs the profiles).
            ff.version = FAVORITES_VERSION;
            changed = true;
        }
        if changed {
            save_favorites(&ff);
        }
        return ff;
    }
    // 2. Legacy format (flat list): migrated to tree roots.
    if let Some(legacy) = paths::load_json::<Vec<LegacyFavorite>>(FILE) {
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
                    profile_id: None,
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
    paths::save_json(FILE, favs);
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

    /// Replaces old (buggy) built-in patterns stored in the favorites with
    /// the current ones. Returns whether anything changed.
    pub fn upgrade_patterns(&mut self) -> bool {
        let mut changed = false;
        for favorite in self.logs_mut() {
            if let Some(p) = profile::upgrade_legacy_pattern(&favorite.pattern) {
                favorite.pattern = p;
                changed = true;
            }
        }
        changed
    }

    /// v1 → v2 migration: the generic pattern was stored by inertia (it was
    /// the active one when the favorite was added), so it becomes "no profile
    /// assigned".
    pub fn unassign_generic_patterns(&mut self) {
        let generic = profile::builtin_profiles()
            .into_iter()
            .next()
            .map(|p| p.pattern)
            .unwrap_or_default();
        for favorite in self.logs_mut() {
            if favorite.pattern == generic {
                favorite.pattern.clear();
            }
        }
    }

    /// Every favorite (log) in the tree, to modify them.
    fn logs_mut(&mut self) -> Vec<&mut Favorite> {
        fn rec<'a>(nodes: &'a mut [FavNode], out: &mut Vec<&'a mut Favorite>) {
            for n in nodes.iter_mut() {
                match n {
                    FavNode::Log { favorite, .. } => out.push(favorite),
                    FavNode::Folder { children, .. } => rec(children, out),
                }
            }
        }
        let mut out = Vec::new();
        rec(&mut self.roots, &mut out);
        out
    }

    /// Replaces the stored regex with its profile id: a favorite whose regex
    /// is a profile's one now points to that profile (only those matching no
    /// profile stay in Custom). Returns whether anything changed.
    pub fn assign_profile_ids(&mut self, profiles: &[LogProfile]) -> bool {
        let mut changed = false;
        for f in self.logs_mut() {
            if f.pattern.is_empty() {
                continue;
            }
            if let Some(p) = profiles.iter().find(|p| p.pattern == f.pattern) {
                f.profile_id = Some(p.id);
                f.pattern.clear();
                changed = true;
            }
        }
        changed
    }

    /// Profile `id` was deleted: its favorites move to Custom with the regex
    /// it had, so they keep opening the same way. Returns whether anything
    /// changed.
    pub fn profile_deleted(&mut self, id: u64, pattern: &str) -> bool {
        let mut changed = false;
        for f in self.logs_mut() {
            if f.profile_id == Some(id) {
                f.profile_id = None;
                f.pattern = pattern.to_string();
                changed = true;
            }
        }
        changed
    }

    /// Ids of the logs in folder `id` (and its subfolders), in tree order.
    pub fn logs_under(&self, id: u64) -> Vec<u64> {
        fn rec(nodes: &[FavNode], out: &mut Vec<u64>) {
            for n in nodes {
                match n {
                    FavNode::Log { id, .. } => out.push(*id),
                    FavNode::Folder { children, .. } => rec(children, out),
                }
            }
        }
        let mut out = Vec::new();
        if let Some(FavNode::Folder { children, .. }) = self.find(id) {
            rec(children, &mut out);
        }
        out
    }

    pub fn count_logs(&self) -> usize {
        count_logs_in(&self.roots)
    }

    /// Logs that would be removed with node `id`: 1 for a log, those of its
    /// whole subtree for a folder.
    pub fn count_logs_under(&self, id: u64) -> usize {
        match self.find(id) {
            Some(FavNode::Log { .. }) => 1,
            Some(FavNode::Folder { children, .. }) => count_logs_in(children),
            None => 0,
        }
    }

    pub fn find(&self, id: u64) -> Option<&FavNode> {
        fn rec(nodes: &[FavNode], id: u64) -> Option<&FavNode> {
            for n in nodes {
                if n.id() == id {
                    return Some(n);
                }
                if let FavNode::Folder { children, .. } = n
                    && let Some(f) = rec(children, id)
                {
                    return Some(f);
                }
            }
            None
        }
        rec(&self.roots, id)
    }

    pub fn find_mut(&mut self, id: u64) -> Option<&mut FavNode> {
        fn rec(nodes: &mut [FavNode], id: u64) -> Option<&mut FavNode> {
            for n in nodes.iter_mut() {
                if n.id() == id {
                    return Some(n);
                }
                if let FavNode::Folder { children, .. } = n
                    && let Some(f) = rec(children, id)
                {
                    return Some(f);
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

    /// `(parent_id, index within the parent)`. Root → `(None, idx)`.
    pub fn locate(&self, id: u64) -> Option<(Option<u64>, usize)> {
        fn rec(nodes: &[FavNode], id: u64, parent: Option<u64>) -> Option<(Option<u64>, usize)> {
            for (i, n) in nodes.iter().enumerate() {
                if n.id() == id {
                    return Some((parent, i));
                }
                if let FavNode::Folder {
                    id: fid, children, ..
                } = n
                    && let Some(r) = rec(children, id, Some(*fid))
                {
                    return Some(r);
                }
            }
            None
        }
        rec(&self.roots, id, None)
    }

    /// Is `id` inside the subtree of `ancestor` (including itself)?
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
                n.id() == id || matches!(n, FavNode::Folder { children, .. } if rec(children, id))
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

    /// Takes the node (with its subtree) out of the tree.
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
            // Parent gone: to the root so the node isn't lost.
            self.roots.push(node);
        }
    }

    /// Appends to the end of the folder (`None` = root).
    pub fn push_into(&mut self, parent: Option<u64>, node: FavNode) {
        if let Some(children) = self.children_mut(parent) {
            children.push(node);
        } else {
            self.roots.push(node);
        }
    }

    /// Moves `id` right before (`after` = false) or after `target`. False if
    /// the move is illegal or the nodes don't exist.
    fn move_next_to(&mut self, id: u64, target: u64, after: bool) -> bool {
        if id == target || self.is_within(id, target) {
            return false;
        }
        let Some(node) = self.remove(id) else {
            return false;
        };
        let Some((parent, idx)) = self.locate(target) else {
            self.roots.push(node);
            return false;
        };
        self.insert_at(parent, idx + usize::from(after), node);
        true
    }

    /// Moves `id` right before `target`. False if illegal or missing.
    pub fn move_before(&mut self, id: u64, target: u64) -> bool {
        self.move_next_to(id, target, false)
    }

    /// Moves `id` right after `target`.
    pub fn move_after(&mut self, id: u64, target: u64) -> bool {
        self.move_next_to(id, target, true)
    }

    /// Moves several nodes (in that order) right before `target`. Returns how
    /// many were moved.
    pub fn move_many_before(&mut self, ids: &[u64], target: u64) -> usize {
        ids.iter()
            .filter(|&&id| self.move_before(id, target))
            .count()
    }

    /// Moves several nodes (in that order) right after `target`.
    pub fn move_many_after(&mut self, ids: &[u64], target: u64) -> usize {
        // Each one is inserted right after `target`: reversed, they end up in order.
        ids.iter()
            .rev()
            .filter(|&&id| self.move_after(id, target))
            .count()
    }

    /// Moves several nodes (in that order) to the end of the folder.
    pub fn move_many_into(&mut self, ids: &[u64], folder: Option<u64>) -> usize {
        ids.iter().filter(|&&id| self.move_into(id, folder)).count()
    }

    /// Ids in the order they are shown in the tree (without the children of
    /// collapsed folders).
    pub fn visible_order(&self) -> Vec<u64> {
        fn walk(nodes: &[FavNode], out: &mut Vec<u64>) {
            for n in nodes {
                out.push(n.id());
                if let FavNode::Folder {
                    collapsed: false,
                    children,
                    ..
                } = n
                {
                    walk(children, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.roots, &mut out);
        out
    }

    /// Moves `id` to the end of the folder (`None` = root).
    pub fn move_into(&mut self, id: u64, folder: Option<u64>) -> bool {
        if let Some(fid) = folder {
            if id == fid || self.is_within(id, fid) {
                return false;
            }
            if !matches!(self.find(fid), Some(FavNode::Folder { .. })) {
                return false;
            }
        }
        let Some(node) = self.remove(id) else {
            return false;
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

    /// Is there already a log with this path in the tree?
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

/// Normalizes to compare duplicates (case on Windows, separators).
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

    fn log_node(id: u64, path: &str, alias: &str) -> FavNode {
        FavNode::Log {
            id,
            favorite: Favorite {
                path: path.to_string(),
                alias: alias.to_string(),
                profile_id: None,
                pattern: ".*".to_string(),
            },
        }
    }

    fn file_with(contents: &str) -> FavoritesFile {
        let mut ff = FavoritesFile::default();
        for (i, name) in contents.split(',').enumerate() {
            let id = ff.alloc_id();
            ff.roots.push(log_node(
                id,
                &format!("/tmp/{name}.log"),
                &format!("log{i}"),
            ));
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
            children: vec![log_node(log, "/tmp/x.log", "x")],
        });
        assert!(!ff.move_into(f1, Some(f1)));
        assert!(!ff.move_into(f1, Some(log))); // nor into a non-folder
        // Moving the folder to the root (legal no-op through move_into None).
        assert!(ff.move_into(f1, None));
    }

    #[test]
    fn upgrade_patterns_replaces_legacy_builtins_in_folders() {
        let (name, old) = profile::LEGACY_BUILTIN_PATTERNS[0];
        let current = profile::builtin_profiles()
            .into_iter()
            .find(|p| p.name == name)
            .map(|p| p.pattern)
            .unwrap();
        let mut ff = file_with("custom");
        let fid = ff.alloc_id();
        let lid = ff.alloc_id();
        let mut old_log = log_node(lid, "/tmp/old.log", "old");
        if let FavNode::Log { favorite, .. } = &mut old_log {
            favorite.pattern = old.to_string();
        }
        ff.roots.push(FavNode::Folder {
            id: fid,
            name: "f".to_string(),
            collapsed: false,
            children: vec![old_log],
        });
        assert!(ff.upgrade_patterns());
        let pattern = |ff: &FavoritesFile, id| ff.favorite(id).map(|f| f.pattern.clone());
        assert_eq!(pattern(&ff, lid), Some(current));
        // The user's own pattern is left alone.
        let custom_id = ff.roots[0].id();
        assert_eq!(pattern(&ff, custom_id).as_deref(), Some(".*"));
        assert!(!ff.upgrade_patterns(), "second pass without changes");
    }

    #[test]
    fn count_logs_under_and_contains_cover_the_subtree() {
        let mut ff = file_with("a");
        let outer = ff.alloc_id();
        let inner = ff.alloc_id();
        let (l1, l2) = (ff.alloc_id(), ff.alloc_id());
        let log = |id: u64| log_node(id, &format!("/tmp/{id}.log"), "");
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
        assert!(
            pat.contains("?P<host>"),
            "must resolve to the Syslog pattern"
        );
        let pat2 = resolve_legacy_pattern("Custom");
        assert!(!pat2.is_empty());
    }

    #[test]
    fn moving_several_nodes_keeps_their_order() {
        let mut f = FavoritesFile::default();
        let ids: Vec<u64> = ["a", "b", "c", "d"]
            .iter()
            .map(|n| {
                let id = f.alloc_id();
                f.push_into(
                    None,
                    FavNode::Log {
                        id,
                        favorite: Favorite::new(Path::new(&format!("C:/{n}.log"))),
                    },
                );
                id
            })
            .collect();
        let names = |f: &FavoritesFile| f.roots.iter().map(|n| n.label()).collect::<Vec<_>>();
        // a and c after d.
        assert_eq!(f.move_many_after(&[ids[0], ids[2]], ids[3]), 2);
        assert_eq!(names(&f), ["b.log", "d.log", "a.log", "c.log"]);
        // a and c before b.
        assert_eq!(f.move_many_before(&[ids[0], ids[2]], ids[1]), 2);
        assert_eq!(names(&f), ["a.log", "c.log", "b.log", "d.log"]);
        assert_eq!(f.visible_order(), [ids[0], ids[2], ids[1], ids[3]]);
    }
}
