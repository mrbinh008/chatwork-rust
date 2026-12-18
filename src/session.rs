//! Encrypted session store for Chatwork authentication state.
//!
//! Stores cookies (including `HttpOnly`/`Secure` cookies), `_t` access token,
//! `my_id`, `base_url`, and `language` at `%APPDATA%\Chatwork\session.dat`
//! (or `$THK_CHAT_CONFIG_DIR/session.dat` when overridden).
//!
//! - **Windows**: encrypted via DPAPI (`CryptProtectData` / `CryptUnprotectData`),
//!   bound to the current Windows user account + application entropy.
//! - **macOS / Unix**: obfuscated with a user-scoped key + random nonce + integrity
//!   tag and written with strict `0600` file permissions (never plain-text in `config.json`).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const SESSION_FILE_NAME: &str = "session.dat";
const FILE_MAGIC: &[u8; 8] = b"THKSESS1";
const AI_KEYS_FILE_NAME: &str = "ai_keys.dat";
const AI_KEYS_MAGIC: &[u8; 8] = b"THKAIKY1";
const BACKEND_DPAPI: u8 = 1;
const BACKEND_UNIX_OBF: u8 = 2;

#[cfg(windows)]
const DPAPI_ENTROPY: &[u8] = b"THK-Chat-Session-DPAPI-v1";
#[cfg(windows)]
const AI_KEYS_DPAPI_ENTROPY: &[u8] = b"THK-Chat-AI-Keys-DPAPI-v1";

const SESSION_UNIX_SALT: &[u8] = b"THK-Chat-Unix-Session-Key-v1";
const AI_KEYS_UNIX_SALT: &[u8] = b"THK-Chat-Unix-AI-Keys-v1";

static TMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn default_language() -> String {
    "en".to_string()
}

/// A single captured browser cookie (including `HttpOnly` / `Secure` attributes).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoredCookie {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub http_only: bool,
    /// Optional Unix timestamp (seconds) when the cookie expires. `None` = session cookie.
    #[serde(default)]
    pub expires: Option<i64>,
}

impl StoredCookie {
    /// Format this cookie as a RFC 6265 `Set-Cookie` header string suitable for `reqwest::cookie::Jar`.
    pub fn to_set_cookie_header(&self) -> String {
        let name = self.name.trim();
        let mut out = format!("{name}={}", self.value);
        let is_host_prefix = name.starts_with("__Host-");
        if !is_host_prefix {
            if let Some(domain) = self.domain.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
                out.push_str("; Domain=");
                out.push_str(domain);
            }
        }
        let path = if is_host_prefix {
            "/"
        } else {
            self.path
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .unwrap_or("/")
        };
        out.push_str("; Path=");
        out.push_str(path);
        if self.secure || is_host_prefix {
            out.push_str("; Secure");
        }
        if self.http_only {
            out.push_str("; HttpOnly");
        }
        out
    }

    /// Format a host-only fallback `Set-Cookie` header without `Domain=` for strict cookie stores.
    pub fn to_host_only_cookie_header(&self) -> String {
        let mut out = format!("{}={}; Path=/; Secure", self.name.trim(), self.value);
        if self.http_only {
            out.push_str("; HttpOnly");
        }
        out
    }

    /// Compute the origin URL to associate with this cookie when seeding a `reqwest::cookie::Jar`.
    pub fn target_url(&self, fallback_base_url: &str) -> url::Url {
        if let Some(domain) = self.domain.as_deref().map(str::trim) {
            let host = domain.trim_start_matches('.');
            if !host.is_empty() && !host.contains('/') && !host.contains(' ') {
                let path = self
                    .path
                    .as_deref()
                    .filter(|p| p.starts_with('/'))
                    .unwrap_or("/");
                if let Ok(parsed) = url::Url::parse(&format!("https://{host}{path}")) {
                    return parsed;
                }
            }
        }
        url::Url::parse(fallback_base_url)
            .unwrap_or_else(|_| url::Url::parse(crate::app::CHATWORK_URL).expect("valid default URL"))
    }
}

/// Complete persisted authentication bundle captured by `--auth-login`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionBundle {
    pub base_url: String,
    pub my_id: u64,
    pub access_token: String,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub cookies: Vec<StoredCookie>,
    #[serde(default)]
    pub saved_at: i64,
}

impl SessionBundle {
    pub fn new(
        base_url: impl Into<String>,
        my_id: u64,
        access_token: impl Into<String>,
        language: impl Into<String>,
        cookies: Vec<StoredCookie>,
    ) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Self {
            base_url: normalize_base_url(&base_url.into()),
            my_id,
            access_token: access_token.into(),
            language: normalize_language(&language.into()),
            cookies,
            saved_at: now,
        }
    }

    /// Normalized origin without trailing slash (e.g. `https://www.chatwork.com`).
    pub fn normalized_base_url(&self) -> String {
        normalize_base_url(&self.base_url)
    }

    /// Basic structural validity check before constructing a `ChatworkClient`.
    pub fn is_valid(&self) -> bool {
        !self.base_url.trim().is_empty()
            && self.my_id > 0
            && !self.access_token.trim().is_empty()
            && !self.cookies.is_empty()
    }
}

