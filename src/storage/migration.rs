//! Import/export and migration helpers for THK Folder Tree v1 JSON files and legacy settings.
//!
//! Supports:
//! - Reading, validating, previewing, applying, and exporting `thk-chat.folder-tree` v1 JSON
//!   via [`crate::domain::folders::FolderTreeExport`] (100% compatible with legacy `room-folders.js`).
//! - Reading and migrating existing `config.json` settings cleanly into `LocalDb` (`toolkit_prefs`).
//! - Importing legacy WebView2 `localStorage` (`thk-toolkit.*`) JSON dumps into `ToolkitPrefs`
//!   and per-account `FolderPreferences`.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domain::folders::{
    preview_import, CategoryRecord, FolderError, FolderPreferences, FolderTreeExport,
    ImportPreview, FOLDER_TREE_FORMAT, FOLDER_TREE_VERSION,
};

use super::db::{LocalDb, StorageError, ThemePreference, META_LAST_HOST};

/// Safety limit for JSON migration/import files (10 MiB).
pub const MAX_MIGRATION_FILE_BYTES: u64 = 10 * 1024 * 1024;

/// Metadata marker recording idempotent legacy `config.json` migration.
pub const META_MIGRATED_CONFIG_V1: &str = "migrated_legacy_config_v1";

/// Errors returned by folder import/export and legacy settings migration helpers.
#[derive(Debug)]
pub enum MigrationError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Folder(FolderError),
    Storage(StorageError),
    FileTooLarge { actual: u64, max: u64 },
    UnsupportedFormat(String),
}

impl fmt::Display for MigrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "migration I/O error: {err}"),
            Self::Json(err) => write!(f, "invalid migration JSON: {err}"),
            Self::Folder(err) => write!(f, "{err}"),
            Self::Storage(err) => write!(f, "{err}"),
            Self::FileTooLarge { actual, max } => {
                write!(f, "import file is too large ({actual} bytes > max {max} bytes)")
            }
            Self::UnsupportedFormat(msg) => write!(f, "unsupported migration format: {msg}"),
        }
    }
}

impl std::error::Error for MigrationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Json(err) => Some(err),
            Self::Storage(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for MigrationError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_json::Error> for MigrationError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

impl From<FolderError> for MigrationError {
    fn from(err: FolderError) -> Self {
        Self::Folder(err)
    }
}

impl From<StorageError> for MigrationError {
    fn from(err: StorageError) -> Self {
        Self::Storage(err)
    }
}

/// Schema-tolerant snapshot of an existing `%APPDATA%\Chatwork\config.json` file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LegacyConfigSnapshot {
    #[serde(default)]
    pub zoom_factor: Option<f64>,
    #[serde(default)]
    pub local_language: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub app_icon: Option<String>,
    #[serde(default)]
    pub theme_mode: Option<String>,
    #[serde(default)]
    pub compact_mode: Option<bool>,
    #[serde(default)]
    pub send_on_enter: Option<bool>,
    #[serde(default)]
    pub sidebar_width: Option<f32>,
    #[serde(default)]
    pub right_panel_width: Option<f32>,
    #[serde(default)]
    pub show_right_panel: Option<bool>,
    #[serde(default)]
    pub chatwork_host: Option<String>,
    #[serde(default)]
    pub pr_project_name: Option<String>,
    #[serde(default)]
    pub custom_shortcuts: Option<HashMap<String, String>>,
    #[serde(default)]
    pub recent_emojis: Option<Vec<String>>,
    #[serde(default)]
    pub muted_room_ids: Option<HashSet<u64>>,
    #[serde(default)]
    pub quick_leave_url: Option<String>,
    #[serde(default)]
    pub download_dir: Option<String>,
    #[serde(default)]
    pub folder_prefs: Option<FolderPreferences>,
}

/// Result summary returned after migrating legacy config or toolkit settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationSummary {
    pub migrated_config: bool,
    pub migrated_toolkit_keys: usize,
    pub migrated_folder_accounts: Vec<String>,
    pub skipped_already_migrated: bool,
}

/// Normalize an app icon variant name into `"original"`, `"signature"`, or `"dog"`.
pub fn normalize_app_icon(raw: &str) -> &'static str {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.contains("sig") {
        "signature"
    } else if lower.contains("dog") {
        "dog"
    } else {
        "original"
    }
}

