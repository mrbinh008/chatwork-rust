//! Async disk + memory LRU cache for Chatwork avatars, thumbnails, and inline images.
//!
//! Features:
//! - Persistent disk cache at `%APPDATA%\Chatwork\media_cache\` capped at 200 MiB by default
//! - In-memory LRU cache storing raw bytes + reusable `iced::widget::image::Handle`
//!   (stable `Handle` ID avoids redundant GPU texture re-decoding on every frame)
//! - Deterministic pure-Rust SHA-256 filename hashing (path-traversal safe on Windows & macOS)
//! - Bounded download concurrency (max 6 parallel `reqwest` downloads via `tokio::sync::Semaphore`)
//! - In-flight request deduplication (singleflight) so duplicate URLs download once
//! - LRU disk eviction ordered by file modification time (`mtime`) and size

use std::collections::HashMap;
use std::fmt;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use iced::widget::image::Handle as ImageHandle;
use tokio::sync::{watch, Mutex as AsyncMutex, Semaphore};
use tracing::{debug, warn};

use super::db::{StorageError, StorageResult};

/// Default disk cache limit: 120 MiB.
pub const DEFAULT_MAX_DISK_BYTES: u64 = 120 * 1024 * 1024;

/// Default in-memory LRU byte budget: 12 MiB.
pub const DEFAULT_MAX_MEMORY_BYTES: usize = 12 * 1024 * 1024;

/// Default maximum in-memory cached entries.
pub const DEFAULT_MAX_MEMORY_ENTRIES: usize = 192;

/// Default maximum parallel media downloads (keeps peak decode RAM & CPU bounded).
pub const MAX_CONCURRENT_DOWNLOADS: usize = 3;

/// Default maximum size of a single cached media item: 20 MiB.
pub const DEFAULT_MAX_ITEM_BYTES: usize = 20 * 1024 * 1024;

/// Maximum decoded dimension for user & room avatars (~64 KiB RGBA8 max, sharp at 150-200% DPI).
pub const AVATAR_MAX_DECODED_DIMENSION: u32 = 128;

/// Maximum decoded dimension for inline chat thumbnails (crisp previews without blurry upscaling).
pub const INLINE_THUMB_MAX_DECODED_DIMENSION: u32 = 720;

/// Maximum decoded dimension for File Manager full image previews.
pub const FILE_PREVIEW_MAX_DECODED_DIMENSION: u32 = 1280;

/// Maximum pixel dimension (width or height) kept after decoding into RGBA8 for GPU display.
pub const MAX_DECODED_IMAGE_DIMENSION: u32 = 1600;

/// Rendering purpose used to pick a crisp yet memory-bounded RGBA decode cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaPurpose {
    /// User and group chat avatars (capped at [`AVATAR_MAX_DECODED_DIMENSION`] = 128px).
    Avatar,
    /// Inline chat image previews/thumbnails (capped at [`INLINE_THUMB_MAX_DECODED_DIMENSION`] = 720px).
    InlineThumbnail,
    /// Full image previews inside the File Manager modal (capped at [`FILE_PREVIEW_MAX_DECODED_DIMENSION`] = 1280px).
    FilePreview,
    /// Uncapped up to [`MAX_DECODED_IMAGE_DIMENSION`] (1600px).
    Original,
}

impl MediaPurpose {
    /// Maximum decoded pixel dimension (longest side) for this purpose.
    pub const fn max_decoded_dimension(self) -> u32 {
        match self {
            Self::Avatar => AVATAR_MAX_DECODED_DIMENSION,
            Self::InlineThumbnail => INLINE_THUMB_MAX_DECODED_DIMENSION,
            Self::FilePreview => FILE_PREVIEW_MAX_DECODED_DIMENSION,
            Self::Original => MAX_DECODED_IMAGE_DIMENSION,
        }
    }
}

const MEDIA_USER_AGENT: &str = concat!(
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) ",
    "AppleWebKit/537.36 (KHTML, like Gecko) ",
    "Chrome/128.0.0.0 Safari/537.36 Chatwork/2.25.8"
);

const MEDIA_ACCEPT_HEADER: &str = "image/avif,image/webp,image/apng,image/*,*/*;q=0.8";
const DEFAULT_REFERER_HEADER: &str = "https://www.chatwork.com/";

const ORPHAN_TMP_AGE: Duration = Duration::from_secs(600);

/// Configuration options for [`MediaCache`].
#[derive(Debug, Clone)]
pub struct MediaCacheConfig {
    pub cache_dir: PathBuf,
    pub max_disk_bytes: u64,
    pub max_memory_bytes: usize,
    pub max_memory_entries: usize,
    pub max_concurrent_downloads: usize,
    pub max_item_bytes: usize,
}

impl Default for MediaCacheConfig {
    fn default() -> Self {
        Self {
            cache_dir: super::default_media_cache_dir(),
            max_disk_bytes: DEFAULT_MAX_DISK_BYTES,
            max_memory_bytes: DEFAULT_MAX_MEMORY_BYTES,
            max_memory_entries: DEFAULT_MAX_MEMORY_ENTRIES,
            max_concurrent_downloads: MAX_CONCURRENT_DOWNLOADS,
            max_item_bytes: DEFAULT_MAX_ITEM_BYTES,
        }
    }
}

impl MediaCacheConfig {
    /// Create a configuration anchored at `cache_dir` using default size/concurrency caps.
    pub fn in_dir(cache_dir: impl AsRef<Path>) -> Self {
        Self {
            cache_dir: cache_dir.as_ref().to_path_buf(),
            ..Self::default()
        }
    }
}

/// Cached media payload pairing raw encoded bytes with a stable Iced image handle.
#[derive(Clone)]
pub struct CachedMedia {
    pub bytes: Arc<Vec<u8>>,
    pub handle: ImageHandle,
}

impl CachedMedia {
    /// Strictly validate and decode image bytes (PNG, JPEG, WebP, GIF, BMP, ICO) into
    /// RGBA8 pixels (`iced::widget::image::Handle::from_rgba`), downscaling images larger
    /// than [`MAX_DECODED_IMAGE_DIMENSION`] on their longest side.
    pub fn try_from_image_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        let (handle, _w, _h) = decode_image_to_rgba_handle(&bytes)?;
        Ok(Self {
            bytes: Arc::new(bytes),
            handle,
        })
    }

    /// Decode image bytes into a downscaled `ImageHandle::Rgba` (bounded by `max_dim` on the
    /// longest side) while retaining zero raw encoded bytes in RAM (`bytes` is empty).
    ///
    /// Designed for memory-LRU entries whose raw file already lives on disk, avoiding
    /// double-holding multi-MB PNG/JPEG payloads alongside decoded RGBA8 pixels.
    pub fn try_from_image_bytes_handle_only(bytes: &[u8], max_dim: u32) -> Result<Self, String> {
        let (handle, _w, _h) = decode_image_to_rgba_handle_with_max_dim(bytes, max_dim)?;
        Ok(Self {
            bytes: Arc::new(Vec::new()),
            handle,
        })
    }

    /// Build a [`CachedMedia`] entry, decoding to `Handle::from_rgba` when valid and falling
    /// back to `Handle::from_bytes` only if decoding fails.
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        let handle = match decode_image_to_rgba_handle(&bytes) {
            Ok((rgba_handle, _, _)) => rgba_handle,
            Err(err) => {
                warn!(
                    bytes_len = bytes.len(),
                    error = %err,
                    "Falling back to raw Handle::from_bytes after image decode failure"
                );
                ImageHandle::from_bytes(bytes.clone())
            }
        };
        Self {
            bytes: Arc::new(bytes),
            handle,
        }
    }

    /// Encoded payload length in bytes.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn as_slice(&self) -> &[u8] {
        self.bytes.as_slice()
    }

    /// Decoded `(width, height)` when backed by `Handle::Rgba`.
    pub fn dimensions(&self) -> Option<(u32, u32)> {
        match &self.handle {
            ImageHandle::Rgba { width, height, .. } => Some((*width, *height)),
            _ => None,
        }
    }

    /// Approximate in-memory footprint (encoded bytes + decoded RGBA pixels when present).
    pub fn memory_footprint_bytes(&self) -> usize {
        match &self.handle {
            ImageHandle::Rgba { pixels, .. } => self.bytes.len().saturating_add(pixels.len()),
            _ => self.bytes.len(),
        }
    }
}

impl fmt::Debug for CachedMedia {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CachedMedia")
            .field("bytes_len", &self.bytes.len())
            .field("handle_id", &self.handle.id())
            .finish()
    }
}

/// Summary returned after a disk eviction pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EvictionReport {
    pub removed_files: usize,
    pub freed_bytes: u64,
    pub remaining_bytes: u64,
}

/// Runtime cache usage metrics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MediaCacheStats {
    pub memory_entries: usize,
    pub memory_bytes: usize,
    pub approx_disk_bytes: u64,
    pub in_flight_downloads: usize,
}

struct MemoryEntry {
    media: CachedMedia,
    last_used_seq: u64,
    size: usize,
}

struct MemoryLru {
    entries: HashMap<String, MemoryEntry>,
    total_bytes: usize,
    max_bytes: usize,
    max_entries: usize,
    clock: u64,
}

impl MemoryLru {
    fn new(max_bytes: usize, max_entries: usize) -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            max_bytes,
            max_entries: max_entries.max(1),
            clock: 0,
        }
    }

    fn next_seq(&mut self) -> u64 {
        self.clock = self.clock.wrapping_add(1);
        self.clock
    }

    fn get(&mut self, key: &str) -> Option<CachedMedia> {
        let seq = self.next_seq();
        let entry = self.entries.get_mut(key)?;
        entry.last_used_seq = seq;
        Some(entry.media.clone())
    }

    fn insert(&mut self, key: String, media: CachedMedia) {
        let size = media.memory_footprint_bytes();
        if size > self.max_bytes {
            // Too large for RAM cache; keep it disk-backed without thrashing hot avatars.
            return;
        }
        let seq = self.next_seq();
        if let Some(prev) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.size);
        }
        self.total_bytes = self.total_bytes.saturating_add(size);
        self.entries.insert(
            key,
            MemoryEntry {
                media,
                last_used_seq: seq,
                size,
            },
        );
        self.evict_excess();
    }

    fn remove(&mut self, key: &str) -> bool {
        let mut removed = false;
        if let Some(prev) = self.entries.remove(key) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.size);
            removed = true;
        }
        let sized_prefix = format!("{key}@d");
        let matching_sized: Vec<String> = self
            .entries
            .keys()
            .filter(|k| k.starts_with(&sized_prefix))
            .cloned()
            .collect();
        for sized_key in matching_sized {
            if let Some(prev) = self.entries.remove(&sized_key) {
                self.total_bytes = self.total_bytes.saturating_sub(prev.size);
                removed = true;
            }
        }
        removed
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }

    fn evict_excess(&mut self) {
        while self.total_bytes > self.max_bytes || self.entries.len() > self.max_entries {
            let victim = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used_seq)
                .map(|(k, _)| k.clone());
            let Some(victim_key) = victim else {
                break;
            };
            if let Some(removed) = self.entries.remove(&victim_key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.size);
            }
        }
    }
}