pub fn normalize_base_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return crate::app::CHATWORK_URL.to_string();
    }
    if let Ok(parsed) = url::Url::parse(trimmed) {
        if let Some(host) = parsed.host_str() {
            if let Some(port) = parsed.port() {
                return format!("https://{host}:{port}");
            }
            return format!("https://{host}");
        }
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    }
}

/// Map any user/browser locale string to a language code accepted by Chatwork's PHP gateway
/// (`ja`, `en`, or `zh-tw`; Chatwork does not accept `vi` for `ln=`).
pub fn normalize_gateway_language(raw: &str) -> &'static str {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.starts_with("ja") {
        "ja"
    } else if trimmed.starts_with("zh") {
        "zh-tw"
    } else {
        "en"
    }
}

fn normalize_language(raw: &str) -> String {
    normalize_gateway_language(raw).to_string()
}

/// Errors produced when loading, saving, encrypting, or clearing a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    Io(String),
    Serialization(String),
    Encryption(String),
    Decryption(String),
    Corrupted(String),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "Session I/O error: {msg}"),
            Self::Serialization(msg) => write!(f, "Session serialization error: {msg}"),
            Self::Encryption(msg) => write!(f, "Session encryption error: {msg}"),
            Self::Decryption(msg) => write!(f, "Session decryption error: {msg}"),
            Self::Corrupted(msg) => write!(f, "Corrupted session data: {msg}"),
        }
    }
}

impl std::error::Error for SessionError {}

/// Returns the default encrypted session file path: `%APPDATA%\Chatwork\session.dat`.
pub fn session_path() -> PathBuf {
    if let Some(directory) = std::env::var_os("THK_CHAT_CONFIG_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
    {
        return directory.join(SESSION_FILE_NAME);
    }
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("Chatwork").join(SESSION_FILE_NAME)
}

/// Load the encrypted session from the default path. Returns `Ok(None)` if no session exists.
pub fn load_session() -> Result<Option<SessionBundle>, SessionError> {
    load_session_from(&session_path())
}

/// Save and encrypt the session bundle to the default path.
pub fn save_session(bundle: &SessionBundle) -> Result<(), SessionError> {
    save_session_to(&session_path(), bundle)
}

/// Delete the stored session from the default path (logout).
pub fn clear_session() -> Result<(), SessionError> {
    clear_session_at(&session_path())
}

/// Load an encrypted session from an explicit file path.
pub fn load_session_from(path: &Path) -> Result<Option<SessionBundle>, SessionError> {
    let raw = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(SessionError::Io(err.to_string())),
    };
    if raw.len() < FILE_MAGIC.len() + 2 {
        return Err(SessionError::Corrupted("session file is truncated".into()));
    }
    if &raw[..FILE_MAGIC.len()] != FILE_MAGIC {
        return Err(SessionError::Corrupted("invalid session file header".into()));
    }
    let backend = raw[FILE_MAGIC.len()];
    let ciphertext = &raw[FILE_MAGIC.len() + 1..];
    let plaintext = unprotect_bytes(backend, ciphertext)?;
    let bundle: SessionBundle = serde_json::from_slice(&plaintext)
        .map_err(|e| SessionError::Serialization(e.to_string()))?;
    Ok(Some(bundle))
}

/// Encrypt and atomically persist a session bundle to an explicit file path.
pub fn save_session_to(path: &Path, bundle: &SessionBundle) -> Result<(), SessionError> {
    let plaintext =
        serde_json::to_vec(bundle).map_err(|e| SessionError::Serialization(e.to_string()))?;
    let (backend, protected) = protect_bytes(&plaintext)?;
    write_framed_atomic(path, FILE_MAGIC, backend, &protected)
}

/// Remove the session file at the given path if it exists.
pub fn clear_session_at(path: &Path) -> Result<(), SessionError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(SessionError::Io(err.to_string())),
    }
}

// ── Encrypted AI API Key Store (`ai_keys.dat`) ───────────────────────────────

/// Load all persisted AI provider API keys from `AppConfig::data_dir().join("ai_keys.dat")`.
///
/// Returns an empty map if the file is missing or cannot be decrypted, logging cleanly
/// without ever emitting API key values.
#[allow(dead_code)]
pub fn load_ai_keys() -> HashMap<String, String> {
    load_ai_keys_in_dir(&crate::config::AppConfig::data_dir())
}