/// Normalize a language code into `"auto"`, `"vi"`, `"en"`, or `"ja"`.
pub fn normalize_language(raw: &str) -> &'static str {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.starts_with("vi") {
        "vi"
    } else if lower.starts_with("ja") {
        "ja"
    } else if lower.starts_with("en") {
        "en"
    } else {
        "auto"
    }
}

/// Parse and validate a `thk-chat.folder-tree` v1 JSON string.
pub fn parse_folder_tree_json(raw: &str) -> Result<FolderTreeExport, MigrationError> {
    let cleaned = raw.trim_start_matches('\u{FEFF}').trim();
    let export: FolderTreeExport = serde_json::from_str(cleaned)?;
    if export.format != FOLDER_TREE_FORMAT {
        return Err(MigrationError::UnsupportedFormat(format!(
            "expected format '{}', found '{}'",
            FOLDER_TREE_FORMAT, export.format
        )));
    }
    if export.version != FOLDER_TREE_VERSION {
        return Err(MigrationError::UnsupportedFormat(format!(
            "expected version {}, found {}",
            FOLDER_TREE_VERSION, export.version
        )));
    }
    Ok(export)
}

/// Read and validate a `thk-chat.folder-tree` v1 JSON file from disk.
pub fn read_folder_tree_file(path: impl AsRef<Path>) -> Result<FolderTreeExport, MigrationError> {
    let path = path.as_ref();
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_MIGRATION_FILE_BYTES {
        return Err(MigrationError::FileTooLarge {
            actual: meta.len(),
            max: MAX_MIGRATION_FILE_BYTES,
        });
    }
    let raw = std::fs::read_to_string(path)?;
    parse_folder_tree_json(&raw)
}

/// Write a `thk-chat.folder-tree` v1 export cleanly as pretty-printed UTF-8 JSON.
pub fn write_folder_tree_file(
    path: impl AsRef<Path>,
    export: &FolderTreeExport,
) -> Result<(), MigrationError> {
    let path = path.as_ref();
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let json = serde_json::to_string_pretty(export)?;
    std::fs::write(path, json)?;
    Ok(())
}

/// Read a THK folder tree v1 JSON file and compute a validated import preview against
/// the user's current Chatwork categories without mutating storage yet.
pub fn preview_folder_tree_import_from_file(
    path: impl AsRef<Path>,
    account_id: &str,
    categories: &[CategoryRecord],
    current_prefs: &FolderPreferences,
) -> Result<ImportPreview, MigrationError> {
    let export = read_folder_tree_file(path)?;
    let preview = preview_import(&export, account_id, categories, current_prefs)?;
    Ok(preview)
}

/// Commit a previously validated [`ImportPreview`] into `LocalDb` for `account_id`,
/// preserving existing `merge_uncategorized` and `collapsed` UI state.
pub fn apply_folder_tree_import(
    db: &LocalDb,
    account_id: &str,
    preview: &ImportPreview,
) -> Result<FolderPreferences, MigrationError> {
    let mut prefs = db.load_folder_prefs(account_id)?;
    prefs.parents = preview.merged_parents.clone();
    prefs.order = preview.merged_order.clone();
    db.save_folder_prefs(account_id, &prefs)?;
    Ok(prefs)
}

/// Convenience pipeline: read a THK folder tree v1 JSON file, validate it for `account_id`
/// and `categories`, apply the merged hierarchy into `LocalDb`, and return both updated
/// preferences and the import summary.
pub fn import_folder_tree_file_into_db(
    db: &LocalDb,
    path: impl AsRef<Path>,
    account_id: &str,
    categories: &[CategoryRecord],
) -> Result<(FolderPreferences, ImportPreview), MigrationError> {
    let current = db.load_folder_prefs(account_id)?;
    let preview = preview_folder_tree_import_from_file(path, account_id, categories, &current)?;
    let updated = apply_folder_tree_import(db, account_id, &preview)?;
    Ok((updated, preview))
}

/// Read an existing `%APPDATA%\Chatwork\config.json` file tolerantly.
/// Returns `Ok(None)` if the file does not exist.
pub fn read_legacy_config(
    path: impl AsRef<Path>,
) -> Result<Option<LegacyConfigSnapshot>, MigrationError> {
    let path = path.as_ref();
    if !path.is_file() {
        return Ok(None);
    }
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_MIGRATION_FILE_BYTES {
        return Err(MigrationError::FileTooLarge {
            actual: meta.len(),
            max: MAX_MIGRATION_FILE_BYTES,
        });
    }
    let raw = std::fs::read_to_string(path)?;
    let cleaned = raw.trim_start_matches('\u{FEFF}').trim();
    if cleaned.is_empty() {
        return Ok(None);
    }
    let snapshot: LegacyConfigSnapshot = serde_json::from_str(cleaned)?;
    Ok(Some(snapshot))
}