type InFlightTx = watch::Sender<Option<Result<CachedMedia, String>>>;
type InFlightMap = HashMap<String, InFlightTx>;

struct MediaCacheInner {
    config: MediaCacheConfig,
    http_client: reqwest::Client,
    semaphore: Arc<Semaphore>,
    memory: Mutex<MemoryLru>,
    in_flight: Arc<Mutex<InFlightMap>>,
    evict_lock: AsyncMutex<()>,
    approx_disk_bytes: AtomicU64,
    disk_bytes_initialized: AtomicBool,
    tmp_seq: AtomicU64,
}

/// Thread-safe, cheaply cloneable async disk + memory LRU cache for media assets.
#[derive(Clone)]
pub struct MediaCache {
    inner: Arc<MediaCacheInner>,
}

impl fmt::Debug for MediaCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaCache")
            .field("cache_dir", &self.inner.config.cache_dir)
            .field("max_disk_bytes", &self.inner.config.max_disk_bytes)
            .field("max_memory_bytes", &self.inner.config.max_memory_bytes)
            .field(
                "max_concurrent_downloads",
                &self.inner.config.max_concurrent_downloads,
            )
            .finish()
    }
}

struct InFlightGuard {
    key: String,
    in_flight: Arc<Mutex<InFlightMap>>,
    tx: InFlightTx,
    completed: bool,
}

impl InFlightGuard {
    fn finish(mut self, result: Result<CachedMedia, String>) {
        self.completed = true;
        if let Ok(mut guard) = self.in_flight.lock() {
            guard.remove(&self.key);
        }
        let _ = self.tx.send(Some(result));
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if !self.completed {
            if let Ok(mut guard) = self.in_flight.lock() {
                guard.remove(&self.key);
            }
            let _ = self
                .tx
                .send(Some(Err("in-flight media download cancelled".to_string())));
        }
    }
}

impl MediaCache {
    /// Open or create the default media cache at `%APPDATA%\Chatwork\media_cache\`.
    pub fn open_default() -> StorageResult<Self> {
        Self::with_config(MediaCacheConfig::default())
    }

    /// Open or create a media cache in `cache_dir` with default limits (200 MiB disk, 6 parallel downloads).
    pub fn open_in_dir(cache_dir: impl AsRef<Path>) -> StorageResult<Self> {
        Self::with_config(MediaCacheConfig::in_dir(cache_dir))
    }