/// Load all persisted AI provider API keys from `dir.join("ai_keys.dat")`.
#[allow(dead_code)]
pub fn load_ai_keys_in_dir(dir: &Path) -> HashMap<String, String> {
    let path = dir.join(AI_KEYS_FILE_NAME);
    match load_ai_keys_from(&path) {
        Ok(Some(keys)) => keys,
        Ok(None) => {
            tracing::debug!("AI keys store not found at {}", path.display());
            HashMap::new()
        }
        Err(err) => {
            tracing::warn!(
                "Failed to load encrypted AI keys from {}: {}",
                path.display(),
                err
            );
            HashMap::new()
        }
    }
}

/// Save or remove an AI provider API key in `AppConfig::data_dir().join("ai_keys.dat")`.
///
/// Passing an empty/whitespace `api_key` removes that provider's key (and deletes
/// `ai_keys.dat` if no keys remain).
#[allow(dead_code)]
pub fn save_ai_key(provider_id: &str, api_key: &str) -> Result<(), SessionError> {
    save_ai_key_in_dir(&crate::config::AppConfig::data_dir(), provider_id, api_key)
}

/// Save or remove an AI provider API key in `dir.join("ai_keys.dat")`.
#[allow(dead_code)]
pub fn save_ai_key_in_dir(
    dir: &Path,
    provider_id: &str,
    api_key: &str,
) -> Result<(), SessionError> {
    let provider = provider_id.trim();
    if provider.is_empty() {
        return Err(SessionError::Serialization(
            "AI provider_id must not be empty".into(),
        ));
    }

    let path = dir.join(AI_KEYS_FILE_NAME);
    let mut keys = load_ai_keys_in_dir(dir);
    let trimmed_key = api_key.trim();
    if trimmed_key.is_empty() {
        keys.remove(provider);
    } else {
        keys.insert(provider.to_string(), trimmed_key.to_string());
    }

    if keys.is_empty() {
        return clear_session_at(&path);
    }

    let plaintext =
        serde_json::to_vec(&keys).map_err(|e| SessionError::Serialization(e.to_string()))?;
    let (backend, protected) = protect_ai_key_bytes(&plaintext)?;
    write_framed_atomic(&path, AI_KEYS_MAGIC, backend, &protected)
}

/// Format an API key safely for UI display or diagnostic logs (e.g. `"sk-abc...xyz"`
/// or `"••••"` for short keys; empty string if blank).
#[allow(dead_code)]
pub fn mask_api_key(key: &str) -> String {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 8 {
        "••••".to_string()
    } else if chars.len() <= 12 {
        let head: String = chars[..2].iter().collect();
        let tail: String = chars[chars.len() - 2..].iter().collect();
        format!("{head}...{tail}")
    } else {
        let head: String = chars[..6].iter().collect();
        let tail: String = chars[chars.len() - 3..].iter().collect();
        format!("{head}...{tail}")
    }
}

/// Storage key ID used for the built-in MCP Server 256-bit secret inside `ai_keys.dat`.
#[allow(dead_code)]
pub const MCP_SERVER_KEY_ID: &str = "mcp-server-key";

/// Constant-time byte-slice equality check (never short-circuits on byte mismatch).
#[allow(dead_code)]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    std::hint::black_box(diff) == 0
}

/// Generate a cryptographically strong 256-bit (64 lowercase hex char) MCP server secret key
/// using the OS CSPRNG (`BCryptGenRandom` on Windows, `/dev/urandom` on Unix).
#[allow(dead_code)]
pub fn generate_mcp_secret_key() -> String {
    let mut bytes = [0u8; 32];
    fill_os_random(&mut bytes).expect("OS CSPRNG unavailable for MCP secret key generation");
    encode_hex_lower(&bytes)
}

/// Return the persisted MCP server secret key from `AppConfig::data_dir().join("ai_keys.dat")`,
/// generating and saving a fresh 64-char hex key if missing or shorter than 32 chars.
#[allow(dead_code)]
pub fn ensure_mcp_server_key() -> Result<String, SessionError> {
    ensure_mcp_server_key_in_dir(&crate::config::AppConfig::data_dir())
}

/// Return the persisted MCP server secret key from `dir.join("ai_keys.dat")`,
/// generating and saving a fresh 64-char hex key if missing or shorter than 32 chars.
#[allow(dead_code)]
pub fn ensure_mcp_server_key_in_dir(dir: &Path) -> Result<String, SessionError> {
    let keys = load_ai_keys_in_dir(dir);
    if let Some(existing) = keys.get(MCP_SERVER_KEY_ID).map(|s| s.trim()) {
        if existing.len() >= 32 {
            return Ok(existing.to_string());
        }
    }
    let generated = generate_mcp_secret_key();
    save_ai_key_in_dir(dir, MCP_SERVER_KEY_ID, &generated)?;
    Ok(generated)
}

/// Generate a brand-new 256-bit MCP server secret key, persist it into
/// `AppConfig::data_dir().join("ai_keys.dat")`, and return it.
#[allow(dead_code)]
pub fn rotate_mcp_server_key() -> Result<String, SessionError> {
    rotate_mcp_server_key_in_dir(&crate::config::AppConfig::data_dir())
}

