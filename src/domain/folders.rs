//! Multi-level nested Room Folder Tree engine (100% parity with `src/room-folders.js`).
//!
//! Preserves Chatwork server ordering per level, supports custom sibling ordering,
//! prevents cycles (up to 100 levels), deduplicates rooms already shown inside child
//! branches, sorts rooms inside each folder (pinned -> unread/mention -> server order),
//! supports optional uncategorized merge, and exports/imports `thk-chat.folder-tree` v1 JSON.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const FOLDER_TREE_FORMAT: &str = "thk-chat.folder-tree";
pub const FOLDER_TREE_VERSION: u32 = 1;
const MAX_TREE_DEPTH: usize = 100;
const MAX_IMPORT_FOLDERS: usize = 5_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CategoryRecord {
    pub id: String,
    pub name: String,
    pub room_ids: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderNode {
    pub id: String,
    pub name: String,
    pub parent_id: String,
    pub room_ids: Vec<u64>,
    pub children: Vec<FolderNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatFolderNode {
    pub id: String,
    pub name: String,
    pub parent_id: String,
    pub depth: usize,
    pub path: String,
    pub room_ids: Vec<u64>,
    pub child_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FolderPreferences {
    /// Map of `folder_id -> parent_folder_id` (absent or empty means root).
    #[serde(default)]
    pub parents: HashMap<String, String>,
    /// Map of `parent_id` (`""` for root) -> ordered list of child folder IDs.
    #[serde(default)]
    pub order: HashMap<String, Vec<String>>,
    /// Whether uncategorized rooms are shown merged below the folder tree.
    #[serde(default = "default_merge_enabled")]
    pub merge_uncategorized: bool,
    /// Collapsed folder IDs in the sidebar.
    #[serde(default)]
    pub collapsed: HashSet<String>,
}

impl Default for FolderPreferences {
    fn default() -> Self {
        Self {
            parents: HashMap::new(),
            order: HashMap::new(),
            merge_uncategorized: default_merge_enabled(),
            collapsed: HashSet::new(),
        }
    }
}

fn default_merge_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExportedFolderEntry {
    pub id: String,
    pub name: String,
    pub parent_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FolderTreeExport {
    pub format: String,
    pub version: u32,
    pub account_id: String,
    pub exported_at: String,
    pub folders: Vec<ExportedFolderEntry>,
    #[serde(default)]
    pub order: HashMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPreview {
    pub merged_parents: HashMap<String, String>,
    pub merged_order: HashMap<String, Vec<String>>,
    pub count: usize,
    pub skipped: usize,
    pub changes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderError {
    InvalidFile,
    WrongAccount,
    CycleDetected,
    InvalidParent,
    CategoryNotFound,
}

impl std::fmt::Display for FolderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidFile => write!(f, "File cây thư mục không hợp lệ hoặc không được hỗ trợ."),
            Self::WrongAccount => write!(f, "File này thuộc tài khoản Chatwork khác."),
            Self::CycleDetected => write!(f, "Cây thư mục bị lặp hoặc có quá nhiều cấp."),
            Self::InvalidParent => write!(f, "Không thể chọn chính thư mục này hoặc thư mục con làm cha."),
            Self::CategoryNotFound => write!(f, "Danh mục không tồn tại hoặc đã thay đổi."),
        }
    }
}

/// Metadata needed to sort rooms inside a folder or the uncategorized section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomSortKey {
    pub room_id: u64,
    pub sticky: bool,
    pub is_muted: bool,
    pub mention_num: u32,
    pub unread_num: u32,
    pub last_update_time: i64,
    pub server_index: usize,
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !matches!(id, "__proto__" | "constructor" | "prototype")
}

/// Sort sibling nodes by explicit preferred order while preserving server order for unranked items.
pub fn sort_siblings(nodes: Vec<FolderNode>, preferred_ids: Option<&[String]>) -> Vec<FolderNode> {
    let Some(preferred) = preferred_ids else {
        return nodes;
    };
    if preferred.is_empty() {
        return nodes;
    }
    let rank_map: HashMap<&str, usize> = preferred
        .iter()
        .enumerate()
        .map(|(idx, id)| (id.as_str(), idx))
        .collect();
    let mut indexed: Vec<(usize, FolderNode)> = nodes.into_iter().enumerate().collect();
    indexed.sort_by_key(|(orig_idx, node)| {
        let rank = rank_map.get(node.id.as_str()).copied().unwrap_or(100_000);
        (rank, *orig_idx)
    });
    indexed.into_iter().map(|(_, n)| n).collect()
}

/// Build a cycle-safe folder tree from flat Chatwork categories + local parent & order maps.
pub fn build_tree(
    categories: &[CategoryRecord],
    parents: &HashMap<String, String>,
    order_map: &HashMap<String, Vec<String>>,
) -> Vec<FolderNode> {
    let id_set: HashSet<&str> = categories.iter().map(|c| c.id.as_str()).collect();
    let mut resolved_parent: HashMap<String, String> = HashMap::new();

    for cat in categories {
        let raw_parent = parents.get(&cat.id).map(String::as_str).unwrap_or("");
        if raw_parent.is_empty() || !id_set.contains(raw_parent) {
            continue;
        }
        // Cycle & depth check
        let mut seen = HashSet::new();
        seen.insert(cat.id.as_str());
        let mut cur = raw_parent;
        let mut valid = true;
        while !cur.is_empty() && id_set.contains(cur) {
            if !seen.insert(cur) || seen.len() >= MAX_TREE_DEPTH {
                valid = false;
                break;
            }
            cur = parents.get(cur).map(String::as_str).unwrap_or("");
        }
        if valid {
            resolved_parent.insert(cat.id.clone(), raw_parent.to_string());
        }
    }

    let mut children_by_parent: HashMap<String, Vec<&CategoryRecord>> = HashMap::new();
    for cat in categories {
        let parent_key = resolved_parent.get(&cat.id).cloned().unwrap_or_default();
        children_by_parent.entry(parent_key).or_default().push(cat);
    }

    fn build_branch(
        parent_id: &str,
        children_by_parent: &HashMap<String, Vec<&CategoryRecord>>,
        order_map: &HashMap<String, Vec<String>>,
    ) -> Vec<FolderNode> {
        let Some(entries) = children_by_parent.get(parent_id) else {
            return Vec::new();
        };
        let nodes: Vec<FolderNode> = entries
            .iter()
            .map(|cat| FolderNode {
                id: cat.id.clone(),
                name: cat.name.clone(),
                parent_id: parent_id.to_string(),
                room_ids: cat.room_ids.clone(),
                children: build_branch(&cat.id, children_by_parent, order_map),
            })
            .collect();
        sort_siblings(nodes, order_map.get(parent_id).map(Vec::as_slice))
    }

    build_branch("", &children_by_parent, order_map)
}

/// Flatten a tree depth-first with depth & breadcrumb path (`Parent / Child`).
pub fn flatten_tree(tree: &[FolderNode]) -> Vec<FlatFolderNode> {
    fn walk(nodes: &[FolderNode], depth: usize, prefix: &str, out: &mut Vec<FlatFolderNode>) {
        for node in nodes {
            let path = format!("{prefix}{}", node.name);
            out.push(FlatFolderNode {
                id: node.id.clone(),
                name: node.name.clone(),
                parent_id: node.parent_id.clone(),
                depth,
                path: path.clone(),
                room_ids: node.room_ids.clone(),
                child_count: node.children.len(),
            });
            walk(&node.children, depth + 1, &format!("{path} / "), out);
        }
    }
    let mut out = Vec::new();
    walk(tree, 0, "", &mut out);
    out
}

/// Check whether `candidate_parent` is a valid parent for `folder_id` (no self-parent or cycle).
pub fn is_valid_parent(
    categories: &[CategoryRecord],
    parents: &HashMap<String, String>,
    folder_id: &str,
    candidate_parent: &str,
) -> bool {
    if candidate_parent.is_empty() {
        return true;
    }
    let tree = build_tree(categories, parents, &HashMap::new());
    let flat: HashMap<String, String> = flatten_tree(&tree)
        .into_iter()
        .map(|n| (n.id, n.parent_id))
        .collect();
    let mut seen = HashSet::new();
    seen.insert(folder_id);
    let mut next = candidate_parent;
    while !next.is_empty() {
        if !flat.contains_key(next) || !seen.insert(next) || seen.len() >= MAX_TREE_DEPTH {
            return false;
        }
        next = flat.get(next).map(String::as_str).unwrap_or("");
    }
    true
}

/// Reparent a folder and optionally set its 1-based sibling position.
pub fn reparent_and_position(
    categories: &[CategoryRecord],
    prefs: &mut FolderPreferences,
    folder_id: &str,
    new_parent: &str,
    one_based_position: Option<usize>,
) -> Result<(), FolderError> {
    if !categories.iter().any(|c| c.id == folder_id) {
        return Err(FolderError::CategoryNotFound);
    }
    if !is_valid_parent(categories, &prefs.parents, folder_id, new_parent) {
        return Err(FolderError::InvalidParent);
    }
    let old_parent = prefs.parents.get(folder_id).cloned().unwrap_or_default();
    if new_parent.is_empty() {
        prefs.parents.remove(folder_id);
    } else {
        prefs.parents.insert(folder_id.to_string(), new_parent.to_string());
    }

    if let Some(pos) = one_based_position {
        // Remove from old parent's explicit order if moved
        if old_parent != new_parent {
            if let Some(old_list) = prefs.order.get_mut(&old_parent) {
                old_list.retain(|id| id != folder_id);
            }
        }
        let tree = build_tree(categories, &prefs.parents, &prefs.order);
        let mut sibling_ids: Vec<String> = if new_parent.is_empty() {
            tree.iter().map(|n| n.id.clone()).collect()
        } else {
            find_node(&tree, new_parent)
                .map(|n| n.children.iter().map(|c| c.id.clone()).collect())
                .unwrap_or_default()
        };
        sibling_ids.retain(|id| id != folder_id);
        let insert_idx = pos.saturating_sub(1).min(sibling_ids.len());
        sibling_ids.insert(insert_idx, folder_id.to_string());
        prefs.order.insert(new_parent.to_string(), sibling_ids);
    }

    Ok(())
}

fn find_node<'a>(nodes: &'a [FolderNode], target_id: &str) -> Option<&'a FolderNode> {
    for node in nodes {
        if node.id == target_id {
            return Some(node);
        }
        if let Some(found) = find_node(&node.children, target_id) {
            return Some(found);
        }
    }
    None
}