/// Idempotently migrate an existing `config.json` into `LocalDb`'s `toolkit_prefs` and `meta`.
///
/// Safe to call on every startup: once migrated, subsequent calls return immediately with
/// `skipped_already_migrated = true` without overwriting newer Native UI preferences.
pub fn migrate_existing_config_into_db(
    db: &LocalDb,
    config_path: impl AsRef<Path>,
) -> Result<MigrationSummary, MigrationError> {
    if db.get_meta(META_MIGRATED_CONFIG_V1)?.as_deref() == Some("true") {
        return Ok(MigrationSummary {
            skipped_already_migrated: true,
            ..MigrationSummary::default()
        });
    }

    let Some(snapshot) = read_legacy_config(config_path)? else {
        return Ok(MigrationSummary::default());
    };

    let mut prefs = db.load_toolkit_prefs()?;
    let mut keys_migrated = 0usize;

    if let Some(lang) = snapshot
        .language
        .as_deref()
        .or(snapshot.local_language.as_deref())
    {
        prefs.language = normalize_language(lang).to_string();
        keys_migrated += 1;
    }
    if let Some(icon) = snapshot.app_icon.as_deref() {
        prefs.app_icon = normalize_app_icon(icon).to_string();
        keys_migrated += 1;
    }
    if let Some(theme) = snapshot.theme_mode.as_deref() {
        prefs.theme = ThemePreference::from_str_lossy(theme);
        keys_migrated += 1;
    }
    if let Some(zoom) = snapshot.zoom_factor {
        prefs.zoom_factor = zoom;
        keys_migrated += 1;
    }
    if let Some(compact) = snapshot.compact_mode {
        prefs.compact_mode = compact;
        keys_migrated += 1;
    }
    if let Some(send_on_enter) = snapshot.send_on_enter {
        prefs.send_on_enter = send_on_enter;
        keys_migrated += 1;
    }
    if let Some(w) = snapshot.sidebar_width {
        prefs.sidebar_width = w;
        keys_migrated += 1;
    }
    if let Some(w) = snapshot.right_panel_width {
        prefs.room_info_width = w;
        keys_migrated += 1;
    }
    if let Some(show) = snapshot.show_right_panel {
        prefs.room_info_visible = show;
        keys_migrated += 1;
    }
    if let Some(project) = snapshot.pr_project_name {
        if !project.trim().is_empty() {
            prefs.last_pr_project = project;
            keys_migrated += 1;
        }
    }
    if let Some(shortcuts) = snapshot.custom_shortcuts {
        if !shortcuts.is_empty() {
            prefs.shortcuts.extend(shortcuts);
            keys_migrated += 1;
        }
    }
    if let Some(emojis) = snapshot.recent_emojis {
        if !emojis.is_empty() {
            prefs.recent_emojis = emojis;
            keys_migrated += 1;
        }
    }
    if let Some(muted) = snapshot.muted_room_ids {
        if !muted.is_empty() {
            prefs.muted_room_ids.extend(muted);
            keys_migrated += 1;
        }
    }
    if let Some(url) = snapshot.quick_leave_url {
        if !url.trim().is_empty() {
            prefs.quick_leave_url = url;
            keys_migrated += 1;
        }
    }

    prefs.clamp_values();
    db.save_toolkit_prefs(&prefs)?;

    if let Some(host) = snapshot.chatwork_host {
        if !host.trim().is_empty() {
            db.set_meta(META_LAST_HOST, host.trim())?;
        }
    }

    db.set_meta(META_MIGRATED_CONFIG_V1, "true")?;

    Ok(MigrationSummary {
        migrated_config: true,
        migrated_toolkit_keys: keys_migrated,
        migrated_folder_accounts: Vec::new(),
        skipped_already_migrated: false,
    })
}