/// Generate a brand-new 256-bit MCP server secret key, persist it into
/// `dir.join("ai_keys.dat")`, and return it.
#[allow(dead_code)]
pub fn rotate_mcp_server_key_in_dir(dir: &Path) -> Result<String, SessionError> {
    let generated = generate_mcp_secret_key();
    save_ai_key_in_dir(dir, MCP_SERVER_KEY_ID, &generated)?;
    Ok(generated)
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(windows)]
fn fill_os_random(buf: &mut [u8]) -> Result<(), SessionError> {
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(
            h_algorithm: *mut core::ffi::c_void,
            pb_buffer: *mut u8,
            cb_buffer: u32,
            dw_flags: u32,
        ) -> i32;
    }

    let len = u32::try_from(buf.len())
        .map_err(|_| SessionError::Encryption("random buffer too large".into()))?;
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            buf.as_mut_ptr(),
            len,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(SessionError::Encryption(format!(
            "BCryptGenRandom failed with NTSTATUS 0x{:08x}",
            status as u32
        )))
    }
}

#[cfg(not(windows))]
fn fill_os_random(buf: &mut [u8]) -> Result<(), SessionError> {
    use std::io::Read;
    let mut file = fs::File::open("/dev/urandom")
        .map_err(|e| SessionError::Encryption(format!("failed to open /dev/urandom: {e}")))?;
    file.read_exact(buf)
        .map_err(|e| SessionError::Encryption(format!("failed to read /dev/urandom: {e}")))?;
    Ok(())
}

fn load_ai_keys_from(path: &Path) -> Result<Option<HashMap<String, String>>, SessionError> {
    let raw = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(SessionError::Io(err.to_string())),
    };
    if raw.len() < AI_KEYS_MAGIC.len() + 2 {
        return Err(SessionError::Corrupted("AI keys file is truncated".into()));
    }
    if &raw[..AI_KEYS_MAGIC.len()] != AI_KEYS_MAGIC {
        return Err(SessionError::Corrupted(
            "invalid AI keys file header".into(),
        ));
    }
    let backend = raw[AI_KEYS_MAGIC.len()];
    let ciphertext = &raw[AI_KEYS_MAGIC.len() + 1..];
    let plaintext = unprotect_ai_key_bytes(backend, ciphertext)?;
    let raw_map: HashMap<String, String> = serde_json::from_slice(&plaintext)
        .map_err(|e| SessionError::Serialization(e.to_string()))?;
    let cleaned: HashMap<String, String> = raw_map
        .into_iter()
        .filter_map(|(k, v)| {
            let kt = k.trim();
            let vt = v.trim();
            if kt.is_empty() || vt.is_empty() {
                None
            } else {
                Some((kt.to_string(), vt.to_string()))
            }
        })
        .collect();
    Ok(Some(cleaned))
}

fn write_framed_atomic(
    path: &Path,
    magic: &[u8; 8],
    backend: u8,
    protected: &[u8],
) -> Result<(), SessionError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| SessionError::Io(e.to_string()))?;
    }

    let mut framed = Vec::with_capacity(magic.len() + 1 + protected.len());
    framed.extend_from_slice(magic);
    framed.push(backend);
    framed.extend_from_slice(protected);

    let seq = TMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = path.with_extension(format!("dat.tmp.{}.{}", std::process::id(), seq));
    write_restricted_file(&tmp_path, &framed)?;

    // Replace existing file atomically where possible.
    if let Err(rename_err) = fs::rename(&tmp_path, path) {
        // On Windows, fs::rename can fail if destination already exists.
        if path.exists() {
            let _ = fs::remove_file(path);
            fs::rename(&tmp_path, path).map_err(|e| {
                let _ = fs::remove_file(&tmp_path);
                SessionError::Io(format!("{rename_err}; retry failed: {e}"))
            })?;
        } else {
            let _ = fs::remove_file(&tmp_path);
            return Err(SessionError::Io(rename_err.to_string()));
        }
    }
    Ok(())
}

fn write_restricted_file(path: &Path, bytes: &[u8]) -> Result<(), SessionError> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| SessionError::Io(e.to_string()))?;
        file.write_all(bytes)
            .map_err(|e| SessionError::Io(e.to_string()))?;
        file.sync_all()
            .map_err(|e| SessionError::Io(e.to_string()))?;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::write(path, bytes).map_err(|e| SessionError::Io(e.to_string()))
    }
}

/// Encrypt raw bytes using the active platform secret store.
pub fn protect_bytes(plaintext: &[u8]) -> Result<(u8, Vec<u8>), SessionError> {
    #[cfg(windows)]
    {
        let protected = dpapi_protect_with_entropy(plaintext, DPAPI_ENTROPY)?;
        Ok((BACKEND_DPAPI, protected))
    }
    #[cfg(not(windows))]
    {
        let protected = unix_obfuscate_with_salt(plaintext, SESSION_UNIX_SALT);
        Ok((BACKEND_UNIX_OBF, protected))
    }
}