/// Collect all room IDs appearing anywhere inside child subtrees of `node`.
pub fn descendant_room_ids(node: &FolderNode) -> HashSet<u64> {
    fn walk(children: &[FolderNode], out: &mut HashSet<u64>) {
        for child in children {
            out.extend(child.room_ids.iter().copied());
            walk(&child.children, out);
        }
    }
    let mut out = HashSet::new();
    walk(&node.children, &mut out);
    out
}

/// Collect all room IDs categorized inside ANY folder in the tree.
pub fn all_categorized_room_ids(tree: &[FolderNode]) -> HashSet<u64> {
    fn walk(nodes: &[FolderNode], out: &mut HashSet<u64>) {
        for node in nodes {
            out.extend(node.room_ids.iter().copied());
            walk(&node.children, out);
        }
    }
    let mut out = HashSet::new();
    walk(tree, &mut out);
    out
}

/// Sort rooms inside a folder (or sidebar section) by strict priority tiers:
/// 0. Pinned + Unmuted TO mention
/// 1. Pinned + Unmuted Unread
/// 2. Pinned (read or muted)
/// 3. Unmuted TO mention
/// 4. Unmuted Unread
/// 5. Muted Unread / TO
/// 6. Read rooms
///
/// Within every tier: most recent `last_update_time` FIRST, then `server_index` ASC.
pub fn sort_rooms_for_folder(mut keys: Vec<RoomSortKey>) -> Vec<u64> {
    keys.sort_by_key(|k| {
        let priority = if k.sticky && !k.is_muted && k.mention_num > 0 {
            0u8
        } else if k.sticky && !k.is_muted && k.unread_num > 0 {
            1u8
        } else if k.sticky {
            2u8
        } else if !k.is_muted && k.mention_num > 0 {
            3u8
        } else if !k.is_muted && k.unread_num > 0 {
            4u8
        } else if k.is_muted && (k.mention_num > 0 || k.unread_num > 0) {
            5u8
        } else {
            6u8
        };
        (priority, std::cmp::Reverse(k.last_update_time), k.server_index)
    });
    keys.into_iter().map(|k| k.room_id).collect()
}

