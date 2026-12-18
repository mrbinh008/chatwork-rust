//! Pure-Rust local storage and media caching layer for THK-Chat Native UI.
//!
//! Layout under `%APPDATA%\Chatwork\` (or `$THK_CHAT_CONFIG_DIR` when set to an absolute path):
//! - `cache.redb`: ACID embedded `redb` 2.x database (`LocalDb`)
//! - `media_cache/`: Async disk + memory LRU cache up to 200 MiB (`MediaCache`)
//! - `migration`: THK folder tree v1 JSON import/export & legacy settings migration

#![allow(dead_code, unused_imports)]

pub mod db;
pub mod media_cache;
pub mod migration;

use std::path::{Path, PathBuf};

use tracing::warn;

pub use db::{
    LocalDb, StorageError, StorageResult, ThemePreference, ToolkitPrefs, DB_SCHEMA_VERSION,
    DEFAULT_MAX_CACHED_MESSAGES_PER_ROOM, META_LAST_ACCOUNT_ID, META_LAST_HOST, META_LAST_ROOM_ID,
    META_LAST_SYNC_TIME, META_MY_PROFILE, META_SCHEMA_VERSION, TOOLKIT_PREFS_DEFAULT_KEY,
};
pub use media_cache::{
    decode_image_to_rgba_handle, decode_image_to_rgba_handle_with_max_dim, referer_for_media_url,
    safe_cache_filename, sha256_hex, validate_image_content_type, validate_image_payload,
    CachedMedia, EvictionReport, MediaCache, MediaCacheConfig, MediaCacheStats,
    AVATAR_MAX_DECODED_DIMENSION, DEFAULT_MAX_DISK_BYTES, DEFAULT_MAX_ITEM_BYTES,
    DEFAULT_MAX_MEMORY_BYTES, DEFAULT_MAX_MEMORY_ENTRIES, FILE_PREVIEW_MAX_DECODED_DIMENSION,
    INLINE_THUMB_MAX_DECODED_DIMENSION, MAX_CONCURRENT_DOWNLOADS, MAX_DECODED_IMAGE_DIMENSION,
};
pub use migration::{
    apply_folder_tree_import, import_folder_tree_file_into_db, migrate_existing_config_into_db,
    migrate_legacy_toolkit_json, normalize_app_icon, normalize_language, parse_folder_tree_json,
    preview_folder_tree_import_from_file, read_folder_tree_file, read_legacy_config,
    write_folder_tree_file, LegacyConfigSnapshot, MigrationError, MigrationSummary,
    MAX_MIGRATION_FILE_BYTES, META_MIGRATED_CONFIG_V1,
};

/// Base local application data directory (`%APPDATA%\Chatwork` on Windows,
/// `~/Library/Application Support/Chatwork` on macOS, or `$THK_CHAT_CONFIG_DIR`).
pub fn default_data_dir() -> PathBuf {
    if let Some(directory) = std::env::var_os("THK_CHAT_CONFIG_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
    {
        return directory;
    }
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("Chatwork")
}

/// Default `redb` database path: `%APPDATA%\Chatwork\cache.redb`.
pub fn default_db_path() -> PathBuf {
    default_data_dir().join("cache.redb")
}

/// Default media cache directory: `%APPDATA%\Chatwork\media_cache`.
pub fn default_media_cache_dir() -> PathBuf {
    default_data_dir().join("media_cache")
}

/// Default legacy/shared config JSON path: `%APPDATA%\Chatwork\config.json`.
pub fn default_config_path() -> PathBuf {
    default_data_dir().join("config.json")
}

/// Unified thread-safe facade combining the embedded `LocalDb` and async `MediaCache`.
#[derive(Debug, Clone)]
pub struct LocalStorage {
    pub db: LocalDb,
    pub media: MediaCache,
}

impl LocalStorage {
    /// Open or initialize local storage in `%APPDATA%\Chatwork\`, running idempotent
    /// legacy `config.json` migration best-effort.
    pub fn open_default() -> StorageResult<Self> {
        Self::open_in_dir(default_data_dir())
    }

    /// Open or initialize local storage anchored at `data_dir` (`cache.redb` + `media_cache/`).
    pub fn open_in_dir(data_dir: impl AsRef<Path>) -> StorageResult<Self> {
        let dir = data_dir.as_ref();
        let db = LocalDb::open_or_recreate(dir.join("cache.redb"))?;
        let media = MediaCache::open_in_dir(dir.join("media_cache"))?;

        if let Err(err) = migrate_existing_config_into_db(&db, dir.join("config.json")) {
            warn!(
                dir = %dir.display(),
                error = %err,
                "Best-effort legacy config.json migration skipped"
            );
        }

        Ok(Self { db, media })
    }

    /// Open local storage anchored at `data_dir` with a caller-supplied `reqwest::Client`
    /// for authenticated media downloads.
    pub fn open_in_dir_with_client(
        data_dir: impl AsRef<Path>,
        http_client: reqwest::Client,
    ) -> StorageResult<Self> {
        let dir = data_dir.as_ref();
        let db = LocalDb::open_or_recreate(dir.join("cache.redb"))?;
        let media = MediaCache::with_config_and_client(
            MediaCacheConfig::in_dir(dir.join("media_cache")),
            http_client,
        )?;

        if let Err(err) = migrate_existing_config_into_db(&db, dir.join("config.json")) {
            warn!(
                dir = %dir.display(),
                error = %err,
                "Best-effort legacy config.json migration skipped"
            );
        }

        Ok(Self { db, media })
    }

    /// Clear cached Chatwork entities and cached media files while preserving user preferences
    /// (`folder_prefs`, `toolkit_prefs`, and room drafts).
    pub async fn clear_caches(&self) -> StorageResult<()> {
        self.db.clear_chat_cache()?;
        self.media.clear().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static FACADE_COUNTER: AtomicU64 = AtomicU64::new(0);

    #[tokio::test]
    async fn local_storage_facade_opens_migrates_and_caches() {
        let n = FACADE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "thk_chat_storage_facade_{}_{}",
            std::process::id(),
            n
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        std::fs::write(
            dir.join("config.json"),
            r#"{"local_language":"vi","app_icon":"dog","zoom_factor":1.1}"#,
        )
        .unwrap();

        let storage = LocalStorage::open_in_dir(&dir).expect("open LocalStorage facade");
        let prefs = storage.db.load_toolkit_prefs().unwrap();
        assert_eq!(prefs.language, "vi");
        assert_eq!(prefs.app_icon, "dog");

        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 106, 156, 255]));
        let mut png_bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut png_bytes, image::ImageFormat::Png)
            .unwrap();
        let png_vec = png_bytes.into_inner();
        let expected_len = png_vec.len();

        let cached = storage
            .media
            .put_bytes("https://example.test/icon.png", png_vec)
            .await
            .unwrap();
        assert_eq!(cached.len(), expected_len);
        assert_eq!(cached.dimensions(), Some((2, 2)));
        assert!(storage.media.has_on_disk("https://example.test/icon.png"));

        storage.db.save_draft(42, "draft text").unwrap();
        storage.clear_caches().await.unwrap();
        assert!(!storage.media.has_on_disk("https://example.test/icon.png"));
        assert_eq!(storage.db.load_draft(42).unwrap().as_deref(), Some("draft text"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