/// Migrate a legacy WebView2 `localStorage` JSON dump containing `thk-toolkit.*` entries
/// (such as `thk-toolkit.language`, `thk-toolkit.appIcon`, `thk-toolkit.toolbar`,
/// `thk-toolkit.toolbar.room.<id>`, `thk-toolkit.shortkeys`, `thk-toolkit.prProject`,
/// `thk-toolkit.nativeFolderParents.<aid>`, `thk-toolkit.nativeFolderOrder.<aid>`,
/// and `thk-toolkit.nativeFolderMerge.<aid>`).
pub fn migrate_legacy_toolkit_json(
    db: &LocalDb,
    raw_json: &str,
    default_account_id: Option<&str>,
) -> Result<MigrationSummary, MigrationError> {
    let cleaned = raw_json.trim_start_matches('\u{FEFF}').trim();
    let root: Value = serde_json::from_str(cleaned)?;
    let Some(map) = root.as_object() else {
        return Err(MigrationError::UnsupportedFormat(
            "legacy toolkit JSON must be an object".to_string(),
        ));
    };

    let mut prefs = db.load_toolkit_prefs()?;
    let mut keys_migrated = 0usize;
    let mut folder_updates: HashMap<String, FolderPreferences> = HashMap::new();

    for (raw_key, raw_val) in map {
        let key = raw_key.strip_prefix("thk-toolkit.").unwrap_or(raw_key);
        let parsed_val = decode_local_storage_value(raw_val);

        if key == "language" {
            if let Some(lang) = parsed_val.as_str() {
                prefs.language = normalize_language(lang).to_string();
                keys_migrated += 1;
            }
        } else if key == "appIcon" {
            if let Some(icon) = parsed_val.as_str() {
                prefs.app_icon = normalize_app_icon(icon).to_string();
                keys_migrated += 1;
            }
        } else if key == "prProject" {
            if let Some(project) = parsed_val.as_str() {
                prefs.last_pr_project = project.to_string();
                keys_migrated += 1;
            }
        } else if key == "toolbar" {
            if let Some(obj) = parsed_val.as_object() {
                for (btn, v) in obj {
                    if let Some(enabled) = v.as_bool() {
                        prefs.toolbar_global.insert(btn.clone(), enabled);
                    }
                }
                keys_migrated += 1;
            }
        } else if let Some(room_str) = key.strip_prefix("toolbar.room.") {
            if let (Ok(room_id), Some(obj)) = (room_str.parse::<u64>(), parsed_val.as_object()) {
                let entry = prefs.toolbar_per_room.entry(room_id).or_default();
                for (btn, v) in obj {
                    if let Some(enabled) = v.as_bool() {
                        entry.insert(btn.clone(), enabled);
                    }
                }
                keys_migrated += 1;
            }
        } else if key == "shortkeys" {
            if let Some(obj) = parsed_val.as_object() {
                for (action, v) in obj {
                    if let Some(combo) = v.as_str() {
                        prefs.shortcuts.insert(action.clone(), combo.to_string());
                    }
                }
                keys_migrated += 1;
            }
        } else if let Some(acct_raw) = key.strip_prefix("nativeFolderParents.") {
            let acct = resolve_account_key(acct_raw, default_account_id);
            if let Some(obj) = parsed_val.as_object() {
                let fp = load_or_entry_folder_prefs(db, &mut folder_updates, &acct)?;
                for (folder_id, parent_val) in obj {
                    if let Some(parent_id) = parent_val.as_str() {
                        if parent_id.is_empty() {
                            fp.parents.remove(folder_id);
                        } else {
                            fp.parents.insert(folder_id.clone(), parent_id.to_string());
                        }
                    }
                }
                keys_migrated += 1;
            }
        } else if let Some(acct_raw) = key.strip_prefix("nativeFolderOrder.") {
            let acct = resolve_account_key(acct_raw, default_account_id);
            if let Some(obj) = parsed_val.as_object() {
                let fp = load_or_entry_folder_prefs(db, &mut folder_updates, &acct)?;
                for (parent_id, list_val) in obj {
                    if let Some(arr) = list_val.as_array() {
                        let ids: Vec<String> = arr
                            .iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect();
                        fp.order.insert(parent_id.clone(), ids);
                    }
                }
                keys_migrated += 1;
            }
        } else if let Some(acct_raw) = key.strip_prefix("nativeFolderMerge.") {
            let acct = resolve_account_key(acct_raw, default_account_id);
            if let Some(enabled) = parsed_val.as_bool() {
                let fp = load_or_entry_folder_prefs(db, &mut folder_updates, &acct)?;
                fp.merge_uncategorized = enabled;
                keys_migrated += 1;
            }
        }
    }

    prefs.clamp_values();
    db.save_toolkit_prefs(&prefs)?;

    let mut migrated_folder_accounts = Vec::with_capacity(folder_updates.len());
    for (acct, fp) in folder_updates {
        if !acct.trim().is_empty() {
            db.save_folder_prefs(&acct, &fp)?;
            migrated_folder_accounts.push(acct);
        }
    }
    migrated_folder_accounts.sort();

    Ok(MigrationSummary {
        migrated_config: false,
        migrated_toolkit_keys: keys_migrated,
        migrated_folder_accounts,
        skipped_already_migrated: false,
    })
}