/// Export folder hierarchy in `thk-chat.folder-tree` v1 JSON format (100% compatible with legacy export).
pub fn export_tree(
    account_id: &str,
    categories: &[CategoryRecord],
    prefs: &FolderPreferences,
) -> FolderTreeExport {
    let tree = build_tree(categories, &prefs.parents, &prefs.order);
    let parent_lookup: HashMap<String, String> = flatten_tree(&tree)
        .into_iter()
        .map(|n| (n.id, n.parent_id))
        .collect();
    let folders = categories
        .iter()
        .map(|c| ExportedFolderEntry {
            id: c.id.clone(),
            name: c.name.clone(),
            parent_id: parent_lookup.get(&c.id).cloned().unwrap_or_default(),
        })
        .collect();
    FolderTreeExport {
        format: FOLDER_TREE_FORMAT.to_string(),
        version: FOLDER_TREE_VERSION,
        account_id: account_id.to_string(),
        exported_at: chrono::Utc::now().to_rfc3339(),
        folders,
        order: prefs.order.clone(),
    }
}

/// Validate and preview a `thk-chat.folder-tree` v1 import before committing.
pub fn preview_import(
    data: &FolderTreeExport,
    account_id: &str,
    categories: &[CategoryRecord],
    current_prefs: &FolderPreferences,
) -> Result<ImportPreview, FolderError> {
    if data.format != FOLDER_TREE_FORMAT
        || data.version != FOLDER_TREE_VERSION
        || data.folders.len() > MAX_IMPORT_FOLDERS
    {
        return Err(FolderError::InvalidFile);
    }
    if data.account_id != account_id {
        return Err(FolderError::WrongAccount);
    }

    let mut imported: HashMap<&str, &str> = HashMap::new();
    for entry in &data.folders {
        if !is_valid_id(&entry.id)
            || (!entry.parent_id.is_empty() && !is_valid_id(&entry.parent_id))
            || imported.contains_key(entry.id.as_str())
        {
            return Err(FolderError::InvalidFile);
        }
        imported.insert(entry.id.as_str(), entry.parent_id.as_str());
    }
    for &parent in imported.values() {
        if !parent.is_empty() && !imported.contains_key(parent) {
            return Err(FolderError::InvalidFile);
        }
    }
    validate_graph(&imported)?;

    let existing: HashSet<&str> = categories.iter().map(|c| c.id.as_str()).collect();
    let mut merged_parents = current_prefs.parents.clone();
    let mut count = 0usize;
    let mut skipped = 0usize;
    let mut changes = 0usize;

    for (&id, &parent) in &imported {
        if !existing.contains(id) || (!parent.is_empty() && !existing.contains(parent)) {
            skipped += 1;
            continue;
        }
        let prev = current_prefs.parents.get(id).map(String::as_str).unwrap_or("");
        if prev != parent {
            changes += 1;
        }
        if parent.is_empty() {
            merged_parents.remove(id);
        } else {
            merged_parents.insert(id.to_string(), parent.to_string());
        }
        count += 1;
    }

    // Re-validate merged graph against device-only branches
    let merged_graph: HashMap<&str, &str> = categories
        .iter()
        .map(|c| {
            let p = merged_parents
                .get(&c.id)
                .map(String::as_str)
                .unwrap_or("");
            (c.id.as_str(), p)
        })
        .collect();
    validate_graph(&merged_graph)?;

    let mut merged_order = current_prefs.order.clone();
    for (k, v) in &data.order {
        merged_order.insert(k.clone(), v.clone());
    }

    Ok(ImportPreview {
        merged_parents,
        merged_order,
        count,
        skipped,
        changes,
    })
}

