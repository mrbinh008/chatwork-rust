//! Pure-Rust embedded local cache & preferences database backed by `redb` 2.x.
//!
//! Stores Chatwork snapshots (`rooms`, `contacts`, `categories`, `room_messages`),
//! per-room message drafts (`room_drafts`), THK nested folder preferences (`folder_prefs`),
//! THK toolkit settings (`toolkit_prefs`), and arbitrary metadata (`meta`) at
//! `%APPDATA%\Chatwork\cache.redb` (or `$THK_CHAT_CONFIG_DIR/cache.redb`).
//!
//! Entity methods (`rooms`, `contacts`, `categories`, `room_messages`) are generic over
//! `serde::Serialize` / `serde::de::DeserializeOwned` so storage remains decoupled from
//! API DTO evolution while still giving callers zero-boilerplate typed access.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use redb::{Database, ReadableTable, ReadableTableMetadata, TableDefinition, TableError};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

use crate::domain::folders::FolderPreferences;

/// Default maximum cached messages retained per room when using `save_room_messages_capped`.
pub const DEFAULT_MAX_CACHED_MESSAGES_PER_ROOM: usize = 200;

/// Schema version recorded in `meta`.
pub const DB_SCHEMA_VERSION: &str = "1";

/// Default key in `toolkit_prefs` table.
pub const TOOLKIT_PREFS_DEFAULT_KEY: &str = "default";

/// Well-known metadata keys stored in the `meta` table.
pub const META_LAST_ACCOUNT_ID: &str = "last_account_id";
pub const META_LAST_HOST: &str = "last_host";
pub const META_LAST_ROOM_ID: &str = "last_room_id";
pub const META_LAST_SYNC_TIME: &str = "last_sync_time";
pub const META_MY_PROFILE: &str = "my_profile";
pub const META_SCHEMA_VERSION: &str = "schema_version";

const META_ROOMS_ORDER: &str = "_rooms_order";
const META_CONTACTS_ORDER: &str = "_contacts_order";
const META_CATEGORIES_ORDER: &str = "_categories_order";

const ROOMS_TABLE: TableDefinition<u64, &str> = TableDefinition::new("rooms");
const CONTACTS_TABLE: TableDefinition<u64, &str> = TableDefinition::new("contacts");
const CATEGORIES_TABLE: TableDefinition<&str, &str> = TableDefinition::new("categories");
const ROOM_MESSAGES_TABLE: TableDefinition<u64, &str> = TableDefinition::new("room_messages");
const ROOM_DRAFTS_TABLE: TableDefinition<u64, &str> = TableDefinition::new("room_drafts");
const FOLDER_PREFS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("folder_prefs");
const TOOLKIT_PREFS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("toolkit_prefs");
const META_TABLE: TableDefinition<&str, &str> = TableDefinition::new("meta");

/// Unified result alias for the storage and media caching layer.
pub type StorageResult<T> = Result<T, StorageError>;

/// Errors produced by `LocalDb`, `MediaCache`, or storage helpers.
#[derive(Debug)]
pub enum StorageError {
    Io(std::io::Error),
    Database(String),
    Serde(serde_json::Error),
    Http(String),
    InvalidInput(String),
    SizeLimitExceeded { actual: usize, max: usize },
    Cancelled(String),
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "storage I/O error: {err}"),
            Self::Database(msg) => write!(f, "database error: {msg}"),
            Self::Serde(err) => write!(f, "JSON serialization error: {err}"),
            Self::Http(msg) => write!(f, "media HTTP error: {msg}"),
            Self::InvalidInput(msg) => write!(f, "invalid storage input: {msg}"),
            Self::SizeLimitExceeded { actual, max } => {
                write!(f, "media payload too large ({actual} bytes > limit {max} bytes)")
            }
            Self::Cancelled(msg) => write!(f, "storage operation cancelled: {msg}"),
        }
    }
}