fn resolve_account_key(raw: &str, default_account_id: Option<&str>) -> String {
    if raw == "default" {
        if let Some(acct) = default_account_id {
            if !acct.trim().is_empty() {
                return acct.trim().to_string();
            }
        }
    }
    raw.trim().to_string()
}

fn load_or_entry_folder_prefs<'a>(
    db: &LocalDb,
    cache: &'a mut HashMap<String, FolderPreferences>,
    account_id: &str,
) -> Result<&'a mut FolderPreferences, MigrationError> {
    if !cache.contains_key(account_id) {
        let existing = db.load_folder_prefs(account_id)?;
        cache.insert(account_id.to_string(), existing);
    }
    Ok(cache.get_mut(account_id).expect("inserted above"))
}

/// WebView2 `localStorage` values are frequently double-encoded as JSON strings
/// (e.g. `"\"vi\""` or `"{\"code\":false}"`). Unwrap one JSON string layer when applicable.
fn decode_local_storage_value(value: &Value) -> Value {
    if let Some(s) = value.as_str() {
        let trimmed = s.trim();
        if (trimmed.starts_with('{') && trimmed.ends_with('}'))
            || (trimmed.starts_with('[') && trimmed.ends_with(']'))
            || (trimmed.starts_with('"') && trimmed.ends_with('"'))
            || matches!(trimmed, "true" | "false" | "null")
        {
            if let Ok(inner) = serde_json::from_str::<Value>(trimmed) {
                return inner;
            }
        }
    }
    value.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::folders::{export_tree, reparent_and_position};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static MIG_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_mig_dir(label: &str) -> PathBuf {
        let n = MIG_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "thk_chat_migration_{label}_{}_{}",
            std::process::id(),
            n
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp migration dir");
        dir
    }

    fn sample_categories() -> Vec<CategoryRecord> {
        vec![
            CategoryRecord { id: "10".into(), name: "Projects".into(), room_ids: vec![1, 2] },
            CategoryRecord { id: "20".into(), name: "Backend".into(), room_ids: vec![2] },
            CategoryRecord { id: "30".into(), name: "HR".into(), room_ids: vec![3] },
        ]
    }

    #[test]
    fn folder_tree_v1_export_write_read_and_import_into_db() {
        let dir = temp_mig_dir("folder_tree");
        let db = LocalDb::open_at(dir.join("cache.redb")).unwrap();
        let cats = sample_categories();

        let mut source_prefs = FolderPreferences::default();
        reparent_and_position(&cats, &mut source_prefs, "20", "10", Some(1)).unwrap();
        let exported = export_tree("555", &cats, &source_prefs);

        let export_path = dir.join("THK-Chat-folder-tree.json");
        write_folder_tree_file(&export_path, &exported).unwrap();

        // Preserve existing local UI flags (collapsed + merge_uncategorized) during import.
        let mut initial = FolderPreferences::default();
        initial.merge_uncategorized = false;
        initial.collapsed.insert("30".into());
        db.save_folder_prefs("555", &initial).unwrap();

        let (updated, preview) =
            import_folder_tree_file_into_db(&db, &export_path, "555", &cats).unwrap();
        assert_eq!(preview.count, 3);
        assert_eq!(preview.changes, 1);
        assert_eq!(preview.skipped, 0);
        assert_eq!(updated.parents.get("20").map(String::as_str), Some("10"));
        assert!(!updated.merge_uncategorized);
        assert!(updated.collapsed.contains("30"));

        // Wrong account is cleanly rejected.
        let err = import_folder_tree_file_into_db(&db, &export_path, "999", &cats).unwrap_err();
        assert!(matches!(err, MigrationError::Folder(FolderError::WrongAccount)));

        // Unsupported version is cleanly rejected.
        let bad_json = r#"{"format":"thk-chat.folder-tree","version":2,"accountId":"555","exportedAt":"2026-01-01T00:00:00Z","folders":[]}"#;
        let err = parse_folder_tree_json(bad_json).unwrap_err();
        assert!(matches!(err, MigrationError::UnsupportedFormat(_)));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrate_existing_config_json_is_idempotent() {
        let dir = temp_mig_dir("config");
        let db = LocalDb::open_at(dir.join("cache.redb")).unwrap();
        let cfg_path = dir.join("config.json");

        let legacy_config = r#"{
            "window_params": { "width": 1200, "height": 800, "x": 0, "y": 0, "maximized": false, "fullscreen": false },
            "zoom_factor": 1.2,
            "local_language": "vi-VN",
            "app_icon": "THK-Signature",
            "theme_mode": "dark",
            "compact_mode": true,
            "chatwork_host": "https://kcw.kddi.ne.jp"
        }"#;
        std::fs::write(&cfg_path, legacy_config).unwrap();

        let first = migrate_existing_config_into_db(&db, &cfg_path).unwrap();
        assert!(first.migrated_config);
        assert!(!first.skipped_already_migrated);
        assert!(first.migrated_toolkit_keys >= 5);

        let mut prefs = db.load_toolkit_prefs().unwrap();
        assert_eq!(prefs.language, "vi");
        assert_eq!(prefs.app_icon, "signature");
        assert_eq!(prefs.theme, ThemePreference::Dark);
        assert!(prefs.compact_mode);
        assert!((prefs.zoom_factor - 1.2).abs() < 1e-6);
        assert_eq!(
            db.get_meta(META_LAST_HOST).unwrap().as_deref(),
            Some("https://kcw.kddi.ne.jp")
        );

        // User modifies settings in native UI; re-running migration must NOT clobber them.
        prefs.app_icon = "dog".into();
        db.save_toolkit_prefs(&prefs).unwrap();

        let second = migrate_existing_config_into_db(&db, &cfg_path).unwrap();
        assert!(second.skipped_already_migrated);
        assert_eq!(db.load_toolkit_prefs().unwrap().app_icon, "dog");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrate_legacy_webview_toolkit_local_storage_dump() {
        let dir = temp_mig_dir("webview_ls");
        let db = LocalDb::open_at(dir.join("cache.redb")).unwrap();

        let dump = r#"{
            "thk-toolkit.language": "\"ja\"",
            "thk-toolkit.appIcon": "\"dog\"",
            "thk-toolkit.prProject": "\"chatwork-rs\"",
            "thk-toolkit.toolbar": "{\"code\":false,\"hr\":true}",
            "thk-toolkit.toolbar.room.12345": "{\"code\":true}",
            "thk-toolkit.shortkeys": "{\"info\":\"Ctrl+Alt+I\"}",
            "thk-toolkit.nativeFolderParents.555": "{\"20\":\"10\"}",
            "thk-toolkit.nativeFolderOrder.555": "{\"\":[\"10\",\"30\"]}",
            "thk-toolkit.nativeFolderMerge.555": "false"
        }"#;

        let summary = migrate_legacy_toolkit_json(&db, dump, Some("555")).unwrap();
        assert_eq!(summary.migrated_toolkit_keys, 9);
        assert_eq!(summary.migrated_folder_accounts, vec!["555".to_string()]);

        let prefs = db.load_toolkit_prefs().unwrap();
        assert_eq!(prefs.language, "ja");
        assert_eq!(prefs.app_icon, "dog");
        assert_eq!(prefs.last_pr_project, "chatwork-rs");
        assert!(!prefs.is_toolbar_button_enabled("code", None, "General"));
        assert!(prefs.is_toolbar_button_enabled("code", Some(12345), "General"));
        assert_eq!(
            prefs.shortcuts.get("info").map(String::as_str),
            Some("Ctrl+Alt+I")
        );

        let fprefs = db.load_folder_prefs("555").unwrap();
        assert_eq!(fprefs.parents.get("20").map(String::as_str), Some("10"));
        assert_eq!(
            fprefs.order.get("").cloned(),
            Some(vec!["10".to_string(), "30".to_string()])
        );
        assert!(!fprefs.merge_uncategorized);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