fn validate_graph(graph: &HashMap<&str, &str>) -> Result<(), FolderError> {
    for &id in graph.keys() {
        let mut seen = HashSet::new();
        let mut next = id;
        while !next.is_empty() && graph.contains_key(next) {
            if !seen.insert(next) || seen.len() >= MAX_TREE_DEPTH {
                return Err(FolderError::CycleDetected);
            }
            next = graph.get(next).copied().unwrap_or("");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_categories() -> Vec<CategoryRecord> {
        vec![
            CategoryRecord { id: "1".into(), name: "Projects".into(), room_ids: vec![10, 20, 30] },
            CategoryRecord { id: "2".into(), name: "Backend".into(), room_ids: vec![20] },
            CategoryRecord { id: "3".into(), name: "HR".into(), room_ids: vec![40] },
        ]
    }

    #[test]
    fn builds_nested_tree_and_deduplicates_descendant_rooms() {
        let cats = sample_categories();
        let mut parents = HashMap::new();
        parents.insert("2".into(), "1".into());
        let tree = build_tree(&cats, &parents, &HashMap::new());
        assert_eq!(tree.len(), 2);
        assert_eq!(tree[0].id, "1");
        assert_eq!(tree[0].children.len(), 1);
        assert_eq!(tree[0].children[0].id, "2");
        assert!(descendant_room_ids(&tree[0]).contains(&20));
        assert!(!descendant_room_ids(&tree[0]).contains(&10));
    }

    #[test]
    fn prevents_self_and_descendant_cycles() {
        let cats = sample_categories();
        let mut prefs = FolderPreferences::default();
        reparent_and_position(&cats, &mut prefs, "2", "1", None).unwrap();
        assert!(!is_valid_parent(&cats, &prefs.parents, "1", "2"));
        assert!(!is_valid_parent(&cats, &prefs.parents, "1", "1"));
        assert!(matches!(
            reparent_and_position(&cats, &mut prefs, "1", "2", None),
            Err(FolderError::InvalidParent)
        ));
    }

    #[test]
    fn sorts_rooms_pinned_then_to_then_unread_then_muted_then_read_and_recent() {
        let sorted = sort_rooms_for_folder(vec![
            RoomSortKey { room_id: 1, sticky: false, is_muted: false, mention_num: 0, unread_num: 0, last_update_time: 500, server_index: 0 },
            RoomSortKey { room_id: 2, sticky: false, is_muted: false, mention_num: 0, unread_num: 5, last_update_time: 100, server_index: 1 },
            RoomSortKey { room_id: 3, sticky: true,  is_muted: false, mention_num: 0, unread_num: 0, last_update_time: 100, server_index: 2 },
            RoomSortKey { room_id: 4, sticky: false, is_muted: false, mention_num: 1, unread_num: 0, last_update_time: 100, server_index: 3 },
            RoomSortKey { room_id: 5, sticky: false, is_muted: true,  mention_num: 0, unread_num: 3, last_update_time: 900, server_index: 4 },
            RoomSortKey { room_id: 6, sticky: true,  is_muted: false, mention_num: 2, unread_num: 2, last_update_time: 100, server_index: 5 },
            RoomSortKey { room_id: 7, sticky: true,  is_muted: false, mention_num: 0, unread_num: 4, last_update_time: 100, server_index: 6 },
            RoomSortKey { room_id: 8, sticky: false, is_muted: false, mention_num: 0, unread_num: 1, last_update_time: 800, server_index: 7 },
            RoomSortKey { room_id: 9, sticky: false, is_muted: false, mention_num: 0, unread_num: 0, last_update_time: 950, server_index: 8 },
            RoomSortKey { room_id: 10, sticky: true, is_muted: true,  mention_num: 1, unread_num: 1, last_update_time: 200, server_index: 9 },
        ]);
        // Tier 0: 6 (pinned+TO)
        // Tier 1: 7 (pinned+unread)
        // Tier 2: 10 (pinned muted ts=200), 3 (pinned read ts=100)
        // Tier 3: 4 (unmuted TO)
        // Tier 4: 8 (unmuted unread ts=800), 2 (unmuted unread ts=100)
        // Tier 5: 5 (muted unread)
        // Tier 6: 9 (read ts=950), 1 (read ts=500)
        assert_eq!(sorted, vec![6, 7, 10, 3, 4, 8, 2, 5, 9, 1]);
    }

    #[test]
    fn export_and_import_roundtrip_validates_account_and_cycles() {
        let cats = sample_categories();
        let mut prefs = FolderPreferences::default();
        reparent_and_position(&cats, &mut prefs, "2", "1", Some(1)).unwrap();
        let exported = export_tree("555", &cats, &prefs);
        assert_eq!(exported.format, FOLDER_TREE_FORMAT);

        // Wrong account fails
        assert!(matches!(
            preview_import(&exported, "999", &cats, &FolderPreferences::default()),
            Err(FolderError::WrongAccount)
        ));

        // Same account applies cleanly
        let preview = preview_import(&exported, "555", &cats, &FolderPreferences::default()).unwrap();
        assert_eq!(preview.count, 3);
        assert_eq!(preview.changes, 1);
        assert_eq!(preview.merged_parents.get("2").map(String::as_str), Some("1"));
    }

    #[test]
    fn default_folder_preferences_enables_merge_uncategorized() {
        let prefs = FolderPreferences::default();
        assert!(prefs.merge_uncategorized);
        assert!(prefs.parents.is_empty());
        assert!(prefs.order.is_empty());
        assert!(prefs.collapsed.is_empty());

        let from_empty_json: FolderPreferences = serde_json::from_str("{}").unwrap();
        assert!(from_empty_json.merge_uncategorized);
        assert_eq!(from_empty_json, prefs);
    }
}