impl std::error::Error for StorageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Serde(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for StorageError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_json::Error> for StorageError {
    fn from(err: serde_json::Error) -> Self {
        Self::Serde(err)
    }
}

impl From<redb::DatabaseError> for StorageError {
    fn from(err: redb::DatabaseError) -> Self {
        Self::Database(err.to_string())
    }
}

impl From<redb::TransactionError> for StorageError {
    fn from(err: redb::TransactionError) -> Self {
        Self::Database(err.to_string())
    }
}

impl From<redb::TableError> for StorageError {
    fn from(err: redb::TableError) -> Self {
        Self::Database(err.to_string())
    }
}

impl From<redb::StorageError> for StorageError {
    fn from(err: redb::StorageError) -> Self {
        Self::Database(err.to_string())
    }
}

impl From<redb::CommitError> for StorageError {
    fn from(err: redb::CommitError) -> Self {
        Self::Database(err.to_string())
    }
}

impl From<redb::CompactionError> for StorageError {
    fn from(err: redb::CompactionError) -> Self {
        Self::Database(err.to_string())
    }
}

impl From<reqwest::Error> for StorageError {
    fn from(err: reqwest::Error) -> Self {
        Self::Http(err.to_string())
    }
}

/// UI Theme preference stored in `ToolkitPrefs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemePreference {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

fn default_language() -> String {
    "auto".to_string()
}

fn default_app_icon() -> String {
    "original".to_string()
}

fn default_zoom_factor() -> f64 {
    1.0
}

fn default_sidebar_width() -> f32 {
    260.0
}

fn default_room_info_width() -> f32 {
    300.0
}

fn default_true() -> bool {
    true
}

fn default_recent_emoji_limit() -> usize {
    16
}

fn default_quick_leave_url() -> String {
    "https://attendance.thk-hd-hn.vn/".to_string()
}

fn default_quick_leave_keywords() -> Vec<String> {
    vec!["Attendance infor_THKHN".to_string()]
}

/// Persistent THK Toolkit & Native UI preferences stored as JSON in `toolkit_prefs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolkitPrefs {
    /// UI language: `"auto" | "vi" | "en" | "ja"`.
    #[serde(default = "default_language")]
    pub language: String,
    /// Theme preference: `Light | Dark | System`.
    #[serde(default)]
    pub theme: ThemePreference,
    /// App icon variant: `"original" | "signature" | "dog"`.
    #[serde(default = "default_app_icon")]
    pub app_icon: String,
    /// UI zoom scale in `[0.5, 1.5]`.
    #[serde(default = "default_zoom_factor")]
    pub zoom_factor: f64,
    /// Dense message list layout.
    #[serde(default)]
    pub compact_mode: bool,
    /// Whether pressing Enter sends immediately (false = Ctrl+Enter).
    #[serde(default)]
    pub send_on_enter: bool,
    /// Left sidebar width in pixels.
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: f32,
    /// Right room info panel width in pixels.
    #[serde(default = "default_room_info_width")]
    pub room_info_width: f32,
    /// Whether the right room info panel is open.
    #[serde(default = "default_true")]
    pub room_info_visible: bool,
    /// Global toolbar button toggles keyed by button id (`"info"`, `"title"`, `"code"`,
    /// `"hr"`, `"preview"`, `"pr"`, `"leave"`, `"files"`, `"translate"`).
    #[serde(default)]
    pub toolbar_global: HashMap<String, bool>,
    /// Per-room toolbar button overrides (`room_id -> button_id -> enabled`).
    #[serde(default)]
    pub toolbar_per_room: HashMap<u64, HashMap<String, bool>>,
    /// Custom keyboard shortcut overrides (`action_id -> "Ctrl+Shift+..."`).
    #[serde(default)]
    pub shortcuts: HashMap<String, String>,
    /// Recently used Chatwork emoticon codes (most recent first).
    #[serde(default)]
    pub recent_emojis: Vec<String>,
    /// Maximum recent emojis kept in history.
    #[serde(default = "default_recent_emoji_limit")]
    pub recent_emoji_limit: usize,
    /// Last used project name in the THK Pull Request template modal.
    #[serde(default)]
    pub last_pr_project: String,
    /// THK Quick Leave mini-app URL.
    #[serde(default = "default_quick_leave_url")]
    pub quick_leave_url: String,
    /// Room name substrings that automatically show the Quick Leave card.
    #[serde(default = "default_quick_leave_keywords")]
    pub quick_leave_room_keywords: Vec<String>,
    /// Room IDs muted for desktop notifications.
    #[serde(default)]
    pub muted_room_ids: HashSet<u64>,
    /// Forward-compatible extension bag for ad-hoc UI preferences.
    #[serde(default)]
    pub extra: HashMap<String, serde_json::Value>,
}

impl Default for ToolkitPrefs {
    fn default() -> Self {
        Self {
            language: default_language(),
            theme: ThemePreference::default(),
            app_icon: default_app_icon(),
            zoom_factor: default_zoom_factor(),
            compact_mode: false,
            send_on_enter: false,
            sidebar_width: default_sidebar_width(),
            room_info_width: default_room_info_width(),
            room_info_visible: true,
            toolbar_global: HashMap::new(),
            toolbar_per_room: HashMap::new(),
            shortcuts: HashMap::new(),
            recent_emojis: Vec::new(),
            recent_emoji_limit: default_recent_emoji_limit(),
            last_pr_project: String::new(),
            quick_leave_url: default_quick_leave_url(),
            quick_leave_room_keywords: default_quick_leave_keywords(),
            muted_room_ids: HashSet::new(),
            extra: HashMap::new(),
        }
    }
}

impl ToolkitPrefs {
    /// Clamp numeric UI parameters to safe operating ranges.
    pub fn clamp_values(&mut self) {
        self.zoom_factor = self.zoom_factor.clamp(0.5, 1.5);
        self.sidebar_width = self.sidebar_width.clamp(200.0, 480.0);
        self.room_info_width = self.room_info_width.clamp(240.0, 520.0);
        self.recent_emoji_limit = self.recent_emoji_limit.clamp(4, 64);
        if self.recent_emojis.len() > self.recent_emoji_limit {
            self.recent_emojis.truncate(self.recent_emoji_limit);
        }
        if self.quick_leave_url.trim().is_empty() {
            self.quick_leave_url = default_quick_leave_url();
        }
    }

    /// Resolve whether a toolbar button is enabled for a given room, matching legacy
    /// `src/toolkit.js` precedence: per-room override -> global override -> room-aware default.
    pub fn is_toolbar_button_enabled(
        &self,
        button_key: &str,
        room_id: Option<u64>,
        room_name: &str,
    ) -> bool {
        if let Some(rid) = room_id {
            if let Some(room_map) = self.toolbar_per_room.get(&rid) {
                if let Some(&enabled) = room_map.get(button_key) {
                    return enabled;
                }
            }
        }
        if let Some(&enabled) = self.toolbar_global.get(button_key) {
            return enabled;
        }
        match button_key {
            "leave" | "quick_leave" => self
                .quick_leave_room_keywords
                .iter()
                .any(|kw| !kw.is_empty() && room_name.contains(kw.as_str())),
            "pr" => room_name.contains("【HN】Source Code Review"),
            _ => true,
        }
    }

    /// Set a toolbar button override globally (`scope_room_id = None`) or for a specific room.
    pub fn set_toolbar_button(
        &mut self,
        scope_room_id: Option<u64>,
        button_key: impl Into<String>,
        enabled: bool,
    ) {
        match scope_room_id {
            Some(rid) => {
                self.toolbar_per_room
                    .entry(rid)
                    .or_default()
                    .insert(button_key.into(), enabled);
            }
            None => {
                self.toolbar_global.insert(button_key.into(), enabled);
            }
        }
    }