    /// Create a media cache with custom configuration and default `reqwest::Client`.
    pub fn with_config(config: MediaCacheConfig) -> StorageResult<Self> {
        let client = reqwest::Client::builder()
            .user_agent(MEDIA_USER_AGENT)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(45))
            .build()?;
        Self::with_config_and_client(config, client)
    }

    /// Create a media cache with custom configuration and a caller-supplied `reqwest::Client`
    /// (for example, one sharing Chatwork's authenticated cookie jar).
    pub fn with_config_and_client(
        config: MediaCacheConfig,
        http_client: reqwest::Client,
    ) -> StorageResult<Self> {
        std::fs::create_dir_all(&config.cache_dir)?;
        let permits = config.max_concurrent_downloads.max(1);
        let mem_bytes = config.max_memory_bytes;
        let mem_entries = config.max_memory_entries;
        Ok(Self {
            inner: Arc::new(MediaCacheInner {
                config,
                http_client,
                semaphore: Arc::new(Semaphore::new(permits)),
                memory: Mutex::new(MemoryLru::new(mem_bytes, mem_entries)),
                in_flight: Arc::new(Mutex::new(HashMap::new())),
                evict_lock: AsyncMutex::new(()),
                approx_disk_bytes: AtomicU64::new(0),
                disk_bytes_initialized: AtomicBool::new(false),
                tmp_seq: AtomicU64::new(1),
            }),
        })
    }

    /// Directory where cached media files are persisted.
    pub fn cache_dir(&self) -> &Path {
        &self.inner.config.cache_dir
    }

    /// Deterministic, path-safe filesystem path for a cache key/URL.
    pub fn disk_path_for_key(&self, key: &str) -> PathBuf {
        self.inner.config.cache_dir.join(safe_cache_filename(key))
    }

    /// Return current memory/disk/in-flight cache statistics.
    pub fn stats(&self) -> MediaCacheStats {
        let (memory_entries, memory_bytes) = self
            .inner
            .memory
            .lock()
            .map(|m| (m.entries.len(), m.total_bytes))
            .unwrap_or((0, 0));
        let in_flight_downloads = self
            .inner
            .in_flight
            .lock()
            .map(|m| m.len())
            .unwrap_or(0);
        MediaCacheStats {
            memory_entries,
            memory_bytes,
            approx_disk_bytes: self.inner.approx_disk_bytes.load(Ordering::Relaxed),
            in_flight_downloads,
        }
    }

    /// Fast synchronous memory-LRU lookup (ideal inside Iced `view()`).
    pub fn get_memory(&self, key: &str) -> Option<CachedMedia> {
        self.inner.memory.lock().ok()?.get(key)
    }

    /// Fast synchronous memory-LRU lookup returning a reusable `iced::widget::image::Handle`.
    pub fn get_memory_handle(&self, key: &str) -> Option<ImageHandle> {
        self.get_memory(key).map(|m| m.handle)
    }

    /// Fast synchronous memory-LRU lookup for a purpose-sized handle (`"{key}@d{max_dim}"`).
    pub fn get_memory_handle_sized(&self, key: &str, max_dim: u32) -> Option<ImageHandle> {
        let mem_key = sized_memory_key(key, max_dim);
        self.get_memory(&mem_key).map(|m| m.handle)
    }

    /// Fast synchronous memory-LRU lookup using [`MediaPurpose`].
    pub fn get_memory_handle_for_purpose(
        &self,
        key: &str,
        purpose: MediaPurpose,
    ) -> Option<ImageHandle> {
        self.get_memory_handle_sized(key, purpose.max_decoded_dimension())
    }

    /// Clear the in-memory LRU cache without touching persisted files on disk.
    pub fn trim_memory(&self) {
        if let Ok(mut mem) = self.inner.memory.lock() {
            mem.clear();
        }
    }

    /// Fast synchronous memory-LRU lookup returning raw bytes.
    pub fn get_memory_bytes(&self, key: &str) -> Option<Arc<Vec<u8>>> {
        self.get_memory(key).map(|m| m.bytes)
    }

    /// Check whether an item currently exists on disk.
    pub fn has_on_disk(&self, key: &str) -> bool {
        self.disk_path_for_key(key).is_file()
    }

    /// Synchronously look up memory cache, falling back to reading from disk cache.
    /// Automatically purges corrupt/non-image files found on disk and returns `Ok(None)`.
    pub fn get_disk_sync(&self, key: &str) -> StorageResult<Option<CachedMedia>> {
        if let Some(hit) = self.get_memory(key) {
            return Ok(Some(hit));
        }
        let path = self.disk_path_for_key(key);
        if !path.is_file() {
            return Ok(None);
        }
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let disk_len = bytes.len() as u64;
        let media = match CachedMedia::try_from_image_bytes(bytes) {
            Ok(m) => m,
            Err(err) => {
                warn!(
                    key = key,
                    path = %path.display(),
                    error = %err,
                    "Purging corrupt or non-image file from media disk cache"
                );
                let _ = std::fs::remove_file(&path);
                self.subtract_approx_disk_bytes(disk_len);
                return Ok(None);
            }
        };
        let _ = touch_file_mtime(&path);
        self.insert_memory(key, media.clone());
        Ok(Some(media))
    }

    /// Asynchronously check memory cache then disk cache without hitting the network.
    /// Automatically purges corrupt/non-image files found on disk and returns `Ok(None)`.
    pub async fn get_cached(&self, key: &str) -> StorageResult<Option<CachedMedia>> {
        if let Some(hit) = self.get_memory(key) {
            return Ok(Some(hit));
        }
        let path = self.disk_path_for_key(key);
        let bytes = match tokio::fs::read(&path).await {
            Ok(b) => b,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let disk_len = bytes.len() as u64;
        let decoded = tokio::task::spawn_blocking(move || CachedMedia::try_from_image_bytes(bytes))
            .await
            .map_err(|err| StorageError::Cancelled(err.to_string()))?;

        let media = match decoded {
            Ok(m) => m,
            Err(err) => {
                warn!(
                    key = key,
                    path = %path.display(),
                    error = %err,
                    "Purging corrupt or non-image file from media disk cache"
                );
                let _ = tokio::fs::remove_file(&path).await;
                self.subtract_approx_disk_bytes(disk_len);
                return Ok(None);
            }
        };

        let touch_path = path.clone();
        let _ = tokio::task::spawn_blocking(move || touch_file_mtime(&touch_path)).await;
        self.insert_memory(key, media.clone());
        Ok(Some(media))
    }

    /// Validate, decode, persist image bytes to disk atomically, populate memory LRU,
    /// and trigger disk eviction if over budget.
    pub async fn put_bytes(&self, key: &str, bytes: Vec<u8>) -> StorageResult<CachedMedia> {
        if key.trim().is_empty() {
            return Err(StorageError::InvalidInput(
                "media cache key cannot be empty".to_string(),
            ));
        }
        if bytes.len() > self.inner.config.max_item_bytes {
            return Err(StorageError::SizeLimitExceeded {
                actual: bytes.len(),
                max: self.inner.config.max_item_bytes,
            });
        }
        if let Err(err) = validate_image_payload(&bytes, None) {
            return Err(StorageError::InvalidInput(err));
        }

        let media = tokio::task::spawn_blocking(move || CachedMedia::try_from_image_bytes(bytes))
            .await
            .map_err(|err| StorageError::Cancelled(err.to_string()))?
            .map_err(StorageError::InvalidInput)?;

        self.store_decoded_media(key, media).await
    }

    async fn store_decoded_media(
        &self,
        key: &str,
        media: CachedMedia,
    ) -> StorageResult<CachedMedia> {
        let path = self.disk_path_for_key(key);
        let old_size = tokio::fs::metadata(&path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        let new_size = media.bytes.len() as u64;

        self.write_file_atomic(&path, media.as_slice()).await?;
        self.insert_memory(key, media.clone());

        if !self.inner.disk_bytes_initialized.load(Ordering::Relaxed) {
            let _ = self.evict_disk_if_needed().await;
        } else {
            let updated = if new_size >= old_size {
                self.inner
                    .approx_disk_bytes
                    .fetch_add(new_size - old_size, Ordering::Relaxed)
                    .saturating_add(new_size - old_size)
            } else {
                let diff = old_size - new_size;
                self.subtract_approx_disk_bytes(diff)
            };
            if updated > self.inner.config.max_disk_bytes {
                let _ = self.evict_disk_if_needed().await;
            }
        }

        Ok(media)
    }

    fn subtract_approx_disk_bytes(&self, amount: u64) -> u64 {
        let mut current = self.inner.approx_disk_bytes.load(Ordering::Relaxed);
        loop {
            let next = current.saturating_sub(amount);
            match self.inner.approx_disk_bytes.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return next,
                Err(actual) => current = actual,
            }
        }
    }

    /// Fetch media by URL using the cache's default `reqwest::Client`.
    pub async fn get_or_fetch(&self, url: &str) -> StorageResult<CachedMedia> {
        self.get_or_fetch_with_client(url, url, &self.inner.http_client)
            .await
    }

    /// Fetch media by URL and return its reusable `iced::widget::image::Handle`.
    pub async fn get_or_fetch_handle(&self, url: &str) -> StorageResult<ImageHandle> {
        Ok(self.get_or_fetch(url).await?.handle)
    }

    /// Fetch media under a custom cache `key` from `url` using a caller-provided `reqwest::Client`
    /// (e.g., authenticated Chatwork client for protected file thumbnails/inline previews).
    pub async fn get_or_fetch_with_client(
        &self,
        key: &str,
        url: &str,
        client: &reqwest::Client,
    ) -> StorageResult<CachedMedia> {
        if key.trim().is_empty() || url.trim().is_empty() {
            return Err(StorageError::InvalidInput(
                "media key and url must be non-empty".to_string(),
            ));
        }

        if let Some(hit) = self.get_cached(key).await? {
            return Ok(hit);
        }

        // Deduplicate concurrent requests for the same key.
        let maybe_follower = {
            let mut map = self
                .inner
                .in_flight
                .lock()
                .map_err(|_| StorageError::Cancelled("in_flight lock poisoned".to_string()))?;
            if let Some(existing_tx) = map.get(key) {
                Err(existing_tx.subscribe())
            } else {
                let (tx, _rx) = watch::channel(None);
                map.insert(key.to_string(), tx.clone());
                Ok(InFlightGuard {
                    key: key.to_string(),
                    in_flight: Arc::clone(&self.inner.in_flight),
                    tx,
                    completed: false,
                })
            }
        };

        match maybe_follower {
            Err(mut rx) => loop {
                if let Some(result) = rx.borrow().clone() {
                    return result.map_err(StorageError::Http);
                }
                if rx.changed().await.is_err() {
                    if let Some(hit) = self.get_cached(key).await? {
                        return Ok(hit);
                    }
                    return Err(StorageError::Cancelled(
                        "in-flight media leader dropped".to_string(),
                    ));
                }
            },
            Ok(guard) => {
                // Re-check cache after winning leader election (narrow race with prior completion).
                if let Some(hit) = self.get_cached(key).await? {
                    guard.finish(Ok(hit.clone()));
                    return Ok(hit);
                }

                let download_res = self.download_and_store(key, url, client).await;
                match download_res {
                    Ok(media) => {
                        guard.finish(Ok(media.clone()));
                        Ok(media)
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        guard.finish(Err(msg));
                        Err(err)
                    }
                }
            }
        }
    }

    /// Fetch media with custom key & `reqwest::Client` and return an Iced image handle.
    pub async fn get_or_fetch_handle_with_client(
        &self,
        key: &str,
        url: &str,
        client: &reqwest::Client,
    ) -> StorageResult<ImageHandle> {
        Ok(self
            .get_or_fetch_with_client(key, url, client)
            .await?
            .handle)
    }

    /// Fetch media by URL using the cache's default `reqwest::Client` and a [`MediaPurpose`] decode cap.
    pub async fn get_or_fetch_handle_for_purpose(
        &self,
        url: &str,
        purpose: MediaPurpose,
    ) -> StorageResult<ImageHandle> {
        self.get_or_fetch_handle_sized(url, purpose.max_decoded_dimension())
            .await
    }

    /// Fetch media under a custom cache `key` from `url` using a caller-provided `reqwest::Client`
    /// and a [`MediaPurpose`] decode cap.
    pub async fn get_or_fetch_handle_for_purpose_with_client(
        &self,
        key: &str,
        url: &str,
        http_client: &reqwest::Client,
        purpose: MediaPurpose,
    ) -> StorageResult<ImageHandle> {
        self.get_or_fetch_handle_sized_with_client(
            key,
            url,
            http_client,
            purpose.max_decoded_dimension(),
        )
        .await
    }

    /// Fetch media by URL using the cache's default `reqwest::Client`, storing the original
    /// file once on disk under `url` and caching a downscaled handle-only RGBA entry in RAM
    /// under `"{url}@d{max_dim}"`.
    pub async fn get_or_fetch_handle_sized(
        &self,
        url: &str,
        max_dim: u32,
    ) -> StorageResult<ImageHandle> {
        self.get_or_fetch_handle_sized_with_client(url, url, &self.inner.http_client, max_dim)
            .await
    }

    /// Fetch media under a custom cache `key` from `url` using a caller-provided
    /// `reqwest::Client`, persisting the original file once on disk under `key` and caching a
    /// handle-only downscaled RGBA entry in memory LRU under `"{key}@d{max_dim}"` with
    /// singleflight deduplication and bounded concurrency.
    pub async fn get_or_fetch_handle_sized_with_client(
        &self,
        key: &str,
        url: &str,
        http_client: &reqwest::Client,
        max_dim: u32,
    ) -> StorageResult<ImageHandle> {
        if key.trim().is_empty() || url.trim().is_empty() {
            return Err(StorageError::InvalidInput(
                "media key and url must be non-empty".to_string(),
            ));
        }

        let max_dim = max_dim.max(1);
        let mem_key = sized_memory_key(key, max_dim);

        if let Some(hit) = self.get_memory(&mem_key) {
            return Ok(hit.handle);
        }

        if let Some(hit) = self.get_cached_sized_handle(key, &mem_key, max_dim).await? {
            return Ok(hit);
        }

        // Singleflight deduplication keyed by `"{key}@d{max_dim}"`.
        let maybe_follower = {
            let mut map = self
                .inner
                .in_flight
                .lock()
                .map_err(|_| StorageError::Cancelled("in_flight lock poisoned".to_string()))?;
            if let Some(existing_tx) = map.get(&mem_key) {
                Err(existing_tx.subscribe())
            } else {
                let (tx, _rx) = watch::channel(None);
                map.insert(mem_key.clone(), tx.clone());
                Ok(InFlightGuard {
                    key: mem_key.clone(),
                    in_flight: Arc::clone(&self.inner.in_flight),
                    tx,
                    completed: false,
                })
            }
        };

        match maybe_follower {
            Err(mut rx) => loop {
                if let Some(result) = rx.borrow().clone() {
                    return result.map(|m| m.handle).map_err(StorageError::Http);
                }
                if rx.changed().await.is_err() {
                    if let Some(hit) = self.get_memory(&mem_key) {
                        return Ok(hit.handle);
                    }
                    if let Some(hit) = self.get_cached_sized_handle(key, &mem_key, max_dim).await? {
                        return Ok(hit);
                    }
                    return Err(StorageError::Cancelled(
                        "in-flight sized media leader dropped".to_string(),
                    ));
                }
            },
            Ok(guard) => {
                if let Some(hit) = self.get_memory(&mem_key) {
                    guard.finish(Ok(hit.clone()));
                    return Ok(hit.handle);
                }
                if let Some(hit) = self.get_cached_sized_media(key, &mem_key, max_dim).await? {
                    guard.finish(Ok(hit.clone()));
                    return Ok(hit.handle);
                }

                match self
                    .download_and_store_handle_only(key, &mem_key, url, http_client, max_dim)
                    .await
                {
                    Ok(media) => {
                        guard.finish(Ok(media.clone()));
                        Ok(media.handle)
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        guard.finish(Err(msg));
                        Err(err)
                    }
                }
            }
        }
    }

    async fn get_cached_sized_handle(
        &self,
        disk_key: &str,
        mem_key: &str,
        max_dim: u32,
    ) -> StorageResult<Option<ImageHandle>> {
        Ok(self
            .get_cached_sized_media(disk_key, mem_key, max_dim)
            .await?
            .map(|m| m.handle))
    }

    async fn get_cached_sized_media(
        &self,
        disk_key: &str,
        mem_key: &str,
        max_dim: u32,
    ) -> StorageResult<Option<CachedMedia>> {
        if let Some(hit) = self.get_memory(mem_key) {
            return Ok(Some(hit));
        }
        let path = self.disk_path_for_key(disk_key);
        let bytes = match tokio::fs::read(&path).await {
            Ok(b) => b,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let disk_len = bytes.len() as u64;
        let decoded = tokio::task::spawn_blocking(move || {
            CachedMedia::try_from_image_bytes_handle_only(&bytes, max_dim)
        })
        .await
        .map_err(|err| StorageError::Cancelled(err.to_string()))?;

        let media = match decoded {
            Ok(m) => m,
            Err(err) => {
                warn!(
                    key = disk_key,
                    path = %path.display(),
                    error = %err,
                    "Purging corrupt or non-image file from media disk cache"
                );
                let _ = tokio::fs::remove_file(&path).await;
                self.subtract_approx_disk_bytes(disk_len);
                return Ok(None);
            }
        };

        let touch_path = path.clone();
        let _ = tokio::task::spawn_blocking(move || touch_file_mtime(&touch_path)).await;
        self.insert_memory(mem_key, media.clone());
        Ok(Some(media))
    }

    async fn persist_raw_to_disk(&self, disk_key: &str, raw_bytes: &[u8]) -> StorageResult<()> {
        let path = self.disk_path_for_key(disk_key);
        let old_size = tokio::fs::metadata(&path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        let new_size = raw_bytes.len() as u64;

        self.write_file_atomic(&path, raw_bytes).await?;

        if !self.inner.disk_bytes_initialized.load(Ordering::Relaxed) {
            let _ = self.evict_disk_if_needed().await;
        } else {
            let updated = if new_size >= old_size {
                self.inner
                    .approx_disk_bytes
                    .fetch_add(new_size - old_size, Ordering::Relaxed)
                    .saturating_add(new_size - old_size)
            } else {
                let diff = old_size - new_size;
                self.subtract_approx_disk_bytes(diff)
            };
            if updated > self.inner.config.max_disk_bytes {
                let _ = self.evict_disk_if_needed().await;
            }
        }
        Ok(())
    }

    async fn download_raw_image_bytes(
        &self,
        key: &str,
        url: &str,
        client: &reqwest::Client,
    ) -> StorageResult<(Vec<u8>, Option<String>)> {
        let response = client
            .get(url)
            .header(reqwest::header::REFERER, referer_for_media_url(url))
            .header(reqwest::header::ACCEPT, MEDIA_ACCEPT_HEADER)
            .send()
            .await?
            .error_for_status()?;

        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);

        if let Err(reason) = validate_image_content_type(content_type.as_deref()) {
            warn!(
                key = key,
                url = url,
                content_type = ?content_type,
                reason = %reason,
                "Rejected non-image HTTP Content-Type for media asset"
            );
            return Err(StorageError::Http(format!("{reason} ({url})")));
        }

        let max_bytes = self.inner.config.max_item_bytes;

        if let Some(content_len) = response.content_length() {
            if content_len > max_bytes as u64 {
                return Err(StorageError::SizeLimitExceeded {
                    actual: usize::try_from(content_len).unwrap_or(usize::MAX),
                    max: max_bytes,
                });
            }
        }

        let initial_cap = response
            .content_length()
            .and_then(|n| usize::try_from(n).ok())
            .map(|n| n.min(max_bytes).min(1024 * 1024))
            .unwrap_or(16 * 1024);

        let mut buf = Vec::with_capacity(initial_cap);
        let mut response = response;
        while let Some(chunk) = response.chunk().await? {
            if buf.len().saturating_add(chunk.len()) > max_bytes {
                return Err(StorageError::SizeLimitExceeded {
                    actual: buf.len().saturating_add(chunk.len()),
                    max: max_bytes,
                });
            }
            buf.extend_from_slice(&chunk);
        }

        if let Err(reason) = validate_image_payload(&buf, content_type.as_deref()) {
            warn!(
                key = key,
                url = url,
                bytes = buf.len(),
                content_type = ?content_type,
                reason = %reason,
                "Rejected invalid or non-image media response body"
            );
            return Err(StorageError::Http(format!("{reason} ({url})")));
        }

        Ok((buf, content_type))
    }

    async fn download_and_store_handle_only(
        &self,
        disk_key: &str,
        mem_key: &str,
        url: &str,
        client: &reqwest::Client,
        max_dim: u32,
    ) -> StorageResult<CachedMedia> {
        let _permit = self
            .inner
            .semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| StorageError::Cancelled("download semaphore closed".to_string()))?;

        let (buf, content_type) = self.download_raw_image_bytes(disk_key, url, client).await?;
        let raw_len = buf.len();

        let decoded = tokio::task::spawn_blocking(move || {
            let media = CachedMedia::try_from_image_bytes_handle_only(&buf, max_dim)?;
            Ok::<(Vec<u8>, CachedMedia), String>((buf, media))
        })
        .await
        .map_err(|err| StorageError::Cancelled(err.to_string()))?;

        let (raw_bytes, media) = match decoded {
            Ok(pair) => pair,
            Err(reason) => {
                warn!(
                    key = disk_key,
                    url = url,
                    content_type = ?content_type,
                    reason = %reason,
                    "Failed to decode downloaded media asset; refusing to cache corrupt payload"
                );
                return Err(StorageError::Http(format!("{reason} ({url})")));
            }
        };

        self.persist_raw_to_disk(disk_key, &raw_bytes).await?;
        drop(raw_bytes);
        self.insert_memory(mem_key, media.clone());

        debug!(
            key = disk_key,
            mem_key = mem_key,
            raw_bytes = raw_len,
            dimensions = ?media.dimensions(),
            "Decoded handle-only media asset and persisted original to disk"
        );
        Ok(media)
    }

    /// Remove a single entry from both memory and disk cache.
    pub async fn remove(&self, key: &str) -> StorageResult<bool> {
        let mut removed = false;
        if let Ok(mut mem) = self.inner.memory.lock() {
            removed |= mem.remove(key);
        }
        let path = self.disk_path_for_key(key);
        match tokio::fs::metadata(&path).await {
            Ok(meta) => {
                let len = meta.len();
                match tokio::fs::remove_file(&path).await {
                    Ok(()) => {
                        removed = true;
                        let cur = self.inner.approx_disk_bytes.load(Ordering::Relaxed);
                        self.inner
                            .approx_disk_bytes
                            .store(cur.saturating_sub(len), Ordering::Relaxed);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => return Err(err.into()),
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        Ok(removed)
    }

    /// Clear all cached media entries from memory and disk.
    pub async fn clear(&self) -> StorageResult<()> {
        if let Ok(mut mem) = self.inner.memory.lock() {
            mem.clear();
        }
        let _guard = self.inner.evict_lock.lock().await;
        let dir = self.inner.config.cache_dir.clone();
        tokio::task::spawn_blocking(move || -> StorageResult<()> {
            if !dir.exists() {
                return Ok(());
            }
            for entry in std::fs::read_dir(&dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.is_file() {
                    let _ = std::fs::remove_file(path);
                }
            }
            Ok(())
        })
        .await
        .map_err(|err| StorageError::Cancelled(err.to_string()))??;

        self.inner.approx_disk_bytes.store(0, Ordering::Relaxed);
        self.inner
            .disk_bytes_initialized
            .store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Scan `cache_dir` and evict the oldest files (by `mtime`) until disk usage is `<= max_disk_bytes`.
    pub async fn evict_disk_if_needed(&self) -> StorageResult<EvictionReport> {
        let _guard = self.inner.evict_lock.lock().await;
        let dir = self.inner.config.cache_dir.clone();
        let max_bytes = self.inner.config.max_disk_bytes;

        let report = tokio::task::spawn_blocking(move || evict_disk_dir_sync(&dir, max_bytes))
            .await
            .map_err(|err| StorageError::Cancelled(err.to_string()))??;

        self.inner
            .approx_disk_bytes
            .store(report.remaining_bytes, Ordering::Relaxed);
        self.inner
            .disk_bytes_initialized
            .store(true, Ordering::Relaxed);
        Ok(report)
    }

    /// Synchronous version of disk eviction (handy for startup/shutdown maintenance or tests).
    pub fn evict_disk_sync(&self) -> StorageResult<EvictionReport> {
        let report =
            evict_disk_dir_sync(&self.inner.config.cache_dir, self.inner.config.max_disk_bytes)?;
        self.inner
            .approx_disk_bytes
            .store(report.remaining_bytes, Ordering::Relaxed);
        self.inner
            .disk_bytes_initialized
            .store(true, Ordering::Relaxed);
        Ok(report)
    }

    fn insert_memory(&self, key: &str, media: CachedMedia) {
        if let Ok(mut mem) = self.inner.memory.lock() {
            mem.insert(key.to_string(), media);
        }
    }

    async fn download_and_store(
        &self,
        key: &str,
        url: &str,
        client: &reqwest::Client,
    ) -> StorageResult<CachedMedia> {
        let _permit = self
            .inner
            .semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| StorageError::Cancelled("download semaphore closed".to_string()))?;

        let (buf, content_type) = self.download_raw_image_bytes(key, url, client).await?;

        let decoded = tokio::task::spawn_blocking(move || CachedMedia::try_from_image_bytes(buf))
            .await
            .map_err(|err| StorageError::Cancelled(err.to_string()))?;

        let media = match decoded {
            Ok(m) => m,
            Err(reason) => {
                warn!(
                    key = key,
                    url = url,
                    content_type = ?content_type,
                    reason = %reason,
                    "Failed to decode downloaded media asset; refusing to cache corrupt payload"
                );
                return Err(StorageError::Http(format!("{reason} ({url})")));
            }
        };

        debug!(
            key = key,
            bytes = media.len(),
            dimensions = ?media.dimensions(),
            "Decoded and cached downloaded media asset"
        );
        self.store_decoded_media(key, media).await
    }

    async fn write_file_atomic(&self, final_path: &Path, bytes: &[u8]) -> StorageResult<()> {
        if let Some(parent) = final_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let seq = self.inner.tmp_seq.fetch_add(1, Ordering::Relaxed);
        let file_name = final_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("media");
        let tmp_path = self
            .inner
            .config
            .cache_dir
            .join(format!("{file_name}.tmp.{}.{seq}", std::process::id()));

        if let Err(err) = tokio::fs::write(&tmp_path, bytes).await {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(err.into());
        }

        match tokio::fs::rename(&tmp_path, final_path).await {
            Ok(()) => Ok(()),
            Err(err) => {
                // On Windows, replacing an existing file can transiently fail if another reader
                // holds a handle; retry once after removing target, or accept existing file.
                let _ = tokio::fs::remove_file(final_path).await;
                if let Err(retry_err) = tokio::fs::rename(&tmp_path, final_path).await {
                    let _ = tokio::fs::remove_file(&tmp_path).await;
                    if final_path.is_file() {
                        warn!(
                            path = %final_path.display(),
                            error = %retry_err,
                            "Concurrent rename race on media cache file; keeping existing copy"
                        );
                        return Ok(());
                    }
                    return Err(err.into());
                }
                Ok(())
            }
        }
    }
}

/// Choose the browser `Referer` header for Chatwork/KDDI media downloads.
pub fn referer_for_media_url(url: &str) -> &'static str {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("https://kcw.kddi.ne.jp/") || lower == "https://kcw.kddi.ne.jp" {
        "https://kcw.kddi.ne.jp/"
    } else if lower.starts_with("https://kcw.kddi.com/") || lower == "https://kcw.kddi.com" {
        "https://kcw.kddi.com/"
    } else {
        DEFAULT_REFERER_HEADER
    }
}

/// Reject obviously non-image HTTP `Content-Type` headers (HTML, JSON, XML, text, JS, CSS).
/// Allows `image/*`, `application/octet-stream`, `binary/octet-stream`, or omitted header.
pub fn validate_image_content_type(content_type: Option<&str>) -> Result<(), String> {
    let Some(raw) = content_type else {
        return Ok(());
    };
    let mime = raw
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if mime.is_empty() {
        return Ok(());
    }
    if mime.starts_with("text/")
        || mime.contains("html")
        || mime.contains("json")
        || mime.contains("javascript")
        || mime.contains("ecmascript")
        || mime == "application/xml"
        || mime == "application/xhtml+xml"
        || mime == "image/svg+xml"
    {
        return Err(format!("rejected non-raster image Content-Type '{mime}'"));
    }
    Ok(())
}

/// Validate that a payload is non-empty and does not look like an HTML/XML/JSON error page.
pub fn validate_image_payload(bytes: &[u8], content_type: Option<&str>) -> Result<(), String> {
    validate_image_content_type(content_type)?;
    if bytes.is_empty() {
        return Err("empty media payload".to_string());
    }
    let trimmed = strip_bom_and_leading_ws(bytes);
    if trimmed.is_empty() {
        return Err("blank whitespace-only media payload".to_string());
    }
    match trimmed[0] {
        b'<' => Err("rejected HTML/XML payload starting with '<'".to_string()),
        b'{' | b'[' => Err("rejected JSON payload starting with '{' or '['".to_string()),
        _ => Ok(()),
    }
}

fn strip_bom_and_leading_ws(bytes: &[u8]) -> &[u8] {
    let without_bom = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let first_non_ws = without_bom
        .iter()
        .position(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .unwrap_or(without_bom.len());
    &without_bom[first_non_ws..]
}

fn sized_memory_key(key: &str, max_dim: u32) -> String {
    format!("{key}@d{}", max_dim.max(1))
}

/// Decode encoded raster image bytes (PNG, JPEG, WebP, GIF, BMP, ICO) via `image::load_from_memory`,
/// downscaling images exceeding `max_dim` on their longest side, and build an
/// `iced::widget::image::Handle::from_rgba`.
pub fn decode_image_to_rgba_handle_with_max_dim(
    bytes: &[u8],
    max_dim: u32,
) -> Result<(ImageHandle, u32, u32), String> {
    validate_image_payload(bytes, None)?;

    let max_dim = max_dim.max(1);
    let mut img = image::load_from_memory(bytes)
        .map_err(|err| format!("image decode failed: {err}"))?;

    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err("decoded image has zero dimension".to_string());
    }

    if w > max_dim || h > max_dim {
        img = img.resize(max_dim, max_dim, image::imageops::FilterType::CatmullRom);
    }

    let rgba = img.to_rgba8();
    let (rw, rh) = rgba.dimensions();
    if rw == 0 || rh == 0 {
        return Err("resized image has zero dimension".to_string());
    }

    let handle = ImageHandle::from_rgba(rw, rh, rgba.into_raw());
    Ok((handle, rw, rh))
}

/// Decode encoded raster image bytes (PNG, JPEG, WebP, GIF, BMP, ICO) via `image::load_from_memory`,
/// downscaling images exceeding [`MAX_DECODED_IMAGE_DIMENSION`] on their longest side, and build
/// an `iced::widget::image::Handle::from_rgba`.
pub fn decode_image_to_rgba_handle(bytes: &[u8]) -> Result<(ImageHandle, u32, u32), String> {
    decode_image_to_rgba_handle_with_max_dim(bytes, MAX_DECODED_IMAGE_DIMENSION)
}

fn touch_file_mtime(path: &Path) -> std::io::Result<()> {
    let file = OpenOptions::new().write(true).open(path)?;
    file.set_modified(SystemTime::now())
}

fn evict_disk_dir_sync(dir: &Path, max_disk_bytes: u64) -> StorageResult<EvictionReport> {
    if !dir.exists() {
        return Ok(EvictionReport::default());
    }

    let now = SystemTime::now();
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total_bytes: u64 = 0;

    for entry in std::fs::read_dir(dir)? {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        let meta = match entry.metadata() {
            Ok(m) if m.is_file() => m,
            _ => continue,
        };
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);

        // Clean up orphaned temporary files left behind by interrupted writes.
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.contains(".tmp.") {
                if now.duration_since(mtime).unwrap_or_default() >= ORPHAN_TMP_AGE {
                    let _ = std::fs::remove_file(&path);
                }
                continue;
            }
        }

        let size = meta.len();
        total_bytes = total_bytes.saturating_add(size);
        files.push((path, size, mtime));
    }

    if total_bytes <= max_disk_bytes {
        return Ok(EvictionReport {
            removed_files: 0,
            freed_bytes: 0,
            remaining_bytes: total_bytes,
        });
    }

    // Oldest modification time first; tie-break deterministically by path.
    files.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));

    let mut removed_files = 0usize;
    let mut freed_bytes = 0u64;

    for (path, size, _) in files {
        if total_bytes <= max_disk_bytes {
            break;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => {
                total_bytes = total_bytes.saturating_sub(size);
                freed_bytes = freed_bytes.saturating_add(size);
                removed_files += 1;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                total_bytes = total_bytes.saturating_sub(size);
            }
            Err(err) => {
                warn!(path = %path.display(), error = %err, "Failed to evict cached media file");
            }
        }
    }

    Ok(EvictionReport {
        removed_files,
        freed_bytes,
        remaining_bytes: total_bytes,
    })
}