/// Decrypt raw bytes using the recorded backend tag.
pub fn unprotect_bytes(backend: u8, ciphertext: &[u8]) -> Result<Vec<u8>, SessionError> {
    match backend {
        #[cfg(windows)]
        BACKEND_DPAPI => dpapi_unprotect_with_entropy(ciphertext, DPAPI_ENTROPY),
        #[cfg(not(windows))]
        BACKEND_DPAPI => Err(SessionError::Decryption(
            "Windows DPAPI session cannot be decrypted on this OS".into(),
        )),
        BACKEND_UNIX_OBF => unix_deobfuscate_with_salt(ciphertext, SESSION_UNIX_SALT),
        other => Err(SessionError::Corrupted(format!(
            "unsupported session backend tag: {other}"
        ))),
    }
}

fn protect_ai_key_bytes(plaintext: &[u8]) -> Result<(u8, Vec<u8>), SessionError> {
    #[cfg(windows)]
    {
        let protected = dpapi_protect_with_entropy(plaintext, AI_KEYS_DPAPI_ENTROPY)?;
        Ok((BACKEND_DPAPI, protected))
    }
    #[cfg(not(windows))]
    {
        let protected = unix_obfuscate_with_salt(plaintext, AI_KEYS_UNIX_SALT);
        Ok((BACKEND_UNIX_OBF, protected))
    }
}

fn unprotect_ai_key_bytes(backend: u8, ciphertext: &[u8]) -> Result<Vec<u8>, SessionError> {
    match backend {
        #[cfg(windows)]
        BACKEND_DPAPI => dpapi_unprotect_with_entropy(ciphertext, AI_KEYS_DPAPI_ENTROPY),
        #[cfg(not(windows))]
        BACKEND_DPAPI => Err(SessionError::Decryption(
            "Windows DPAPI AI keys store cannot be decrypted on this OS".into(),
        )),
        BACKEND_UNIX_OBF => unix_deobfuscate_with_salt(ciphertext, AI_KEYS_UNIX_SALT),
        other => Err(SessionError::Corrupted(format!(
            "unsupported AI keys backend tag: {other}"
        ))),
    }
}

#[cfg(windows)]
struct LocalMemGuard(*mut core::ffi::c_void);

#[cfg(windows)]
impl Drop for LocalMemGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::LocalFree(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn dpapi_protect_with_entropy(
    plaintext: &[u8],
    entropy_bytes: &[u8],
) -> Result<Vec<u8>, SessionError> {
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plaintext.len())
            .map_err(|_| SessionError::Encryption("payload too large".into()))?,
        pbData: plaintext.as_ptr() as *mut u8,
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: entropy_bytes.len() as u32,
        pbData: entropy_bytes.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };

    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            &entropy,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 || output.pbData.is_null() {
        return Err(SessionError::Encryption(format!(
            "CryptProtectData failed: {}",
            std::io::Error::last_os_error()
        )));
    }
    let _guard = LocalMemGuard(output.pbData as *mut core::ffi::c_void);
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    Ok(slice.to_vec())
}

#[cfg(windows)]
fn dpapi_unprotect_with_entropy(
    ciphertext: &[u8],
    entropy_bytes: &[u8],
) -> Result<Vec<u8>, SessionError> {
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(ciphertext.len())
            .map_err(|_| SessionError::Decryption("ciphertext payload too large".into()))?,
        pbData: ciphertext.as_ptr() as *mut u8,
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: entropy_bytes.len() as u32,
        pbData: entropy_bytes.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };

    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            &entropy,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 || output.pbData.is_null() {
        return Err(SessionError::Decryption(format!(
            "CryptUnprotectData failed: {}",
            std::io::Error::last_os_error()
        )));
    }
    let _guard = LocalMemGuard(output.pbData as *mut core::ffi::c_void);
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    Ok(slice.to_vec())
}