    /// Clear all per-room toolbar overrides so the room inherits global settings.
    pub fn reset_room_toolbar(&mut self, room_id: u64) {
        self.toolbar_per_room.remove(&room_id);
    }

    /// Record a recently used emoticon code at the front of `recent_emojis`.
    pub fn record_recent_emoji(&mut self, code: &str) {
        let trimmed = code.trim();
        if trimmed.is_empty() {
            return;
        }
        self.recent_emojis.retain(|existing| existing != trimmed);
        self.recent_emojis.insert(0, trimmed.to_string());
        let limit = self.recent_emoji_limit.clamp(4, 64);
        self.recent_emojis.truncate(limit);
    }
}

/// Thread-safe, cheaply cloneable handle to the local `redb` cache database.
#[derive(Clone)]
pub struct LocalDb {
    db: Arc<Database>,
    path: PathBuf,
}

impl fmt::Debug for LocalDb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalDb")
            .field("path", &self.path)
            .finish()
    }
}

impl LocalDb {
    /// Open or create the default cache database at `%APPDATA%\Chatwork\cache.redb`
    /// (recovering automatically if the existing cache file is corrupted).
    pub fn open_default() -> StorageResult<Self> {
        Self::open_or_recreate(super::default_db_path())
    }

    /// Open or create a `redb` database at `path` and ensure all tables exist.
    pub fn open_at(path: impl AsRef<Path>) -> StorageResult<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let db = Database::create(&path)?;
        let instance = Self {
            db: Arc::new(db),
            path,
        };
        instance.init_tables()?;
        Ok(instance)
    }

    /// Open a database at `path`; if an existing cache file cannot be opened due to corruption
    /// or incompatible format, remove it and create a clean database.
    pub fn open_or_recreate(path: impl AsRef<Path>) -> StorageResult<Self> {
        let path = path.as_ref();
        match Self::open_at(path) {
            Ok(db) => Ok(db),
            Err(first_err) if path.exists() => {
                warn!(
                    path = %path.display(),
                    error = %first_err,
                    "Existing cache.redb could not be opened; recreating clean local cache"
                );
                let _ = std::fs::remove_file(path);
                Self::open_at(path)
            }
            Err(err) => Err(err),
        }
    }

    /// Filesystem path of the backing `.redb` file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn init_tables(&self) -> StorageResult<()> {
        let write_txn = self.db.begin_write()?;
        {
            let _ = write_txn.open_table(ROOMS_TABLE)?;
            let _ = write_txn.open_table(CONTACTS_TABLE)?;
            let _ = write_txn.open_table(CATEGORIES_TABLE)?;
            let _ = write_txn.open_table(ROOM_MESSAGES_TABLE)?;
            let _ = write_txn.open_table(ROOM_DRAFTS_TABLE)?;
            let _ = write_txn.open_table(FOLDER_PREFS_TABLE)?;
            let _ = write_txn.open_table(TOOLKIT_PREFS_TABLE)?;
            let mut meta = write_txn.open_table(META_TABLE)?;
            let has_version = meta.get(META_SCHEMA_VERSION)?.is_some();
            if !has_version {
                meta.insert(META_SCHEMA_VERSION, DB_SCHEMA_VERSION)?;
            }
        }
        write_txn.commit()?;
        debug!(path = %self.path.display(), "Initialized redb local storage tables");
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Rooms
    // -------------------------------------------------------------------------

    /// Insert or update a single room record keyed by `room_id`.
    pub fn put_room<T: Serialize>(&self, room_id: u64, room: &T) -> StorageResult<()> {
        let json = serde_json::to_string(room)?;
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(ROOMS_TABLE)?;
            table.insert(room_id, json.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Read a single room record by `room_id`.
    pub fn get_room<T: DeserializeOwned>(&self, room_id: u64) -> StorageResult<Option<T>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(ROOMS_TABLE) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        match table.get(room_id)? {
            Some(guard) => Ok(Some(serde_json::from_str(guard.value())?)),
            None => Ok(None),
        }
    }

    /// Delete a room record by `room_id`. Returns `true` if a record existed.
    pub fn delete_room(&self, room_id: u64) -> StorageResult<bool> {
        let write_txn = self.db.begin_write()?;
        let existed = {
            let mut table = write_txn.open_table(ROOMS_TABLE)?;
            let existed = table.remove(room_id)?.is_some();
            existed
        };
        write_txn.commit()?;
        Ok(existed)
    }

    /// Atomically replace all cached rooms while preserving their input (server) order.
    pub fn replace_rooms<'a, T: Serialize + 'a>(
        &self,
        rooms: impl IntoIterator<Item = (u64, &'a T)>,
    ) -> StorageResult<()> {
        let mut serialized: Vec<(u64, String)> = Vec::new();
        let mut order: Vec<u64> = Vec::new();
        for (room_id, room) in rooms {
            serialized.push((room_id, serde_json::to_string(room)?));
            order.push(room_id);
        }
        let order_json = serde_json::to_string(&order)?;

        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(ROOMS_TABLE)?;
            table.retain(|_, _| false)?;
            for (room_id, json) in &serialized {
                table.insert(*room_id, json.as_str())?;
            }
            let mut meta = write_txn.open_table(META_TABLE)?;
            meta.insert(META_ROOMS_ORDER, order_json.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Load all cached rooms in their last saved order (falling back to ascending `room_id`).
    pub fn load_rooms<T: DeserializeOwned>(&self) -> StorageResult<Vec<T>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(ROOMS_TABLE) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(err) => return Err(err.into()),
        };

        let mut by_id: HashMap<u64, T> = HashMap::new();
        let mut sorted_ids: Vec<u64> = Vec::new();
        for entry in table.iter()? {
            let (k, v) = entry?;
            let id = k.value();
            let parsed: T = serde_json::from_str(v.value())?;
            sorted_ids.push(id);
            by_id.insert(id, parsed);
        }

        let preferred_order = read_meta_json_in_txn::<Vec<u64>>(&read_txn, META_ROOMS_ORDER)?;
        Ok(reorder_u64_map(by_id, sorted_ids, preferred_order))
    }

    /// Number of rooms currently stored in the cache.
    pub fn room_count(&self) -> StorageResult<u64> {
        let read_txn = self.db.begin_read()?;
        match read_txn.open_table(ROOMS_TABLE) {
            Ok(t) => Ok(t.len()?),
            Err(TableError::TableDoesNotExist(_)) => Ok(0),
            Err(err) => Err(err.into()),
        }
    }

    // -------------------------------------------------------------------------
    // Contacts
    // -------------------------------------------------------------------------

    /// Insert or update a single contact keyed by `account_id`.
    pub fn put_contact<T: Serialize>(&self, account_id: u64, contact: &T) -> StorageResult<()> {
        let json = serde_json::to_string(contact)?;
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(CONTACTS_TABLE)?;
            table.insert(account_id, json.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Read a single contact by `account_id`.
    pub fn get_contact<T: DeserializeOwned>(&self, account_id: u64) -> StorageResult<Option<T>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(CONTACTS_TABLE) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        match table.get(account_id)? {
            Some(guard) => Ok(Some(serde_json::from_str(guard.value())?)),
            None => Ok(None),
        }
    }

    /// Delete a contact record by `account_id`. Returns `true` if a record existed.
    pub fn delete_contact(&self, account_id: u64) -> StorageResult<bool> {
        let write_txn = self.db.begin_write()?;
        let existed = {
            let mut table = write_txn.open_table(CONTACTS_TABLE)?;
            let existed = table.remove(account_id)?.is_some();
            existed
        };
        write_txn.commit()?;
        Ok(existed)
    }

    /// Atomically replace all cached contacts while preserving input order.
    pub fn replace_contacts<'a, T: Serialize + 'a>(
        &self,
        contacts: impl IntoIterator<Item = (u64, &'a T)>,
    ) -> StorageResult<()> {
        let mut serialized: Vec<(u64, String)> = Vec::new();
        let mut order: Vec<u64> = Vec::new();
        for (account_id, contact) in contacts {
            serialized.push((account_id, serde_json::to_string(contact)?));
            order.push(account_id);
        }
        let order_json = serde_json::to_string(&order)?;

        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(CONTACTS_TABLE)?;
            table.retain(|_, _| false)?;
            for (account_id, json) in &serialized {
                table.insert(*account_id, json.as_str())?;
            }
            let mut meta = write_txn.open_table(META_TABLE)?;
            meta.insert(META_CONTACTS_ORDER, order_json.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Load all cached contacts in their saved order.
    pub fn load_contacts<T: DeserializeOwned>(&self) -> StorageResult<Vec<T>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(CONTACTS_TABLE) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(err) => return Err(err.into()),
        };

        let mut by_id: HashMap<u64, T> = HashMap::new();
        let mut sorted_ids: Vec<u64> = Vec::new();
        for entry in table.iter()? {
            let (k, v) = entry?;
            let id = k.value();
            let parsed: T = serde_json::from_str(v.value())?;
            sorted_ids.push(id);
            by_id.insert(id, parsed);
        }

        let preferred_order = read_meta_json_in_txn::<Vec<u64>>(&read_txn, META_CONTACTS_ORDER)?;
        Ok(reorder_u64_map(by_id, sorted_ids, preferred_order))
    }

    /// Number of contacts currently stored in the cache.
    pub fn contact_count(&self) -> StorageResult<u64> {
        let read_txn = self.db.begin_read()?;
        match read_txn.open_table(CONTACTS_TABLE) {
            Ok(t) => Ok(t.len()?),
            Err(TableError::TableDoesNotExist(_)) => Ok(0),
            Err(err) => Err(err.into()),
        }
    }

    // -------------------------------------------------------------------------
    // Categories
    // -------------------------------------------------------------------------

    /// Insert or update a single category keyed by `category_id`.
    pub fn put_category<T: Serialize>(&self, category_id: &str, category: &T) -> StorageResult<()> {
        let json = serde_json::to_string(category)?;
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(CATEGORIES_TABLE)?;
            table.insert(category_id, json.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Read a single category by `category_id`.
    pub fn get_category<T: DeserializeOwned>(&self, category_id: &str) -> StorageResult<Option<T>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(CATEGORIES_TABLE) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        match table.get(category_id)? {
            Some(guard) => Ok(Some(serde_json::from_str(guard.value())?)),
            None => Ok(None),
        }
    }

    /// Delete a category by `category_id`. Returns `true` if it existed.
    pub fn delete_category(&self, category_id: &str) -> StorageResult<bool> {
        let write_txn = self.db.begin_write()?;
        let existed = {
            let mut table = write_txn.open_table(CATEGORIES_TABLE)?;
            let existed = table.remove(category_id)?.is_some();
            existed
        };
        write_txn.commit()?;
        Ok(existed)
    }

    /// Atomically replace all cached categories while preserving server order.
    pub fn replace_categories<'a, T: Serialize + 'a>(
        &self,
        categories: impl IntoIterator<Item = (&'a str, &'a T)>,
    ) -> StorageResult<()> {
        let mut serialized: Vec<(String, String)> = Vec::new();
        let mut order: Vec<String> = Vec::new();
        for (cat_id, cat) in categories {
            serialized.push((cat_id.to_string(), serde_json::to_string(cat)?));
            order.push(cat_id.to_string());
        }
        let order_json = serde_json::to_string(&order)?;

        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(CATEGORIES_TABLE)?;
            table.retain(|_, _| false)?;
            for (cat_id, json) in &serialized {
                table.insert(cat_id.as_str(), json.as_str())?;
            }
            let mut meta = write_txn.open_table(META_TABLE)?;
            meta.insert(META_CATEGORIES_ORDER, order_json.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Load all cached categories in their saved server order.
    pub fn load_categories<T: DeserializeOwned>(&self) -> StorageResult<Vec<T>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(CATEGORIES_TABLE) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(err) => return Err(err.into()),
        };

        let mut by_id: HashMap<String, T> = HashMap::new();
        let mut sorted_ids: Vec<String> = Vec::new();
        for entry in table.iter()? {
            let (k, v) = entry?;
            let id = k.value().to_string();
            let parsed: T = serde_json::from_str(v.value())?;
            sorted_ids.push(id.clone());
            by_id.insert(id, parsed);
        }

        let preferred_order =
            read_meta_json_in_txn::<Vec<String>>(&read_txn, META_CATEGORIES_ORDER)?;
        Ok(reorder_string_map(by_id, sorted_ids, preferred_order))
    }

    /// Number of categories currently stored in the cache.
    pub fn category_count(&self) -> StorageResult<u64> {
        let read_txn = self.db.begin_read()?;
        match read_txn.open_table(CATEGORIES_TABLE) {
            Ok(t) => Ok(t.len()?),
            Err(TableError::TableDoesNotExist(_)) => Ok(0),
            Err(err) => Err(err.into()),
        }
    }

    // -------------------------------------------------------------------------
    // Room Messages (room_id -> JSON Vec)
    // -------------------------------------------------------------------------

    /// Save the cached message list for `room_id` as a JSON array.
    pub fn save_room_messages<T: Serialize>(
        &self,
        room_id: u64,
        messages: &[T],
    ) -> StorageResult<()> {
        let json = serde_json::to_string(messages)?;
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(ROOM_MESSAGES_TABLE)?;
            table.insert(room_id, json.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Save up to the latest `max_keep` messages (tail slice) for `room_id`.
    pub fn save_room_messages_capped<T: Serialize>(
        &self,
        room_id: u64,
        messages: &[T],
        max_keep: usize,
    ) -> StorageResult<()> {
        let start = messages.len().saturating_sub(max_keep);
        self.save_room_messages(room_id, &messages[start..])
    }

    /// Load cached messages for `room_id`. Returns an empty `Vec` if not cached.
    pub fn load_room_messages<T: DeserializeOwned>(&self, room_id: u64) -> StorageResult<Vec<T>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(ROOM_MESSAGES_TABLE) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(err) => return Err(err.into()),
        };
        match table.get(room_id)? {
            Some(guard) => Ok(serde_json::from_str(guard.value())?),
            None => Ok(Vec::new()),
        }
    }

    /// Remove cached messages for a single room. Returns `true` if an entry existed.
    pub fn delete_room_messages(&self, room_id: u64) -> StorageResult<bool> {
        let write_txn = self.db.begin_write()?;
        let existed = {
            let mut table = write_txn.open_table(ROOM_MESSAGES_TABLE)?;
            let existed = table.remove(room_id)?.is_some();
            existed
        };
        write_txn.commit()?;
        Ok(existed)
    }

    /// Clear cached messages for all rooms.
    pub fn clear_all_room_messages(&self) -> StorageResult<()> {
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(ROOM_MESSAGES_TABLE)?;
            table.retain(|_, _| false)?;
        }
        write_txn.commit()?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Room Drafts (room_id -> String)
    // -------------------------------------------------------------------------

    /// Save a composer draft for `room_id`. Passing an empty string removes the draft.
    pub fn save_draft(&self, room_id: u64, draft: &str) -> StorageResult<()> {
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(ROOM_DRAFTS_TABLE)?;
            if draft.is_empty() {
                table.remove(room_id)?;
            } else {
                table.insert(room_id, draft)?;
            }
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Load the saved composer draft for `room_id`, if any.
    pub fn load_draft(&self, room_id: u64) -> StorageResult<Option<String>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(ROOM_DRAFTS_TABLE) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        Ok(table.get(room_id)?.map(|g| g.value().to_string()))
    }

    /// Load all non-empty composer drafts mapped by `room_id`.
    pub fn load_all_drafts(&self) -> StorageResult<HashMap<u64, String>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(ROOM_DRAFTS_TABLE) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(HashMap::new()),
            Err(err) => return Err(err.into()),
        };
        let mut drafts = HashMap::new();
        for entry in table.iter()? {
            let (k, v) = entry?;
            let text = v.value();
            if !text.is_empty() {
                drafts.insert(k.value(), text.to_string());
            }
        }
        Ok(drafts)
    }

    /// Remove a composer draft for `room_id`. Returns `true` if a draft existed.
    pub fn delete_draft(&self, room_id: u64) -> StorageResult<bool> {
        let write_txn = self.db.begin_write()?;
        let existed = {
            let mut table = write_txn.open_table(ROOM_DRAFTS_TABLE)?;
            let existed = table.remove(room_id)?.is_some();
            existed
        };
        write_txn.commit()?;
        Ok(existed)
    }

    // -------------------------------------------------------------------------
    // Folder Preferences (account_id -> FolderPreferences JSON)
    // -------------------------------------------------------------------------

    /// Save THK nested folder preferences for `account_id`.
    pub fn save_folder_prefs(
        &self,
        account_id: &str,
        prefs: &FolderPreferences,
    ) -> StorageResult<()> {
        if account_id.trim().is_empty() {
            return Err(StorageError::InvalidInput(
                "account_id cannot be empty".to_string(),
            ));
        }
        let json = serde_json::to_string(prefs)?;
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(FOLDER_PREFS_TABLE)?;
            table.insert(account_id, json.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Load THK nested folder preferences for `account_id`, defaulting cleanly when absent.
    pub fn load_folder_prefs(&self, account_id: &str) -> StorageResult<FolderPreferences> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(FOLDER_PREFS_TABLE) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(FolderPreferences::default()),
            Err(err) => return Err(err.into()),
        };
        match table.get(account_id)? {
            Some(guard) => Ok(serde_json::from_str(guard.value())?),
            None => Ok(FolderPreferences::default()),
        }
    }

    /// Check whether persisted folder preferences already exist for `account_id`.
    pub fn has_folder_prefs(&self, account_id: &str) -> StorageResult<bool> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(FOLDER_PREFS_TABLE) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(false),
            Err(err) => return Err(err.into()),
        };
        Ok(table.get(account_id)?.is_some())
    }

    /// Delete folder preferences for `account_id`.
    pub fn delete_folder_prefs(&self, account_id: &str) -> StorageResult<bool> {
        let write_txn = self.db.begin_write()?;
        let existed = {
            let mut table = write_txn.open_table(FOLDER_PREFS_TABLE)?;
            let existed = table.remove(account_id)?.is_some();
            existed
        };
        write_txn.commit()?;
        Ok(existed)
    }

    // -------------------------------------------------------------------------
    // Toolkit Preferences (JSON)
    // -------------------------------------------------------------------------

    /// Save default `ToolkitPrefs` JSON into `toolkit_prefs["default"]`.
    pub fn save_toolkit_prefs(&self, prefs: &ToolkitPrefs) -> StorageResult<()> {
        self.save_toolkit_prefs_for(TOOLKIT_PREFS_DEFAULT_KEY, prefs)
    }

    /// Load default `ToolkitPrefs` from `toolkit_prefs["default"]` (or defaults if unset).
    pub fn load_toolkit_prefs(&self) -> StorageResult<ToolkitPrefs> {
        self.load_toolkit_prefs_for(TOOLKIT_PREFS_DEFAULT_KEY)
    }

    /// Save `ToolkitPrefs` under a specific profile/account key.
    pub fn save_toolkit_prefs_for(&self, key: &str, prefs: &ToolkitPrefs) -> StorageResult<()> {
        self.save_toolkit_json(key, prefs)
    }

    /// Load `ToolkitPrefs` under a specific profile/account key (clamped to valid ranges).
    pub fn load_toolkit_prefs_for(&self, key: &str) -> StorageResult<ToolkitPrefs> {
        let mut prefs = self
            .load_toolkit_json::<ToolkitPrefs>(key)?
            .unwrap_or_default();
        prefs.clamp_values();
        Ok(prefs)
    }

    /// Save any serializable preference object into `toolkit_prefs` under `key`.
    pub fn save_toolkit_json<T: Serialize>(&self, key: &str, value: &T) -> StorageResult<()> {
        let json = serde_json::to_string(value)?;
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(TOOLKIT_PREFS_TABLE)?;
            table.insert(key, json.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Load any deserializable preference object from `toolkit_prefs` under `key`.
    pub fn load_toolkit_json<T: DeserializeOwned>(&self, key: &str) -> StorageResult<Option<T>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(TOOLKIT_PREFS_TABLE) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        match table.get(key)? {
            Some(guard) => Ok(Some(serde_json::from_str(guard.value())?)),
            None => Ok(None),
        }
    }

    /// Delete an entry from `toolkit_prefs`.
    pub fn delete_toolkit_key(&self, key: &str) -> StorageResult<bool> {
        let write_txn = self.db.begin_write()?;
        let existed = {
            let mut table = write_txn.open_table(TOOLKIT_PREFS_TABLE)?;
            let existed = table.remove(key)?.is_some();
            existed
        };
        write_txn.commit()?;
        Ok(existed)
    }

    // -------------------------------------------------------------------------
    // Meta (key -> String)
    // -------------------------------------------------------------------------

    /// Store a string value in `meta`.
    pub fn set_meta(&self, key: &str, value: &str) -> StorageResult<()> {
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(META_TABLE)?;
            table.insert(key, value)?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Read a string value from `meta`.
    pub fn get_meta(&self, key: &str) -> StorageResult<Option<String>> {
        let read_txn = self.db.begin_read()?;
        let table = match read_txn.open_table(META_TABLE) {
            Ok(t) => t,
            Err(TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        Ok(table.get(key)?.map(|g| g.value().to_string()))
    }

    /// Delete a key from `meta`. Returns `true` if it existed.
    pub fn delete_meta(&self, key: &str) -> StorageResult<bool> {
        let write_txn = self.db.begin_write()?;
        let existed = {
            let mut table = write_txn.open_table(META_TABLE)?;
            let existed = table.remove(key)?.is_some();
            existed
        };
        write_txn.commit()?;
        Ok(existed)
    }

    /// Serialize and store a typed JSON value in `meta`.
    pub fn set_meta_json<T: Serialize>(&self, key: &str, value: &T) -> StorageResult<()> {
        let json = serde_json::to_string(value)?;
        self.set_meta(key, &json)
    }

    /// Read and deserialize a typed JSON value from `meta`.
    pub fn get_meta_json<T: DeserializeOwned>(&self, key: &str) -> StorageResult<Option<T>> {
        match self.get_meta(key)? {
            Some(raw) => Ok(Some(serde_json::from_str(&raw)?)),
            None => Ok(None),
        }
    }

    // -------------------------------------------------------------------------
    // Maintenance & Cache Clearing
    // -------------------------------------------------------------------------

    /// Clear cached Chatwork entities (`rooms`, `contacts`, `categories`, `room_messages`,
    /// and internal ordering/sync keys), preserving local drafts, folder prefs, and toolkit prefs.
    pub fn clear_chat_cache(&self) -> StorageResult<()> {
        let write_txn = self.db.begin_write()?;
        {
            write_txn.open_table(ROOMS_TABLE)?.retain(|_, _| false)?;
            write_txn.open_table(CONTACTS_TABLE)?.retain(|_, _| false)?;
            write_txn
                .open_table(CATEGORIES_TABLE)?
                .retain(|_, _| false)?;
            write_txn
                .open_table(ROOM_MESSAGES_TABLE)?
                .retain(|_, _| false)?;

            let mut meta = write_txn.open_table(META_TABLE)?;
            meta.remove(META_ROOMS_ORDER)?;
            meta.remove(META_CONTACTS_ORDER)?;
            meta.remove(META_CATEGORIES_ORDER)?;
            meta.remove(META_LAST_SYNC_TIME)?;
            meta.remove(META_MY_PROFILE)?;
        }
        write_txn.commit()?;
        Ok(())
    }

    /// Clear all 8 tables (useful on full reset or tests) and restore `schema_version`.
    pub fn clear_all(&self) -> StorageResult<()> {
        let write_txn = self.db.begin_write()?;
        {
            write_txn.open_table(ROOMS_TABLE)?.retain(|_, _| false)?;
            write_txn.open_table(CONTACTS_TABLE)?.retain(|_, _| false)?;
            write_txn
                .open_table(CATEGORIES_TABLE)?
                .retain(|_, _| false)?;
            write_txn
                .open_table(ROOM_MESSAGES_TABLE)?
                .retain(|_, _| false)?;
            write_txn
                .open_table(ROOM_DRAFTS_TABLE)?
                .retain(|_, _| false)?;
            write_txn
                .open_table(FOLDER_PREFS_TABLE)?
                .retain(|_, _| false)?;
            write_txn
                .open_table(TOOLKIT_PREFS_TABLE)?
                .retain(|_, _| false)?;
            let mut meta = write_txn.open_table(META_TABLE)?;
            meta.retain(|_, _| false)?;
            meta.insert(META_SCHEMA_VERSION, DB_SCHEMA_VERSION)?;
        }
        write_txn.commit()?;
        Ok(())
    }
}

fn read_meta_json_in_txn<T: DeserializeOwned>(
    read_txn: &redb::ReadTransaction,
    key: &str,
) -> StorageResult<Option<T>> {
    let table = match read_txn.open_table(META_TABLE) {
        Ok(t) => t,
        Err(TableError::TableDoesNotExist(_)) => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    match table.get(key)? {
        Some(guard) => Ok(serde_json::from_str(guard.value()).ok()),
        None => Ok(None),
    }
}

fn reorder_u64_map<T>(
    mut by_id: HashMap<u64, T>,
    sorted_ids: Vec<u64>,
    preferred_order: Option<Vec<u64>>,
) -> Vec<T> {
    let mut out = Vec::with_capacity(by_id.len());
    if let Some(order) = preferred_order {
        for id in order {
            if let Some(item) = by_id.remove(&id) {
                out.push(item);
            }
        }
    }
    for id in sorted_ids {
        if let Some(item) = by_id.remove(&id) {
            out.push(item);
        }
    }
    out
}

fn reorder_string_map<T>(
    mut by_id: HashMap<String, T>,
    sorted_ids: Vec<String>,
    preferred_order: Option<Vec<String>>,
) -> Vec<T> {
    let mut out = Vec::with_capacity(by_id.len());
    if let Some(order) = preferred_order {
        for id in order {
            if let Some(item) = by_id.remove(&id) {
                out.push(item);
            }
        }
    }
    for id in sorted_ids {
        if let Some(item) = by_id.remove(&id) {
            out.push(item);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_test_dir(label: &str) -> PathBuf {
        let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "thk_chat_storage_db_{label}_{}_{}",
            std::process::id(),
            n
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct DummyRoom {
        room_id: u64,
        name: String,
        unread: u32,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct DummyContact {
        account_id: u64,
        name: String,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct DummyCategory {
        id: String,
        name: String,
        room_ids: Vec<u64>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct DummyMessage {
        message_id: String,
        body: String,
    }

    #[test]
    fn rooms_contacts_categories_preserve_server_order_and_crud() {
        let dir = temp_test_dir("entities");
        let db = LocalDb::open_at(dir.join("cache.redb")).expect("open db");

        let rooms = vec![
            DummyRoom { room_id: 300, name: "Gamma".into(), unread: 2 },
            DummyRoom { room_id: 100, name: "Alpha".into(), unread: 0 },
            DummyRoom { room_id: 200, name: "Beta".into(), unread: 5 },
        ];
        db.replace_rooms(rooms.iter().map(|r| (r.room_id, r)))
            .expect("replace rooms");
        assert_eq!(db.room_count().unwrap(), 3);
        let loaded_rooms: Vec<DummyRoom> = db.load_rooms().unwrap();
        assert_eq!(loaded_rooms, rooms);

        // Single upsert + lookup + delete
        let extra_room = DummyRoom { room_id: 400, name: "Delta".into(), unread: 1 };
        db.put_room(400, &extra_room).unwrap();
        assert_eq!(db.get_room::<DummyRoom>(400).unwrap(), Some(extra_room));
        assert!(db.delete_room(100).unwrap());
        assert_eq!(db.get_room::<DummyRoom>(100).unwrap(), None);
        assert_eq!(db.room_count().unwrap(), 3);

        // Contacts preserve order
        let contacts = vec![
            DummyContact { account_id: 99, name: "Zed".into() },
            DummyContact { account_id: 12, name: "Alice".into() },
        ];
        db.replace_contacts(contacts.iter().map(|c| (c.account_id, c)))
            .unwrap();
        assert_eq!(db.load_contacts::<DummyContact>().unwrap(), contacts);
        assert_eq!(db.contact_count().unwrap(), 2);

        // Categories preserve order
        let categories = vec![
            DummyCategory { id: "cat_z".into(), name: "Z".into(), room_ids: vec![300] },
            DummyCategory { id: "cat_a".into(), name: "A".into(), room_ids: vec![200] },
        ];
        db.replace_categories(categories.iter().map(|c| (c.id.as_str(), c)))
            .unwrap();
        assert_eq!(db.load_categories::<DummyCategory>().unwrap(), categories);
        assert_eq!(db.category_count().unwrap(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn room_messages_and_capped_tail_roundtrip() {
        let dir = temp_test_dir("messages");
        let db = LocalDb::open_at(dir.join("cache.redb")).unwrap();

        assert!(db.load_room_messages::<DummyMessage>(777).unwrap().is_empty());

        let msgs: Vec<DummyMessage> = (1..=10)
            .map(|i| DummyMessage {
                message_id: format!("m{i}"),
                body: format!("hello {i}"),
            })
            .collect();

        db.save_room_messages(777, &msgs).unwrap();
        assert_eq!(db.load_room_messages::<DummyMessage>(777).unwrap().len(), 10);

        db.save_room_messages_capped(777, &msgs, 3).unwrap();
        let capped: Vec<DummyMessage> = db.load_room_messages(777).unwrap();
        assert_eq!(capped.len(), 3);
        assert_eq!(capped[0].message_id, "m8");
        assert_eq!(capped[2].message_id, "m10");

        assert!(db.delete_room_messages(777).unwrap());
        assert!(db.load_room_messages::<DummyMessage>(777).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drafts_persist_and_delete_when_cleared() {
        let dir = temp_test_dir("drafts");
        let db = LocalDb::open_at(dir.join("cache.redb")).unwrap();

        db.save_draft(101, "Hello [To:123]").unwrap();
        db.save_draft(202, "Second draft").unwrap();
        assert_eq!(db.load_draft(101).unwrap().as_deref(), Some("Hello [To:123]"));
        assert_eq!(db.load_all_drafts().unwrap().len(), 2);

        // Saving empty string deletes the draft cleanly
        db.save_draft(101, "").unwrap();
        assert_eq!(db.load_draft(101).unwrap(), None);
        assert_eq!(db.load_all_drafts().unwrap().len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn folder_prefs_toolkit_prefs_and_meta_survive_reopen() {
        let dir = temp_test_dir("prefs_reopen");
        let db_path = dir.join("cache.redb");

        {
            let db = LocalDb::open_at(&db_path).unwrap();

            let mut fprefs = FolderPreferences::default();
            fprefs.parents.insert("2".into(), "1".into());
            fprefs.order.insert("".into(), vec!["1".into(), "3".into()]);
            fprefs.collapsed.insert("1".into());
            fprefs.merge_uncategorized = false;
            db.save_folder_prefs("acct_555", &fprefs).unwrap();

            let mut tprefs = ToolkitPrefs::default();
            tprefs.language = "vi".into();
            tprefs.theme = ThemePreference::Dark;
            tprefs.app_icon = "dog".into();
            tprefs.zoom_factor = 1.25;
            tprefs.set_toolbar_button(None, "code", false);
            tprefs.set_toolbar_button(Some(999), "code", true);
            tprefs.record_recent_emoji(":)");
            tprefs.record_recent_emoji("(bow)");
            tprefs.record_recent_emoji(":)");
            db.save_toolkit_prefs(&tprefs).unwrap();

            db.set_meta(META_LAST_ACCOUNT_ID, "acct_555").unwrap();
            db.set_meta(META_LAST_HOST, "https://www.chatwork.com").unwrap();
        }

        // Reopen from disk
        let db = LocalDb::open_at(&db_path).unwrap();
        assert!(db.has_folder_prefs("acct_555").unwrap());
        let loaded_folder = db.load_folder_prefs("acct_555").unwrap();
        assert_eq!(loaded_folder.parents.get("2").map(String::as_str), Some("1"));
        assert!(!loaded_folder.merge_uncategorized);
        assert!(loaded_folder.collapsed.contains("1"));

        let loaded_toolkit = db.load_toolkit_prefs().unwrap();
        assert_eq!(loaded_toolkit.language, "vi");
        assert_eq!(loaded_toolkit.theme, ThemePreference::Dark);
        assert_eq!(loaded_toolkit.app_icon, "dog");
        assert_eq!(loaded_toolkit.recent_emojis, vec![":)", "(bow)"]);
        assert!(!loaded_toolkit.is_toolbar_button_enabled("code", None, "General"));
        assert!(loaded_toolkit.is_toolbar_button_enabled("code", Some(999), "General"));
        assert!(loaded_toolkit.is_toolbar_button_enabled(
            "leave",
            None,
            "Attendance infor_THKHN"
        ));
        assert!(!loaded_toolkit.is_toolbar_button_enabled("leave", None, "Random Room"));

        assert_eq!(
            db.get_meta(META_LAST_ACCOUNT_ID).unwrap().as_deref(),
            Some("acct_555")
        );
        assert_eq!(
            db.get_meta(META_SCHEMA_VERSION).unwrap().as_deref(),
            Some(DB_SCHEMA_VERSION)
        );

        // clear_chat_cache preserves drafts, folder_prefs, and toolkit_prefs
        db.save_draft(55, "keep me").unwrap();
        db.put_room(55, &DummyRoom { room_id: 55, name: "Tmp".into(), unread: 0 })
            .unwrap();
        db.clear_chat_cache().unwrap();
        assert_eq!(db.room_count().unwrap(), 0);
        assert_eq!(db.load_draft(55).unwrap().as_deref(), Some("keep me"));
        assert!(db.has_folder_prefs("acct_555").unwrap());
        assert_eq!(db.load_toolkit_prefs().unwrap().app_icon, "dog");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_or_recreate_recovers_from_corrupted_db_file() {
        let dir = temp_test_dir("corrupt");
        let db_path = dir.join("cache.redb");
        std::fs::write(&db_path, b"not a valid redb database file!!!").unwrap();

        let db = LocalDb::open_or_recreate(&db_path).expect("should recreate cleanly");
        db.set_meta("ok", "1").unwrap();
        assert_eq!(db.get_meta("ok").unwrap().as_deref(), Some("1"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