/// Produce a deterministic, path-safe filename `<sha256_hex>.<safe_ext>` for any URL or cache key.
pub fn safe_cache_filename(key: &str) -> String {
    let digest = sha256_hex(key.as_bytes());
    let ext = extract_safe_extension(key).unwrap_or("bin");
    format!("{digest}.{ext}")
}

fn extract_safe_extension(key: &str) -> Option<&'static str> {
    let without_fragment = key.split('#').next().unwrap_or(key);
    let without_query = without_fragment.split('?').next().unwrap_or(without_fragment);
    let last_segment = without_query.rsplit(['/', '\\']).next()?;
    let (_, raw_ext) = last_segment.rsplit_once('.')?;
    match raw_ext.to_ascii_lowercase().as_str() {
        "png" => Some("png"),
        "jpg" => Some("jpg"),
        "jpeg" => Some("jpeg"),
        "gif" => Some("gif"),
        "webp" => Some("webp"),
        "bmp" => Some("bmp"),
        "ico" => Some("ico"),
        "svg" => Some("svg"),
        _ => None,
    }
}

/// Pure-Rust FIPS 180-4 SHA-256 hex digest (deterministic across platforms and Rust versions).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in padded.chunks_exact(64) {
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;

    static MEDIA_TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_cache_dir(label: &str) -> PathBuf {
        let n = MEDIA_TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "thk_chat_media_cache_{label}_{}_{}",
            std::process::id(),
            n
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp media dir");
        dir
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn safe_cache_filename_sanitizes_urls_and_paths() {
        let f1 = safe_cache_filename("https://appdata.chatwork.com/avatar/123.PNG?v=2#frag");
        assert!(f1.ends_with(".png"));
        assert_eq!(f1.len(), 64 + 4);
        assert!(!f1.contains('/'));
        assert!(!f1.contains('\\'));
        assert!(!f1.contains(".."));

        let f2 = safe_cache_filename("../../etc/passwd.exe?x=1");
        assert!(f2.ends_with(".bin"));
        assert_eq!(f2.len(), 64 + 4);
        assert_eq!(f2, safe_cache_filename("../../etc/passwd.exe?x=1"));
    }

    #[test]
    fn memory_lru_evicts_least_recently_used_entry() {
        let mut lru = MemoryLru::new(10, 3);
        lru.insert("a".into(), CachedMedia::from_bytes(vec![1; 4]));
        lru.insert("b".into(), CachedMedia::from_bytes(vec![2; 4]));
        // Touch "a" so "b" becomes least recently used.
        assert!(lru.get("a").is_some());
        lru.insert("c".into(), CachedMedia::from_bytes(vec![3; 4]));

        // Total would be 12 > 10, so "b" must be evicted while "a" and "c" stay.
        assert!(lru.get("b").is_none());
        assert!(lru.get("a").is_some());
        assert!(lru.get("c").is_some());
        assert_eq!(lru.total_bytes, 8);
    }

    #[tokio::test]
    async fn disk_eviction_removes_oldest_mtime_files_first() {
        let dir = temp_cache_dir("evict");
        let cfg = MediaCacheConfig {
            cache_dir: dir.clone(),
            max_disk_bytes: 100,
            max_memory_bytes: 1024,
            max_memory_entries: 16,
            max_concurrent_downloads: 4,
            max_item_bytes: 1024,
        };
        let cache = MediaCache::with_config(cfg).unwrap();

        // Write 3 files directly with controlled mtimes so ordering is deterministic.
        let p_old = cache.disk_path_for_key("https://example.test/old.png");
        let p_mid = cache.disk_path_for_key("https://example.test/mid.png");
        let p_new = cache.disk_path_for_key("https://example.test/new.png");

        std::fs::write(&p_old, vec![1u8; 45]).unwrap();
        std::fs::write(&p_mid, vec![2u8; 45]).unwrap();
        std::fs::write(&p_new, vec![3u8; 45]).unwrap();

        let now = SystemTime::now();
        OpenOptions::new()
            .write(true)
            .open(&p_old)
            .unwrap()
            .set_modified(now - Duration::from_secs(300))
            .unwrap();
        OpenOptions::new()
            .write(true)
            .open(&p_mid)
            .unwrap()
            .set_modified(now - Duration::from_secs(120))
            .unwrap();
        OpenOptions::new()
            .write(true)
            .open(&p_new)
            .unwrap()
            .set_modified(now)
            .unwrap();

        let report = cache.evict_disk_if_needed().await.unwrap();
        assert_eq!(report.removed_files, 1);
        assert_eq!(report.freed_bytes, 45);
        assert_eq!(report.remaining_bytes, 90);
        assert!(!p_old.exists(), "oldest file should be evicted");
        assert!(p_mid.exists(), "middle file should remain");
        assert!(p_new.exists(), "newest file should remain");

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn encode_test_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(width, height, image::Rgba(rgba));
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .expect("encode test PNG");
        cursor.into_inner()
    }

    fn encode_test_jpeg(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(width, height, image::Rgb(rgb));
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut cursor, image::ImageFormat::Jpeg)
            .expect("encode test JPEG");
        cursor.into_inner()
    }

    #[test]
    fn referer_header_matches_chatwork_and_kddi_hosts() {
        assert_eq!(
            referer_for_media_url("https://appdata.chatwork.com/avatar/123.rsz.png"),
            "https://www.chatwork.com/"
        );
        assert_eq!(
            referer_for_media_url("https://www.chatwork.com/gateway/download_file.php?file_id=1"),
            "https://www.chatwork.com/"
        );
        assert_eq!(
            referer_for_media_url("https://kcw.kddi.ne.jp/gateway/download_file.php?file_id=1"),
            "https://kcw.kddi.ne.jp/"
        );
        assert_eq!(
            referer_for_media_url("https://kcw.kddi.com/gateway/download_file.php?file_id=1"),
            "https://kcw.kddi.com/"
        );
    }

    #[test]
    fn decodes_valid_png_and_jpeg_to_rgba_handle_and_downscales_large_images() {
        let png = encode_test_png(16, 12, [10, 120, 220, 255]);
        let media_png = CachedMedia::try_from_image_bytes(png).expect("decode PNG");
        assert_eq!(media_png.dimensions(), Some((16, 12)));
        match &media_png.handle {
            ImageHandle::Rgba {
                width,
                height,
                pixels,
                ..
            } => {
                assert_eq!((*width, *height), (16, 12));
                assert_eq!(pixels.len(), 16 * 12 * 4);
                assert_eq!(&pixels[0..4], &[10, 120, 220, 255]);
            }
            other => panic!("expected Handle::Rgba for PNG, got {:?}", other.id()),
        }

        let jpeg = encode_test_jpeg(24, 18, [200, 50, 30]);
        let media_jpg = CachedMedia::try_from_image_bytes(jpeg).expect("decode JPEG");
        assert_eq!(media_jpg.dimensions(), Some((24, 18)));
        match &media_jpg.handle {
            ImageHandle::Rgba {
                width,
                height,
                pixels,
                ..
            } => {
                assert_eq!((*width, *height), (24, 18));
                assert_eq!(pixels.len(), 24 * 18 * 4);
            }
            other => panic!("expected Handle::Rgba for JPEG, got {:?}", other.id()),
        }

        // Giant image > 1600px on longest side is proportionally downscaled.
        let giant_png = encode_test_png(2000, 1000, [40, 80, 160, 255]);
        let media_giant = CachedMedia::try_from_image_bytes(giant_png).expect("decode giant PNG");
        assert_eq!(media_giant.dimensions(), Some((1600, 800)));
    }

    #[tokio::test]
    async fn rejects_html_json_text_and_empty_responses_without_caching() {
        let dir = temp_cache_dir("reject_html");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test server");
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let srv_stop = Arc::clone(&stop);

        listener.set_nonblocking(true).unwrap();
        let server_thread = std::thread::spawn(move || {
            while !srv_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                        std::thread::spawn(move || {
                            let mut req_buf = Vec::with_capacity(512);
                            let mut chunk = [0u8; 512];
                            while req_buf.len() < 4096 {
                                match stream.read(&mut chunk) {
                                    Ok(0) => break,
                                    Ok(n) => {
                                        req_buf.extend_from_slice(&chunk[..n]);
                                        if req_buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                            break;
                                        }
                                    }
                                    Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => {
                                        continue
                                    }
                                    Err(_) => break,
                                }
                            }
                            let req_str = String::from_utf8_lossy(&req_buf);
                            let path = req_str
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");

                            let (content_type, body): (&str, Vec<u8>) = match path {
                                "/login.png" => (
                                    "text/html; charset=utf-8",
                                    b"<!DOCTYPE html><html><body>Login</body></html>".to_vec(),
                                ),
                                "/disguised_html.png" => (
                                    "image/png",
                                    b"  \n<html><body>Error 403</body></html>".to_vec(),
                                ),
                                "/json_err.png" => (
                                    "application/json",
                                    br#"{"status":{"success":false,"message":"expired"}}"#.to_vec(),
                                ),
                                "/disguised_json.jpg" => (
                                    "image/jpeg",
                                    br#"{"error":"unauthorized"}"#.to_vec(),
                                ),
                                "/empty.png" => ("image/png", Vec::new()),
                                "/garbage.png" => ("image/png", b"NOT_AN_IMAGE_PAYLOAD".to_vec()),
                                _ => ("image/png", encode_test_png(4, 4, [1, 2, 3, 255])),
                            };

                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(&body);
                            let _ = stream.flush();
                            let _ = stream.shutdown(std::net::Shutdown::Write);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let cache = MediaCache::open_in_dir(&dir).unwrap();
        for bad_path in [
            "/login.png",
            "/disguised_html.png",
            "/json_err.png",
            "/disguised_json.jpg",
            "/empty.png",
            "/garbage.png",
        ] {
            let url = format!("http://{addr}{bad_path}");
            let err = cache.get_or_fetch(&url).await.unwrap_err();
            assert!(
                matches!(err, StorageError::Http(_)),
                "expected Http rejection for {bad_path}, got {err:?}"
            );
            assert!(
                !cache.has_on_disk(&url),
                "corrupt/error response for {bad_path} must NEVER be cached to disk"
            );
            assert!(cache.get_memory(&url).is_none());
        }

        // Direct put_bytes must also reject HTML/JSON/empty payloads.
        assert!(cache
            .put_bytes("k_html", b"<html>nope</html>".to_vec())
            .await
            .is_err());
        assert!(cache
            .put_bytes("k_json", br#"{"ok":false}"#.to_vec())
            .await
            .is_err());
        assert!(cache.put_bytes("k_empty", Vec::new()).await.is_err());

        stop.store(true, Ordering::Relaxed);
        let _ = server_thread.join();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn purges_corrupt_disk_cache_file_on_read() {
        let dir = temp_cache_dir("purge_corrupt");
        let cache = MediaCache::open_in_dir(&dir).unwrap();

        let key_async = "https://appdata.chatwork.com/avatar/corrupt_async.png";
        let path_async = cache.disk_path_for_key(key_async);
        std::fs::write(&path_async, b"<!DOCTYPE html><html>Login</html>").unwrap();
        assert!(path_async.is_file());

        let loaded = cache.get_cached(key_async).await.unwrap();
        assert!(loaded.is_none(), "corrupt HTML file must not return a hit");
        assert!(
            !path_async.exists(),
            "corrupt HTML file must be purged from disk on async read"
        );

        let key_sync = "https://appdata.chatwork.com/avatar/corrupt_sync.jpg";
        let path_sync = cache.disk_path_for_key(key_sync);
        std::fs::write(&path_sync, b"broken binary junk").unwrap();
        assert!(path_sync.is_file());

        let loaded_sync = cache.get_disk_sync(key_sync).unwrap();
        assert!(loaded_sync.is_none());
        assert!(
            !path_sync.exists(),
            "corrupt file must be purged from disk on sync read"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn bounded_concurrency_singleflight_and_disk_cache_hit() {
        let dir = temp_cache_dir("http");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test server");
        let addr = listener.local_addr().unwrap();

        let active = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let total_hits = Arc::new(AtomicUsize::new(0));
        let saw_headers_ok = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));

        let srv_active = Arc::clone(&active);
        let srv_max = Arc::clone(&max_seen);
        let srv_hits = Arc::clone(&total_hits);
        let srv_headers_ok = Arc::clone(&saw_headers_ok);
        let srv_stop = Arc::clone(&stop);

        listener.set_nonblocking(true).unwrap();
        let server_thread = std::thread::spawn(move || {
            while !srv_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                        let a = Arc::clone(&srv_active);
                        let m = Arc::clone(&srv_max);
                        let h = Arc::clone(&srv_hits);
                        let hdr_ok = Arc::clone(&srv_headers_ok);
                        std::thread::spawn(move || {
                            let cur = a.fetch_add(1, Ordering::SeqCst) + 1;
                            m.fetch_max(cur, Ordering::SeqCst);
                            h.fetch_add(1, Ordering::SeqCst);

                            let mut req_buf = Vec::with_capacity(512);
                            let mut chunk = [0u8; 512];
                            while req_buf.len() < 4096 {
                                match stream.read(&mut chunk) {
                                    Ok(0) => break,
                                    Ok(n) => {
                                        req_buf.extend_from_slice(&chunk[..n]);
                                        if req_buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                            break;
                                        }
                                    }
                                    Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                                    Err(_) => break,
                                }
                            }
                            let req_str = String::from_utf8_lossy(&req_buf);
                            let lower_req = req_str.to_ascii_lowercase();
                            if !lower_req.contains("referer: https://www.chatwork.com/")
                                || !lower_req.contains("accept: image/avif,image/webp")
                            {
                                hdr_ok.store(false, Ordering::SeqCst);
                            }

                            let path = req_str
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");

                            std::thread::sleep(Duration::from_millis(60));

                            let body = if path == "/huge.png" {
                                vec![0xAAu8; 4096]
                            } else {
                                let seed = path.bytes().fold(17u8, |acc, b| acc.wrapping_add(b));
                                encode_test_png(4, 4, [seed, seed.wrapping_mul(3), 200, 255])
                            };
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(&body);
                            let _ = stream.flush();
                            let _ = stream.shutdown(std::net::Shutdown::Write);

                            a.fetch_sub(1, Ordering::SeqCst);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let cfg = MediaCacheConfig {
            cache_dir: dir.clone(),
            max_disk_bytes: 1024 * 1024,
            max_memory_bytes: 1024 * 1024,
            max_memory_entries: 64,
            max_concurrent_downloads: 3,
            max_item_bytes: 2048,
        };
        let cache = MediaCache::with_config(cfg).unwrap();

        // 1) Fire 9 distinct URLs concurrently -> peak concurrency must stay <= 3.
        let mut distinct_tasks = Vec::new();
        for i in 0..9 {
            let c = cache.clone();
            let url = format!("http://{addr}/avatar_{i}.png");
            distinct_tasks.push(tokio::spawn(async move {
                let media = c.get_or_fetch(&url).await.expect("download avatar");
                assert_eq!(media.dimensions(), Some((4, 4)));
            }));
        }
        for t in distinct_tasks {
            t.await.unwrap();
        }
        assert!(
            max_seen.load(Ordering::SeqCst) <= 3,
            "peak concurrency {} exceeded limit 3",
            max_seen.load(Ordering::SeqCst)
        );
        assert_eq!(total_hits.load(Ordering::SeqCst), 9);
        assert!(
            saw_headers_ok.load(Ordering::SeqCst),
            "expected browser Referer and Accept headers on all media downloads"
        );

        // 2) Fire 6 concurrent downloads for the SAME URL -> singleflight hits server once.
        let hits_before = total_hits.load(Ordering::SeqCst);
        let shared_url = format!("http://{addr}/shared_thumb.png");
        let mut dup_tasks = Vec::new();
        for _ in 0..6 {
            let c = cache.clone();
            let u = shared_url.clone();
            dup_tasks.push(tokio::spawn(async move { c.get_or_fetch(&u).await.unwrap() }));
        }
        for t in dup_tasks {
            let media = t.await.unwrap();
            assert_eq!(media.dimensions(), Some((4, 4)));
        }
        assert_eq!(
            total_hits.load(Ordering::SeqCst) - hits_before,
            1,
            "singleflight must coalesce duplicate concurrent URLs"
        );

        // 3) Repeated fetch hits cache without touching network.
        let hits_before_cached = total_hits.load(Ordering::SeqCst);
        let cached_handle = cache.get_or_fetch_handle(&shared_url).await.unwrap();
        assert_eq!(
            cache.get_memory_handle(&shared_url).unwrap().id(),
            cached_handle.id()
        );
        assert_eq!(total_hits.load(Ordering::SeqCst), hits_before_cached);

        // 4) Oversized payload is rejected.
        let huge_url = format!("http://{addr}/huge.png");
        let err = cache.get_or_fetch(&huge_url).await.unwrap_err();
        assert!(matches!(err, StorageError::SizeLimitExceeded { .. }));

        stop.store(true, Ordering::Relaxed);
        let _ = server_thread.join();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_config_uses_tightened_memory_and_concurrency_budgets() {
        let cfg = MediaCacheConfig::default();
        assert_eq!(cfg.max_memory_bytes, 12 * 1024 * 1024);
        assert_eq!(cfg.max_memory_entries, 192);
        assert_eq!(cfg.max_concurrent_downloads, 3);
        assert_eq!(cfg.max_item_bytes, 20 * 1024 * 1024);
        assert_eq!(cfg.max_disk_bytes, 120 * 1024 * 1024);
        assert_eq!(AVATAR_MAX_DECODED_DIMENSION, 128);
        assert_eq!(INLINE_THUMB_MAX_DECODED_DIMENSION, 720);
        assert_eq!(FILE_PREVIEW_MAX_DECODED_DIMENSION, 1280);
        assert_eq!(MAX_DECODED_IMAGE_DIMENSION, 1600);
    }

    #[test]
    fn decode_with_max_dim_and_handle_only_retains_zero_raw_bytes() {
        let png = encode_test_png(900, 450, [15, 110, 180, 255]);
        assert!(!png.is_empty());

        let (avatar_handle, aw, ah) =
            decode_image_to_rgba_handle_with_max_dim(&png, AVATAR_MAX_DECODED_DIMENSION)
                .expect("decode avatar dim");
        assert_eq!((aw, ah), (128, 64));
        match &avatar_handle {
            ImageHandle::Rgba {
                width,
                height,
                pixels,
                ..
            } => {
                assert_eq!((*width, *height), (128, 64));
                assert_eq!(pixels.len(), 128 * 64 * 4);
            }
            other => panic!("expected Handle::Rgba, got {:?}", other.id()),
        }

        let handle_only =
            CachedMedia::try_from_image_bytes_handle_only(&png, AVATAR_MAX_DECODED_DIMENSION)
                .expect("handle-only decode");
        assert_eq!(handle_only.len(), 0, "handle-only must retain 0 raw bytes");
        assert!(handle_only.is_empty());
        assert_eq!(handle_only.dimensions(), Some((128, 64)));
        assert_eq!(handle_only.memory_footprint_bytes(), 128 * 64 * 4);

        let (_, tw, th) =
            decode_image_to_rgba_handle_with_max_dim(&png, INLINE_THUMB_MAX_DECODED_DIMENSION)
                .expect("decode thumb dim");
        assert_eq!((tw, th), (720, 360));
    }

    #[tokio::test]
    async fn sized_fetch_singleflight_disk_reuse_and_trim_memory() {
        let dir = temp_cache_dir("sized_trim");
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test server");
        let addr = listener.local_addr().unwrap();

        let total_hits = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let srv_hits = Arc::clone(&total_hits);
        let srv_stop = Arc::clone(&stop);

        let big_png = Arc::new(encode_test_png(400, 200, [30, 160, 90, 255]));
        let srv_png = Arc::clone(&big_png);

        listener.set_nonblocking(true).unwrap();
        let server_thread = std::thread::spawn(move || {
            while !srv_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                        let h = Arc::clone(&srv_hits);
                        let body = Arc::clone(&srv_png);
                        std::thread::spawn(move || {
                            h.fetch_add(1, Ordering::SeqCst);
                            let mut req_buf = Vec::with_capacity(512);
                            let mut chunk = [0u8; 512];
                            while req_buf.len() < 4096 {
                                match stream.read(&mut chunk) {
                                    Ok(0) => break,
                                    Ok(n) => {
                                        req_buf.extend_from_slice(&chunk[..n]);
                                        if req_buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                            break;
                                        }
                                    }
                                    Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => {
                                        continue
                                    }
                                    Err(_) => break,
                                }
                            }
                            std::thread::sleep(Duration::from_millis(40));
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(&body);
                            let _ = stream.flush();
                            let _ = stream.shutdown(std::net::Shutdown::Write);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let cache = MediaCache::open_in_dir(&dir).unwrap();
        let url = format!("http://{addr}/group_photo.png");

        // 1) Concurrent sized avatar fetches coalesce via singleflight -> 1 HTTP hit.
        let mut tasks = Vec::new();
        for _ in 0..4 {
            let c = cache.clone();
            let u = url.clone();
            tasks.push(tokio::spawn(async move {
                c.get_or_fetch_handle_sized(&u, AVATAR_MAX_DECODED_DIMENSION)
                    .await
                    .expect("fetch sized avatar")
            }));
        }
        let mut handle_ids = Vec::new();
        for t in tasks {
            let h = t.await.unwrap();
            match &h {
                ImageHandle::Rgba { width, height, .. } => assert_eq!((*width, *height), (128, 64)),
                other => panic!("expected Rgba handle, got {:?}", other.id()),
            }
            handle_ids.push(h.id());
        }
        assert_eq!(total_hits.load(Ordering::SeqCst), 1);
        assert!(handle_ids.iter().all(|id| *id == handle_ids[0]));

        // Synchronous sized lookup hits RAM with exact handle-only RGBA footprint (0 raw bytes).
        let mem_avatar = cache
            .get_memory_handle_sized(&url, AVATAR_MAX_DECODED_DIMENSION)
            .expect("sized memory hit");
        assert_eq!(mem_avatar.id(), handle_ids[0]);
        assert!(cache.has_on_disk(&url));
        let stats_after_avatar = cache.stats();
        assert_eq!(stats_after_avatar.memory_entries, 1);
        assert_eq!(stats_after_avatar.memory_bytes, 128 * 64 * 4);

        // 2) Fetching a larger size (720px) reuses the original disk file -> 0 extra HTTP hits!
        let thumb_handle = cache
            .get_or_fetch_handle_sized(&url, INLINE_THUMB_MAX_DECODED_DIMENSION)
            .await
            .expect("fetch sized thumb from disk");
        assert_eq!(total_hits.load(Ordering::SeqCst), 1);
        match &thumb_handle {
            ImageHandle::Rgba { width, height, .. } => assert_eq!((*width, *height), (400, 200)),
            other => panic!("expected Rgba handle, got {:?}", other.id()),
        }
        assert_eq!(
            cache
                .get_memory_handle_sized(&url, INLINE_THUMB_MAX_DECODED_DIMENSION)
                .unwrap()
                .id(),
            thumb_handle.id()
        );

        // 3) trim_memory() clears RAM LRU while leaving the disk cache intact.
        cache.trim_memory();
        let stats_trimmed = cache.stats();
        assert_eq!(stats_trimmed.memory_entries, 0);
        assert_eq!(stats_trimmed.memory_bytes, 0);
        assert!(cache
            .get_memory_handle_sized(&url, AVATAR_MAX_DECODED_DIMENSION)
            .is_none());
        assert!(cache.has_on_disk(&url));

        // 4) Reloading after trim_memory() reads from disk with 0 extra HTTP hits.
        let reloaded = cache
            .get_or_fetch_handle_sized(&url, AVATAR_MAX_DECODED_DIMENSION)
            .await
            .expect("reload from disk after trim");
        assert_eq!(total_hits.load(Ordering::SeqCst), 1);
        match &reloaded {
            ImageHandle::Rgba { width, height, .. } => assert_eq!((*width, *height), (128, 64)),
            other => panic!("expected Rgba handle, got {:?}", other.id()),
        }

        stop.store(true, Ordering::Relaxed);
        let _ = server_thread.join();
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn encode_transparent_icon_png(size: u32) -> Vec<u8> {
        let mut img = image::RgbaImage::from_pixel(size, size, image::Rgba([0, 0, 0, 0]));
        let margin = size / 4;
        let inner = size * 3 / 8;
        for y in 0..size {
            for x in 0..size {
                if x >= inner && x < size - inner && y >= inner && y < size - inner {
                    // Fully opaque center
                    img.put_pixel(x, y, image::Rgba([20, 140, 220, 255]));
                } else if x >= margin && x < size - margin && y >= margin && y < size - margin {
                    // Semi-transparent ring
                    img.put_pixel(x, y, image::Rgba([20, 140, 220, 128]));
                }
            }
        }
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .expect("encode transparent icon PNG");
        cursor.into_inner()
    }

    #[tokio::test]
    async fn group_icon_urls_cache_and_decode_cleanly_under_avatar_purpose() {
        let dir = temp_cache_dir("group_icons");

        // 1) Verify safe filename hashing, extensions, and Referer for real Chatwork /icon/ URLs.
        let icon_urls = [
            ("https://appdata.chatwork.com/icon/ico_group.png", ".png"),
            ("https://appdata.chatwork.com/icon/ico_study.png", ".png"),
            ("https://appdata.chatwork.com/icon/ico_heart.png", ".png"),
            ("https://appdata.chatwork.com/icon/ico_beer.png", ".png"),
            (
                "https://appdata.chatwork.com/icon/RAXj5eWEMr.rsz.jpg",
                ".jpg",
            ),
        ];
        for (url, expected_ext) in icon_urls {
            let fname = safe_cache_filename(url);
            assert!(
                fname.ends_with(expected_ext),
                "expected {fname} to end with {expected_ext}"
            );
            assert_eq!(referer_for_media_url(url), "https://www.chatwork.com/");
        }
        assert_ne!(
            safe_cache_filename("https://appdata.chatwork.com/icon/ico_group.png"),
            safe_cache_filename("https://appdata.chatwork.com/avatar/ico_group.png"),
            "/icon/ and /avatar/ cache keys must never collide"
        );
        assert_ne!(
            safe_cache_filename("https://appdata.chatwork.com/icon/RAXj5eWEMr.rsz.jpg"),
            safe_cache_filename("https://appdata.chatwork.com/avatar/RAXj5eWEMr.rsz.jpg"),
        );

        // 2) Serve realistic /icon/*.png (with alpha transparency) and /icon/*.rsz.jpg over HTTP.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test server");
        let addr = listener.local_addr().unwrap();
        let total_hits = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let srv_hits = Arc::clone(&total_hits);
        let srv_stop = Arc::clone(&stop);

        let png_64 = Arc::new(encode_transparent_icon_png(64));
        let png_128 = Arc::new(encode_transparent_icon_png(128));
        let png_256 = Arc::new(encode_transparent_icon_png(256));
        let png_48 = Arc::new(encode_transparent_icon_png(48));
        let jpg_256 = Arc::new(encode_test_jpeg(256, 256, [45, 130, 190]));

        let p64 = Arc::clone(&png_64);
        let p128 = Arc::clone(&png_128);
        let p256 = Arc::clone(&png_256);
        let p48 = Arc::clone(&png_48);
        let j256 = Arc::clone(&jpg_256);

        listener.set_nonblocking(true).unwrap();
        let server_thread = std::thread::spawn(move || {
            while !srv_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                        let h = Arc::clone(&srv_hits);
                        let p64 = Arc::clone(&p64);
                        let p128 = Arc::clone(&p128);
                        let p256 = Arc::clone(&p256);
                        let p48 = Arc::clone(&p48);
                        let j256 = Arc::clone(&j256);
                        std::thread::spawn(move || {
                            h.fetch_add(1, Ordering::SeqCst);
                            let mut req_buf = Vec::with_capacity(512);
                            let mut chunk = [0u8; 512];
                            while req_buf.len() < 4096 {
                                match stream.read(&mut chunk) {
                                    Ok(0) => break,
                                    Ok(n) => {
                                        req_buf.extend_from_slice(&chunk[..n]);
                                        if req_buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                            break;
                                        }
                                    }
                                    Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => {
                                        continue
                                    }
                                    Err(_) => break,
                                }
                            }
                            let req_str = String::from_utf8_lossy(&req_buf);
                            let path = req_str
                                .lines()
                                .next()
                                .and_then(|l| l.split_whitespace().nth(1))
                                .unwrap_or("/");

                            let (content_type, body): (&str, &[u8]) = match path {
                                "/icon/ico_group.png" => ("image/png", p64.as_slice()),
                                "/icon/ico_study.png" => ("image/png", p128.as_slice()),
                                "/icon/ico_heart.png" => ("image/png", p256.as_slice()),
                                "/icon/ico_beer.png" => ("image/png", p48.as_slice()),
                                "/icon/RAXj5eWEMr.rsz.jpg" => ("image/jpeg", j256.as_slice()),
                                _ => ("text/plain", b"not found"),
                            };
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(body);
                            let _ = stream.flush();
                            let _ = stream.shutdown(std::net::Shutdown::Write);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let cache = MediaCache::open_in_dir(&dir).unwrap();
        let client = reqwest::Client::new();

        // 3) Verify 64x64 preset PNG is NOT clipped/upscaled and preserves exact alpha channels.
        let group_key = "https://appdata.chatwork.com/icon/ico_group.png";
        let group_handle = cache
            .get_or_fetch_handle_for_purpose_with_client(
                group_key,
                &format!("http://{addr}/icon/ico_group.png"),
                &client,
                MediaPurpose::Avatar,
            )
            .await
            .expect("decode ico_group.png");
        match &group_handle {
            ImageHandle::Rgba {
                width,
                height,
                pixels,
                ..
            } => {
                assert_eq!((*width, *height), (64, 64));
                assert_eq!(pixels.len(), 64 * 64 * 4);
                // Corner (0, 0) stays fully transparent
                assert_eq!(pixels[3], 0, "transparent corner alpha corrupted");
                // Semi-transparent ring at (20, 20) preserves exact alpha 128
                let ring_idx = (20 * 64 + 20) * 4;
                assert_eq!(pixels[ring_idx + 3], 128, "semi-transparent alpha corrupted");
                // Center (32, 32) stays fully opaque
                let center_idx = (32 * 64 + 32) * 4;
                assert_eq!(
                    &pixels[center_idx..center_idx + 4],
                    &[20, 140, 220, 255],
                    "opaque center pixel corrupted"
                );
            }
            other => panic!("expected Handle::Rgba, got {:?}", other.id()),
        }
        assert!(cache.has_on_disk(group_key));
        assert_eq!(
            cache
                .get_memory_handle_for_purpose(group_key, MediaPurpose::Avatar)
                .unwrap()
                .id(),
            group_handle.id()
        );

        // 4) Verify 128x128 & 48x48 preset PNGs decode without clipping or exceeding 128px.
        let study_handle = cache
            .get_or_fetch_handle_for_purpose_with_client(
                "https://appdata.chatwork.com/icon/ico_study.png",
                &format!("http://{addr}/icon/ico_study.png"),
                &client,
                MediaPurpose::Avatar,
            )
            .await
            .expect("decode ico_study.png");
        match &study_handle {
            ImageHandle::Rgba {
                width,
                height,
                pixels,
                ..
            } => {
                assert_eq!((*width, *height), (128, 128));
                assert_eq!(pixels[3], 0);
                let center_idx = (64 * 128 + 64) * 4;
                assert_eq!(pixels[center_idx + 3], 255);
            }
            other => panic!("expected Handle::Rgba, got {:?}", other.id()),
        }

        let beer_handle = cache
            .get_or_fetch_handle_for_purpose_with_client(
                "https://appdata.chatwork.com/icon/ico_beer.png",
                &format!("http://{addr}/icon/ico_beer.png"),
                &client,
                MediaPurpose::Avatar,
            )
            .await
            .expect("decode ico_beer.png");
        match &beer_handle {
            ImageHandle::Rgba {
                width,
                height,
                pixels,
                ..
            } => {
                assert_eq!((*width, *height), (48, 48));
                assert_eq!(pixels[3], 0);
                let center_idx = (24 * 48 + 24) * 4;
                assert_eq!(pixels[center_idx + 3], 255);
            }
            other => panic!("expected Handle::Rgba, got {:?}", other.id()),
        }

        // 5) Verify oversized 256x256 transparent PNG is capped at 128px without corrupting alpha.
        let heart_handle = cache
            .get_or_fetch_handle_for_purpose_with_client(
                "https://appdata.chatwork.com/icon/ico_heart.png",
                &format!("http://{addr}/icon/ico_heart.png"),
                &client,
                MediaPurpose::Avatar,
            )
            .await
            .expect("decode oversized ico_heart.png");
        match &heart_handle {
            ImageHandle::Rgba {
                width,
                height,
                pixels,
                ..
            } => {
                assert_eq!((*width, *height), (128, 128));
                assert!(*width <= AVATAR_MAX_DECODED_DIMENSION);
                assert!(*height <= AVATAR_MAX_DECODED_DIMENSION);
                assert_eq!(pixels[3], 0, "downscaled PNG corner alpha must stay 0");
                let center_idx = (64 * 128 + 64) * 4;
                assert_eq!(
                    pixels[center_idx + 3],
                    255,
                    "downscaled PNG center alpha must stay 255"
                );
            }
            other => panic!("expected Handle::Rgba, got {:?}", other.id()),
        }

        // 6) Verify custom /icon/RAXj5eWEMr.rsz.jpg caches & downscales cleanly <= 128px.
        let custom_key = "https://appdata.chatwork.com/icon/RAXj5eWEMr.rsz.jpg";
        let custom_handle = cache
            .get_or_fetch_handle_for_purpose_with_client(
                custom_key,
                &format!("http://{addr}/icon/RAXj5eWEMr.rsz.jpg"),
                &client,
                MediaPurpose::Avatar,
            )
            .await
            .expect("decode custom .rsz.jpg");
        match &custom_handle {
            ImageHandle::Rgba {
                width,
                height,
                pixels,
                ..
            } => {
                assert_eq!((*width, *height), (128, 128));
                assert_eq!(pixels.len(), 128 * 128 * 4);
                assert_eq!(pixels[3], 255);
            }
            other => panic!("expected Handle::Rgba, got {:?}", other.id()),
        }
        assert!(cache.has_on_disk(custom_key));
        assert_eq!(total_hits.load(Ordering::SeqCst), 5);

        // 7) Reloading from disk after trim_memory() incurs 0 extra HTTP requests and preserves alpha.
        cache.trim_memory();
        let reloaded = cache
            .get_or_fetch_handle_for_purpose_with_client(
                group_key,
                &format!("http://{addr}/icon/ico_group.png"),
                &client,
                MediaPurpose::Avatar,
            )
            .await
            .expect("reload ico_group.png from disk");
        assert_eq!(total_hits.load(Ordering::SeqCst), 5);
        match &reloaded {
            ImageHandle::Rgba {
                width,
                height,
                pixels,
                ..
            } => {
                assert_eq!((*width, *height), (64, 64));
                assert_eq!(pixels[3], 0);
            }
            other => panic!("expected Handle::Rgba, got {:?}", other.id()),
        }

        stop.store(true, Ordering::Relaxed);
        let _ = server_thread.join();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