/// Non-Windows obfuscation + integrity fallback paired with 0600 file permissions.
fn unix_machine_seed_with_salt(salt: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in salt {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    for var in ["USER", "LOGNAME", "HOME"] {
        if let Ok(val) = std::env::var(var) {
            for b in val.as_bytes() {
                hash ^= *b as u64;
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    hash
}

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn fnv1a_mac(key: u64, nonce: &[u8; 16], data: &[u8]) -> [u8; 8] {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ key;
    for &b in nonce.iter().chain(data.iter()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h.to_le_bytes()
}

#[allow(dead_code)]
fn unix_obfuscate(plaintext: &[u8]) -> Vec<u8> {
    unix_obfuscate_with_salt(plaintext, SESSION_UNIX_SALT)
}

#[allow(dead_code)]
fn unix_obfuscate_with_salt(plaintext: &[u8], salt: &[u8]) -> Vec<u8> {
    let now_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u64;
    let seq = TMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut seed = (now_nanos as u64)
        ^ ((now_nanos >> 64) as u64)
        ^ pid.rotate_left(17)
        ^ seq.rotate_left(31);
    let n1 = splitmix64(&mut seed).to_le_bytes();
    let n2 = splitmix64(&mut seed).to_le_bytes();
    let mut nonce = [0u8; 16];
    nonce[..8].copy_from_slice(&n1);
    nonce[8..].copy_from_slice(&n2);

    let key = unix_machine_seed_with_salt(salt);
    let mut ks_state = key
        ^ u64::from_le_bytes(n1)
        ^ u64::from_le_bytes(n2).rotate_left(23);

    let mut cipher = Vec::with_capacity(16 + 8 + plaintext.len());
    cipher.extend_from_slice(&nonce);
    let mut body = Vec::with_capacity(plaintext.len());
    let mut block = [0u8; 8];
    for (i, &b) in plaintext.iter().enumerate() {
        if i % 8 == 0 {
            block = splitmix64(&mut ks_state).to_le_bytes();
        }
        body.push(b ^ block[i % 8]);
    }
    let tag = fnv1a_mac(key, &nonce, &body);
    cipher.extend_from_slice(&tag);
    cipher.extend_from_slice(&body);
    cipher
}

#[allow(dead_code)]
fn unix_deobfuscate(ciphertext: &[u8]) -> Result<Vec<u8>, SessionError> {
    unix_deobfuscate_with_salt(ciphertext, SESSION_UNIX_SALT)
}

fn unix_deobfuscate_with_salt(ciphertext: &[u8], salt: &[u8]) -> Result<Vec<u8>, SessionError> {
    if ciphertext.len() < 24 {
        return Err(SessionError::Corrupted("obfuscated payload too short".into()));
    }
    let mut nonce = [0u8; 16];
    nonce.copy_from_slice(&ciphertext[..16]);
    let expected_tag = &ciphertext[16..24];
    let body = &ciphertext[24..];

    let key = unix_machine_seed_with_salt(salt);
    let computed = fnv1a_mac(key, &nonce, body);
    if computed != expected_tag {
        return Err(SessionError::Decryption(
            "integrity check failed".into(),
        ));
    }

    let mut n1 = [0u8; 8];
    let mut n2 = [0u8; 8];
    n1.copy_from_slice(&nonce[..8]);
    n2.copy_from_slice(&nonce[8..]);
    let mut ks_state = key
        ^ u64::from_le_bytes(n1)
        ^ u64::from_le_bytes(n2).rotate_left(23);

    let mut plain = Vec::with_capacity(body.len());
    let mut block = [0u8; 8];
    for (i, &b) in body.iter().enumerate() {
        if i % 8 == 0 {
            block = splitmix64(&mut ks_state).to_le_bytes();
        }
        plain.push(b ^ block[i % 8]);
    }
    Ok(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_bundle() -> SessionBundle {
        SessionBundle::new(
            "https://www.chatwork.com/",
            1234567,
            "tok_secret_abcdef0123456789",
            "vi",
            vec![
                StoredCookie {
                    name: "cwssid".into(),
                    value: "sess_value_xyz".into(),
                    domain: Some(".chatwork.com".into()),
                    path: Some("/".into()),
                    secure: true,
                    http_only: true,
                    expires: Some(1_900_000_000),
                },
                StoredCookie {
                    name: "awt".into(),
                    value: "token_abc".into(),
                    domain: Some("www.chatwork.com".into()),
                    path: Some("/".into()),
                    secure: true,
                    http_only: true,
                    expires: None,
                },
            ],
        )
    }

    fn temp_session_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "thk-chat-session-test-{}-{}-{}",
            name,
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        dir.join("session.dat")
    }

    #[test]
    fn roundtrip_protect_and_unprotect_bytes() {
        let payload = br#"{"access_token":"secret_token_123","my_id":42}"#;
        let (backend, protected) = protect_bytes(payload).expect("protect_bytes should succeed");
        assert_ne!(protected.as_slice(), payload.as_slice());
        let recovered = unprotect_bytes(backend, &protected).expect("unprotect should succeed");
        assert_eq!(recovered, payload);
    }

    #[test]
    fn unix_obfuscation_roundtrip_and_tamper_detection() {
        let payload = b"sensitive-cookie-bundle";
        let mut obf = unix_obfuscate(payload);
        assert_eq!(unix_deobfuscate(&obf).unwrap(), payload);
        // Flip one bit in ciphertext and verify integrity check fails.
        let last = obf.len() - 1;
        obf[last] ^= 0x01;
        assert!(unix_deobfuscate(&obf).is_err());
    }

    #[test]
    fn save_load_and_clear_session_roundtrip() {
        let path = temp_session_file("roundtrip");
        let bundle = sample_bundle();
        assert!(bundle.is_valid());
        assert_eq!(bundle.normalized_base_url(), "https://www.chatwork.com");

        save_session_to(&path, &bundle).expect("save should succeed");
        let raw_on_disk = fs::read(&path).expect("session file should exist");
        assert!(raw_on_disk.starts_with(FILE_MAGIC));
        // Plain-text secrets must never appear on disk.
        let raw_text = String::from_utf8_lossy(&raw_on_disk);
        assert!(!raw_text.contains("tok_secret_abcdef0123456789"));
        assert!(!raw_text.contains("sess_value_xyz"));

        let loaded = load_session_from(&path)
            .expect("load should succeed")
            .expect("bundle should be present");
        assert_eq!(loaded, bundle);

        clear_session_at(&path).expect("clear should succeed");
        assert_eq!(load_session_from(&path).unwrap(), None);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn corrupted_and_missing_session_files_handled_safely() {
        let path = temp_session_file("corrupt");
        assert_eq!(load_session_from(&path).unwrap(), None);

        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"not-a-valid-session").unwrap();
        assert!(matches!(
            load_session_from(&path),
            Err(SessionError::Corrupted(_))
        ));

        // Valid header + garbage payload must fail cleanly.
        let mut bad = FILE_MAGIC.to_vec();
        bad.push(if cfg!(windows) { BACKEND_DPAPI } else { BACKEND_UNIX_OBF });
        bad.extend_from_slice(b"corrupted-ciphertext-bytes-0123456789");
        fs::write(&path, bad).unwrap();
        assert!(load_session_from(&path).is_err());

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn stored_cookie_formats_header_and_target_url() {
        let cookie = StoredCookie {
            name: "cwssid".into(),
            value: "abc123".into(),
            domain: Some(".chatwork.com".into()),
            path: Some("/".into()),
            secure: true,
            http_only: true,
            expires: None,
        };
        assert_eq!(
            cookie.to_set_cookie_header(),
            "cwssid=abc123; Domain=.chatwork.com; Path=/; Secure; HttpOnly"
        );
        assert_eq!(
            cookie.target_url("https://www.chatwork.com").as_str(),
            "https://chatwork.com/"
        );
    }

    #[test]
    fn ai_keys_roundtrip_update_delete_and_never_store_plaintext() {
        let dir = temp_session_file("ai-keys")
            .parent()
            .unwrap()
            .to_path_buf();
        let file_path = dir.join(AI_KEYS_FILE_NAME);

        // Missing file loads cleanly as an empty map.
        assert!(load_ai_keys_in_dir(&dir).is_empty());

        // Save first key and verify encrypted on-disk framing (zero plaintext).
        let secret_openai = "sk-proj-supersecret-9988776655xyz";
        save_ai_key_in_dir(&dir, "openai", secret_openai).expect("save openai key");
        let raw_on_disk = fs::read(&file_path).expect("ai_keys.dat should exist");
        assert!(raw_on_disk.starts_with(AI_KEYS_MAGIC));
        let raw_text = String::from_utf8_lossy(&raw_on_disk);
        assert!(!raw_text.contains(secret_openai));
        assert!(!raw_text.contains("supersecret"));

        let loaded = load_ai_keys_in_dir(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded.get("openai").map(String::as_str), Some(secret_openai));

        // Add second provider & update first provider with surrounding whitespace.
        let secret_gemini = "AIzaSy-secret-gemini-key-001122";
        save_ai_key_in_dir(&dir, "gemini", secret_gemini).expect("save gemini key");
        save_ai_key_in_dir(&dir, "openai", "  sk-updated-openai-key-abc  ")
            .expect("update openai key");

        let loaded2 = load_ai_keys_in_dir(&dir);
        assert_eq!(loaded2.len(), 2);
        assert_eq!(
            loaded2.get("openai").map(String::as_str),
            Some("sk-updated-openai-key-abc")
        );
        assert_eq!(loaded2.get("gemini").map(String::as_str), Some(secret_gemini));

        // Removing one key leaves the other intact.
        save_ai_key_in_dir(&dir, "openai", "   ").expect("delete openai key");
        let loaded3 = load_ai_keys_in_dir(&dir);
        assert_eq!(loaded3.len(), 1);
        assert!(!loaded3.contains_key("openai"));
        assert_eq!(loaded3.get("gemini").map(String::as_str), Some(secret_gemini));
        assert!(file_path.exists());

        // Removing the final key deletes `ai_keys.dat` completely.
        save_ai_key_in_dir(&dir, "gemini", "").expect("delete last key");
        assert!(!file_path.exists());
        assert!(load_ai_keys_in_dir(&dir).is_empty());

        // Blank provider ID is rejected cleanly.
        assert!(save_ai_key_in_dir(&dir, "   ", "sk-test").is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ai_keys_corrupted_file_and_cross_entropy_isolation_handled_safely() {
        let dir = temp_session_file("ai-keys-corrupt")
            .parent()
            .unwrap()
            .to_path_buf();
        fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join(AI_KEYS_FILE_NAME);

        // Corrupted header returns empty map cleanly.
        fs::write(&file_path, b"not-valid-ai-keys").unwrap();
        assert!(load_ai_keys_in_dir(&dir).is_empty());

        // Session-domain ciphertext MUST fail to decrypt under AI-keys entropy/salt.
        let (backend, session_protected) = protect_bytes(br#"{"openai":"sk-wrong-domain"}"#)
            .expect("session protect should succeed");
        assert!(unprotect_ai_key_bytes(backend, &session_protected).is_err());
        let mut wrong_domain_file = AI_KEYS_MAGIC.to_vec();
        wrong_domain_file.push(backend);
        wrong_domain_file.extend_from_slice(&session_protected);
        fs::write(&file_path, wrong_domain_file).unwrap();
        assert!(load_ai_keys_in_dir(&dir).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mask_api_key_handles_empty_short_medium_and_standard_keys() {
        assert_eq!(mask_api_key(""), "");
        assert_eq!(mask_api_key("   "), "");
        assert_eq!(mask_api_key("short"), "••••");
        assert_eq!(mask_api_key("12345678"), "••••");
        assert_eq!(mask_api_key("sk-1234567"), "sk...67");
        assert_eq!(mask_api_key("sk-abcdef123456xyz"), "sk-abc...xyz");
        assert_eq!(mask_api_key("  sk-abcdef123456xyz  "), "sk-abc...xyz");
        // UTF-8 multi-byte characters must never panic.
        assert_eq!(mask_api_key("khóa-bí-mật-dài-hơn-12"), "khóa-b...-12");
    }

    #[test]
    fn constant_time_eq_compares_bytes_and_lengths_accurately() {
        assert!(constant_time_eq(b"", b""));
        assert!(constant_time_eq(b"secret-token-123", b"secret-token-123"));
        assert!(!constant_time_eq(b"secret-token-123", b"secret-token-124"));
        assert!(!constant_time_eq(b"xecret-token-123", b"secret-token-123"));
        assert!(!constant_time_eq(b"short", b"shorter"));
        assert!(!constant_time_eq(b"a", b""));
    }

    #[test]
    fn generate_mcp_secret_key_returns_unique_64_char_lowercase_hex() {
        let k1 = generate_mcp_secret_key();
        let k2 = generate_mcp_secret_key();
        assert_eq!(k1.len(), 64);
        assert_eq!(k2.len(), 64);
        assert!(k1
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert!(k2
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_ne!(k1, k2);
    }

    #[test]
    fn ensure_and_rotate_mcp_server_key_in_dir_persist_encrypted_without_plaintext() {
        let dir = temp_session_file("mcp-key")
            .parent()
            .unwrap()
            .to_path_buf();
        let file_path = dir.join(AI_KEYS_FILE_NAME);

        // First call generates & persists a 64-char hex key.
        let k1 = ensure_mcp_server_key_in_dir(&dir).expect("ensure should create key");
        assert_eq!(k1.len(), 64);
        assert!(file_path.exists());

        // Plaintext secret MUST NOT appear on disk.
        let raw_on_disk = fs::read(&file_path).expect("ai_keys.dat should exist");
        assert!(raw_on_disk.starts_with(AI_KEYS_MAGIC));
        assert!(!String::from_utf8_lossy(&raw_on_disk).contains(&k1));

        // Second call is idempotent and returns the exact same key.
        let k1_again = ensure_mcp_server_key_in_dir(&dir).expect("ensure should reuse key");
        assert_eq!(k1_again, k1);

        // Short (< 32 char) key is treated as invalid and replaced automatically.
        save_ai_key_in_dir(&dir, MCP_SERVER_KEY_ID, "too-short-key").unwrap();
        let k_repaired = ensure_mcp_server_key_in_dir(&dir).expect("short key should be replaced");
        assert_eq!(k_repaired.len(), 64);
        assert_ne!(k_repaired, "too-short-key");

        // Rotate generates a distinct 64-char key, persists it, and never writes plaintext.
        let k2 = rotate_mcp_server_key_in_dir(&dir).expect("rotate should create new key");
        assert_eq!(k2.len(), 64);
        assert_ne!(k2, k_repaired);
        assert_eq!(
            ensure_mcp_server_key_in_dir(&dir).expect("ensure should return rotated key"),
            k2
        );
        let raw_after_rotate = fs::read(&file_path).expect("ai_keys.dat should exist");
        assert!(!String::from_utf8_lossy(&raw_after_rotate).contains(&k2));

        let _ = fs::remove_dir_all(&dir);
    }
}
