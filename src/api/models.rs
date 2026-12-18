//! Schema-tolerant Chatwork Internal Web Protocol DTOs & JSON parsers.
//!
//! Chatwork's internal `/gateway/*.php` endpoints use both compact keys (`n`, `t`, `s`, `r`,
//! `c`, `m`, `lt`, `ic`, `d`, `aid`, `nm`, `av`, `msg`, `tm`, `utm`) and verbose keys
//! (`name`, `type`, `sticky`, `unread_num`, `description`, `account_id`, `body`, `send_time`),
//! and often mix numeric and string IDs. Every parser here tolerates both shapes and unwraps
//! nested `{ "value": ... }` wrappers.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Unwrap nested `{ "value": ... }` objects (seen in Chatwork domain repositories).
pub fn unwrap_value<'a>(mut value: &'a Value) -> &'a Value {
    for _ in 0..4 {
        if let Some(obj) = value.as_object() {
            if let Some(inner) = obj.get("value") {
                value = inner;
                continue;
            }
        }
        break;
    }
    value
}

pub fn value_to_u64(value: &Value) -> Option<u64> {
    match unwrap_value(value) {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_i64().and_then(|v| u64::try_from(v).ok()))
            .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

pub fn value_to_i64(value: &Value) -> Option<i64> {
    match unwrap_value(value) {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_u64().and_then(|v| i64::try_from(v).ok()))
            .or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

pub fn value_to_u32(value: &Value) -> Option<u32> {
    value_to_u64(value).map(|v| v.min(u32::MAX as u64) as u32)
}

pub fn value_to_bool(value: &Value) -> Option<bool> {
    match unwrap_value(value) {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => Some(n.as_i64().unwrap_or(0) != 0),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Some(true),
            "0" | "false" | "no" | "off" | "" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

pub fn value_to_string(value: &Value) -> String {
    match unwrap_value(value) {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

pub fn pick_str(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> String {
    for &key in keys {
        if let Some(val) = obj.get(key) {
            let s = value_to_string(val);
            if !s.is_empty() {
                return s;
            }
        }
    }
    String::new()
}

pub fn pick_u64(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<u64> {
    for &key in keys {
        if let Some(val) = obj.get(key) {
            if let Some(n) = value_to_u64(val) {
                return Some(n);
            }
        }
    }
    None
}

pub fn pick_i64(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<i64> {
    for &key in keys {
        if let Some(val) = obj.get(key) {
            if let Some(n) = value_to_i64(val) {
                return Some(n);
            }
        }
    }
    None
}

pub fn pick_u32(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<u32> {
    for &key in keys {
        if let Some(val) = obj.get(key) {
            if let Some(n) = value_to_u32(val) {
                return Some(n);
            }
        }
    }
    None
}

pub fn pick_bool(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<bool> {
    for &key in keys {
        if let Some(val) = obj.get(key) {
            if let Some(b) = value_to_bool(val) {
                return Some(b);
            }
        }
    }
    None
}

const CHATWORK_ROOM_ICON_PRESETS: &[&str] = &[
    "group", "check", "document", "meeting", "event", "project", "business", "study", "security",
    "star", "idea", "heart", "magcup", "beer", "music", "sports", "travel",
];

const CHATWORK_DEFAULT_AVATAR_PRESETS: &[&str] = &[
    "default_red",
    "default_blue",
    "default_green",
    "default_violet",
    "default_yellow",
    "default_orange",
];

fn has_image_extension(path: &str) -> bool {
    let base = path.split(['?', '#']).next().unwrap_or(path);
    let Some((_, ext)) = base.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" | "ico" | "svg"
    )
}

fn ensure_ico_png_ext(path: &str) -> String {
    let last = path.rsplit('/').next().unwrap_or(path);
    if last.to_ascii_lowercase().starts_with("ico_") && !last.contains('.') {
        format!("{path}.png")
    } else {
        path.to_string()
    }
}

/// Map a Chatwork user account with no custom avatar (`"0/."`, `"0"`, or empty) to
/// Chatwork's deterministic default avatar URL under `https://appdata.chatwork.com/avatar/`.
pub fn default_user_avatar_url(account_id: u64, is_deleted: bool) -> String {
    if is_deleted {
        return "https://appdata.chatwork.com/avatar/ico_avatar_notfound.png".to_string();
    }
    const COLORS: [&str; 6] = ["blue", "green", "orange", "red", "violet", "yellow"];
    let color = COLORS[(account_id % 6) as usize];
    format!("https://appdata.chatwork.com/avatar/ico_default_{color}.png")
}

/// Returns `true` if `url` is empty or points to one of Chatwork's synthesized default user avatars
/// (`ico_default_*` / `ico_avatar_notfound`), allowing a real custom avatar to supersede it on merge.
pub(crate) fn is_default_user_avatar_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower.contains("/avatar/ico_default_")
        || lower.contains("/avatar/ico_avatar_notfound")
}

/// Official Chatwork Web `index.js` numeric group preset icon mapping (`RL.updateRoomData` / `sue`).
fn chatwork_numeric_room_icon_preset(code: &str) -> Option<&'static str> {
    match code {
        "0" | "1" => Some("group"),
        "2" => Some("check"),
        "3" => Some("document"),
        "4" => Some("meeting"),
        "5" => Some("event"),
        "6" => Some("project"),
        "7" => Some("business"),
        "8" => Some("study"),
        "9" => Some("security"),
        "10" => Some("star"),
        "11" => Some("idea"),
        "12" => Some("heart"),
        "13" => Some("magcup"),
        "14" => Some("beer"),
        "15" => Some("music"),
        "16" => Some("sports"),
        "17" => Some("travel"),
        _ => None,
    }
}

fn resolve_chatwork_asset_url_with_kind(base_url: &str, raw: &str, is_group: bool) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
        || trimmed.contains("..")
    {
        return String::new();
    }
    let lower_full = trimmed.to_ascii_lowercase();
    if is_group {
        if let Some(preset) = chatwork_numeric_room_icon_preset(lower_full.as_str()) {
            return format!("https://appdata.chatwork.com/icon/ico_{preset}.png");
        }
    }
    if matches!(
        lower_full.as_str(),
        "0" | "0/." | "0/" | "null" | "undefined" | "none" | "true" | "false"
    ) {
        return String::new();
    }
    if lower_full.starts_with("javascript:")
        || lower_full.starts_with("data:")
        || lower_full.starts_with("file:")
        || lower_full.starts_with("vbscript:")
    {
        return String::new();
    }
    if lower_full.starts_with("https://") || lower_full.starts_with("http://") {
        return trimmed.to_string();
    }
    if trimmed.starts_with("//") {
        return format!("https:{trimmed}");
    }

    let clean = trimmed.trim_start_matches('/');
    let clean_lower = clean.to_ascii_lowercase();

    if clean_lower.starts_with("appdata.chatwork.com/")
        || clean_lower.starts_with("assets.chatwork.com/")
    {
        return format!("https://{clean}");
    }
    if clean_lower.starts_with("avatar/") || clean_lower.starts_with("icon/") {
        return format!("https://appdata.chatwork.com/{}", ensure_ico_png_ext(clean));
    }
    if trimmed.starts_with('/') {
        let origin = base_url.trim_end_matches('/');
        return format!("{origin}{trimmed}");
    }
    if clean_lower.starts_with("ico_default_") || clean_lower.starts_with("ico_avatar_") {
        return format!(
            "https://appdata.chatwork.com/avatar/{}",
            ensure_ico_png_ext(clean)
        );
    }
    if clean_lower.starts_with("ico_") {
        return format!(
            "https://appdata.chatwork.com/icon/{}",
            ensure_ico_png_ext(clean)
        );
    }
    if CHATWORK_ROOM_ICON_PRESETS.contains(&clean_lower.as_str()) {
        return format!("https://appdata.chatwork.com/icon/ico_{clean_lower}.png");
    }
    if CHATWORK_DEFAULT_AVATAR_PRESETS.contains(&clean_lower.as_str()) {
        return format!("https://appdata.chatwork.com/avatar/ico_{clean_lower}.png");
    }
    if clean.chars().all(|c| c.is_ascii_digit()) {
        // Pure numeric icon/avatar ID without filename/extension: avoid broken 404 URLs.
        return String::new();
    }
    if has_image_extension(clean) {
        // Group custom icons (e.g. `Lqjw31klAN.rsz.png`, `RAXj5eWEMr.rsz.jpg`, `g_12345.png`)
        // live under `https://appdata.chatwork.com/icon/`, while user/direct/my avatars
        // live under `https://appdata.chatwork.com/avatar/` preserving exact extension.
        if is_group || clean_lower.starts_with("g_") {
            return format!("https://appdata.chatwork.com/icon/{clean}");
        }
        return format!("https://appdata.chatwork.com/avatar/{clean}");
    }
    String::new()
}

/// Resolve a relative Chatwork avatar/icon/download path into an absolute HTTPS URL.
///
/// Empirically verified against live `https://appdata.chatwork.com`:
/// - `ico_default_*` / `ico_avatar_*` -> `https://appdata.chatwork.com/avatar/{name}.png`
/// - `ico_group` / `ico_project` / preset names -> `https://appdata.chatwork.com/icon/ico_{name}.png`
/// - bare user avatar filenames (`12345.rsz.png`, `1234/12345.rsz.jpg`) -> `https://appdata.chatwork.com/avatar/{file}`
/// - `/avatar/...`, `avatar/...`, `/icon/...`, `icon/...` -> `https://appdata.chatwork.com/{clean}`
pub fn resolve_chatwork_asset_url(base_url: &str, raw: &str) -> String {
    resolve_chatwork_asset_url_with_kind(base_url, raw, false)
}

/// Resolve a Chatwork group room icon path into its primary absolute HTTPS URL under
/// `https://appdata.chatwork.com/icon/` (for both preset names and custom uploaded icons),
/// while keeping full `http://`/`https://` URLs unchanged.
pub fn resolve_chatwork_room_icon_url(base_url: &str, raw: &str) -> String {
    resolve_chatwork_asset_url_with_kind(base_url, raw, true)
}

fn toggle_rsz_variant(path: &str) -> Option<String> {
    let (base, suffix) = match path.find(['?', '#']) {
        Some(idx) => (&path[..idx], &path[idx..]),
        None => (path, ""),
    };
    let (dir, filename) = match base.rsplit_once('/') {
        Some((d, f)) => (Some(d), f),
        None => (None, base),
    };
    let lower = filename.to_ascii_lowercase();
    if lower.starts_with("ico_") {
        return None;
    }
    let (stem, ext) = filename.rsplit_once('.')?;
    if !matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp"
    ) {
        return None;
    }
    let toggled = if let Some(plain_stem) = stem
        .strip_suffix(".rsz")
        .or_else(|| stem.strip_suffix(".RSZ"))
    {
        format!("{plain_stem}.{ext}")
    } else {
        format!("{stem}.rsz.{ext}")
    };
    let full = match dir {
        Some(d) => format!("{d}/{toggled}{suffix}"),
        None => format!("{toggled}{suffix}"),
    };
    Some(full)
}

fn is_known_icon_only_preset(rest: &str) -> bool {
    let base = rest
        .split(['?', '#'])
        .next()
        .unwrap_or(rest)
        .rsplit('/')
        .next()
        .unwrap_or(rest)
        .to_ascii_lowercase();
    base.starts_with("ico_")
        && !base.starts_with("ico_default_")
        && !base.starts_with("ico_avatar_")
}

fn is_known_avatar_only_preset(rest: &str) -> bool {
    let base = rest
        .split(['?', '#'])
        .next()
        .unwrap_or(rest)
        .rsplit('/')
        .next()
        .unwrap_or(rest)
        .to_ascii_lowercase();
    base.starts_with("ico_default_") || base.starts_with("ico_avatar_")
}

/// Build an ordered, deduplicated list of candidate CDN URLs for a Chatwork user avatar
/// or group icon so `MediaCache` tries the authoritative path first:
/// - Group icons (`is_group == true`): ALWAYS try `https://appdata.chatwork.com/icon/...` FIRST,
///   falling back to `/avatar/...` only as last resort.
/// - Direct / My / User avatars (`is_group == false`): keep `https://appdata.chatwork.com/avatar/...`
///   preserving exact extension with `.rsz.` fallback.
pub fn candidate_avatar_urls(raw_path: &str, base_url: &str, is_group: bool) -> Vec<String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
        || trimmed.contains("..")
    {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |url: String| {
        if !url.is_empty() && seen.insert(url.clone()) {
            out.push(url);
        }
    };

    // Support numeric group icon presets ("0".."17") and large numeric custom icon/avatar IDs (>= 1000).
    if trimmed.chars().all(|c| c.is_ascii_digit()) {
        if is_group {
            if let Some(preset) = chatwork_numeric_room_icon_preset(trimmed) {
                push(format!("https://appdata.chatwork.com/icon/ico_{preset}.png"));
                return out;
            }
        }
        if trimmed.parse::<u64>().unwrap_or(0) >= 1000 {
            if is_group {
                push(format!("https://appdata.chatwork.com/icon/{trimmed}.rsz.png"));
                push(format!("https://appdata.chatwork.com/icon/{trimmed}.png"));
                push(format!("https://appdata.chatwork.com/icon/g_{trimmed}.png"));
                push(format!("https://appdata.chatwork.com/avatar/{trimmed}.rsz.png"));
                push(format!("https://appdata.chatwork.com/avatar/{trimmed}.png"));
            } else {
                push(format!("https://appdata.chatwork.com/avatar/{trimmed}.rsz.png"));
                push(format!("https://appdata.chatwork.com/avatar/{trimmed}.png"));
                push(format!("https://appdata.chatwork.com/avatar/{trimmed}.rsz.jpg"));
            }
        }
        return out;
    }

    let primary = resolve_chatwork_asset_url_with_kind(base_url, trimmed, is_group);
    if primary.is_empty() {
        return out;
    }

    if let Some(rest) = primary.strip_prefix("https://appdata.chatwork.com/icon/") {
        push(primary.clone());
        if !is_known_icon_only_preset(rest) {
            if let Some(alt) = toggle_rsz_variant(rest) {
                push(format!("https://appdata.chatwork.com/icon/{alt}"));
            }
            push(format!("https://appdata.chatwork.com/avatar/{rest}"));
            if let Some(alt) = toggle_rsz_variant(rest) {
                push(format!("https://appdata.chatwork.com/avatar/{alt}"));
            }
        }
    } else if let Some(rest) = primary.strip_prefix("https://appdata.chatwork.com/avatar/") {
        if is_group && !is_known_avatar_only_preset(rest) {
            // Even when given a legacy `/avatar/...` URL for a group room, try `/icon/...` FIRST
            // and fall back to `/avatar/...` only as last resort.
            push(format!("https://appdata.chatwork.com/icon/{rest}"));
            if let Some(alt) = toggle_rsz_variant(rest) {
                push(format!("https://appdata.chatwork.com/icon/{alt}"));
            }
            push(primary.clone());
            if let Some(alt) = toggle_rsz_variant(rest) {
                push(format!("https://appdata.chatwork.com/avatar/{alt}"));
            }
        } else {
            push(primary.clone());
            if !is_known_avatar_only_preset(rest) {
                if let Some(alt) = toggle_rsz_variant(rest) {
                    push(format!("https://appdata.chatwork.com/avatar/{alt}"));
                }
            }
        }
    } else if let Ok(parsed) = url::Url::parse(&primary) {
        let path_trimmed = parsed.path().trim_start_matches('/');
        if let Some(rest) = path_trimmed.strip_prefix("avatar/") {
            if is_group && !is_known_avatar_only_preset(rest) {
                push(format!("https://appdata.chatwork.com/icon/{rest}"));
            }
            push(primary.clone());
            push(format!("https://appdata.chatwork.com/avatar/{rest}"));
        } else if let Some(rest) = path_trimmed.strip_prefix("icon/") {
            push(primary.clone());
            push(format!("https://appdata.chatwork.com/icon/{rest}"));
            if !is_known_icon_only_preset(rest) {
                push(format!("https://appdata.chatwork.com/avatar/{rest}"));
            }
        } else {
            push(primary);
        }
    } else {
        push(primary);
    }

    out
}

/// Alias for `candidate_avatar_urls` for callers working specifically with room icons/avatars.
#[allow(dead_code)]
pub fn room_avatar_candidate_urls(raw_path: &str, base_url: &str, is_group: bool) -> Vec<String> {
    candidate_avatar_urls(raw_path, base_url, is_group)
}

/// Extract the first asset URL from `obj` across `keys`, unwrapping `{ value | url | src }`
/// wrappers and skipping empty / `"0"` / `"0/."` / non-asset placeholder values.
fn pick_asset_url(
    obj: &serde_json::Map<String, Value>,
    keys: &[&str],
    base_url: &str,
) -> String {
    pick_asset_url_with_kind(obj, keys, base_url, false)
}

fn pick_asset_url_with_kind(
    obj: &serde_json::Map<String, Value>,
    keys: &[&str],
    base_url: &str,
    is_group: bool,
) -> String {
    let mut saw_zero_group_placeholder = false;
    for &key in keys {
        if let Some(mut val) = obj.get(key) {
            for _ in 0..4 {
                if let Some(inner) = val.as_object() {
                    if let Some(next) = inner
                        .get("value")
                        .or_else(|| inner.get("url"))
                        .or_else(|| inner.get("src"))
                    {
                        val = next;
                        continue;
                    }
                }
                break;
            }
            let raw = value_to_string(val);
            if is_group && raw.trim() == "0" {
                // Keep scanning other keys (e.g. `ic: 0` alongside `ip: "ico_idea"` or `icon_preset: 8`)
                // before falling back to the default `ico_group.png` preset.
                saw_zero_group_placeholder = true;
                continue;
            }
            let resolved = resolve_chatwork_asset_url_with_kind(base_url, &raw, is_group);
            if !resolved.is_empty() {
                return resolved;
            }
        }
    }
    if is_group && saw_zero_group_placeholder {
        return "https://appdata.chatwork.com/icon/ico_group.png".to_string();
    }
    String::new()
}

/// Restrict URLs from untrusted JSON fields to Chatwork/KDDI HTTPS origins.
pub fn sanitize_chatwork_url(base_url: &str, raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let resolved = if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        trimmed.to_string()
    } else if trimmed.starts_with("//") {
        format!("https:{trimmed}")
    } else if trimmed.starts_with('/') {
        format!("{}{}", base_url.trim_end_matches('/'), trimmed)
    } else if trimmed.starts_with("gateway/") {
        format!("{}/{}", base_url.trim_end_matches('/'), trimmed)
    } else if trimmed.starts_with("avatar/") || trimmed.starts_with("icon/") {
        format!("https://appdata.chatwork.com/{trimmed}")
    } else {
        return String::new();
    };
    let Ok(parsed) = url::Url::parse(&resolved) else {
        return String::new();
    };
    if !matches!(parsed.scheme(), "https" | "http")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return String::new();
    }
    let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
        return String::new();
    };
    let trusted = ["chatwork.com", "kcw.kddi.ne.jp", "kcw.kddi.com"]
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")));
    if trusted {
        parsed.to_string()
    } else {
        String::new()
    }
}

// ── Core Domain DTOs ─────────────────────────────────────────────────────────

/// Build a validated Chatwork Web public profile URL (`https://www.chatwork.com/{chatwork_id}`)
/// from a user's `chatwork_id` (stripping an optional leading `@` and rejecting path traversal,
/// whitespace, slashes, query/fragment injection, or non-ASCII characters).
pub fn chatwork_profile_url(chatwork_id: &str) -> Option<String> {
    let trimmed = chatwork_id.trim();
    let clean = trimmed.strip_prefix('@').unwrap_or(trimmed).trim();
    if clean.is_empty()
        || clean == "."
        || clean.contains("..")
        || !clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return None;
    }
    Some(format!("https://www.chatwork.com/{clean}"))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Account {
    pub account_id: u64,
    pub name: String,
    #[serde(default)]
    pub chatwork_id: String,
    #[serde(default)]
    pub organization_id: u64,
    #[serde(default)]
    pub organization_name: String,
    #[serde(default)]
    pub department: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub introduction: String,
    #[serde(default)]
    pub mail: String,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub tel_organization: String,
    #[serde(default)]
    pub tel_extension: String,
    #[serde(default)]
    pub tel_mobile: String,
    #[serde(default)]
    pub facebook: String,
    #[serde(default)]
    pub twitter: String,
    #[serde(default)]
    pub skype: String,
    #[serde(default)]
    pub avatar_image_url: String,
    #[serde(default)]
    pub cover_image_url: String,
    /// Direct chat room ID with this account, if one exists.
    #[serde(default)]
    pub room_id: Option<u64>,
    #[serde(default)]
    pub is_bot: bool,
    #[serde(default)]
    pub is_deleted: bool,
    #[serde(default)]
    pub is_contact: bool,
}

/// Alias matching Chatwork's contacts directory (same profile shape as `Account`).
pub type Contact = Account;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "lowercase")]
pub enum RoomType {
    My,
    Direct,
    #[default]
    Group,
    Unknown,
}

impl RoomType {
    #[allow(dead_code)]
    pub fn from_value(v: &Value) -> Self {
        match unwrap_value(v) {
            Value::Number(n) => match n.as_i64() {
                Some(1) => Self::Group,
                Some(2) => Self::Direct,
                Some(3) => Self::My,
                _ => Self::Unknown,
            },
            Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "group" | "g" | "1" => Self::Group,
                "direct" | "d" | "2" => Self::Direct,
                "my" | "mychat" | "p" | "private" | "3" => Self::My,
                _ => Self::Unknown,
            },
            _ => Self::Unknown,
        }
    }

    pub fn from_explicit_string(v: &Value) -> Option<Self> {
        let Value::String(s) = unwrap_value(v) else {
            return None;
        };
        match s.trim().to_ascii_lowercase().as_str() {
            "group" | "g" => Some(Self::Group),
            "direct" | "d" => Some(Self::Direct),
            "my" | "mychat" | "p" | "private" => Some(Self::My),
            _ => None,
        }
    }

    #[allow(dead_code)]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::My => "my",
            Self::Direct => "direct",
            Self::Group => "group",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "lowercase")]
pub enum RoomRole {
    Admin,
    #[default]
    Member,
    Readonly,
}

impl RoomRole {
    /// Strict role string parser that rejects numeric strings like `"42"` (read message counts).
    pub fn try_from_str_strict(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "admin" | "administrator" => Some(Self::Admin),
            "member" | "normal" => Some(Self::Member),
            "readonly" | "read_only" | "read-only" | "ro" | "read" | "viewer" => {
                Some(Self::Readonly)
            }
            _ => None,
        }
    }

    pub fn from_str_tolerant(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "admin" | "administrator" | "1" => Self::Admin,
            "readonly" | "read_only" | "read-only" | "ro" | "read" | "viewer" | "3" => {
                Self::Readonly
            }
            _ => Self::Member,
        }
    }

    pub fn as_api_str(&self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Member => "member",
            Self::Readonly => "readonly",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct RoomMember {
    pub account_id: u64,
    pub role: RoomRole,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub chatwork_id: String,
    #[serde(default)]
    pub organization_name: String,
    #[serde(default)]
    pub department: String,
    #[serde(default)]
    pub avatar_image_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Room {
    pub room_id: u64,
    pub name: String,
    pub room_type: RoomType,
    pub role: RoomRole,
    #[serde(default)]
    pub sticky: bool,
    #[serde(default)]
    pub unread_num: u32,
    #[serde(default)]
    pub mention_num: u32,
    #[serde(default)]
    pub mytask_num: u32,
    #[serde(default)]
    pub message_num: u64,
    #[serde(default)]
    pub file_num: u32,
    #[serde(default)]
    pub task_num: u32,
    #[serde(default)]
    pub icon_path: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub last_update_time: i64,
    #[serde(default)]
    pub last_message_id: String,
    #[serde(default)]
    pub is_muted: bool,
    #[serde(default)]
    pub is_archived: bool,
    /// For direct chats, the peer's `account_id`.
    #[serde(default)]
    pub mate_account_id: Option<u64>,
    #[serde(default)]
    pub member_ids: Vec<u64>,
    #[serde(default)]
    pub members: HashMap<u64, RoomRole>,
    /// Canonical `account_id -> RoomRole` map parsed from `room_dat[rid].m` / `members` / `member_dat`.
    #[serde(default)]
    pub member_roles: HashMap<u64, RoomRole>,
    /// Preserves Chatwork server room ordering for THK Folder Tree sorting.
    #[serde(default)]
    pub server_index: usize,
    #[serde(default)]
    pub invite_link_enabled: bool,
    #[serde(default)]
    pub invite_link_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Reaction {
    pub reaction_type: String,
    pub count: u32,
    #[serde(default)]
    pub account_ids: Vec<u64>,
    #[serde(default)]
    pub reacted_by_me: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Message {
    pub message_id: String,
    pub room_id: u64,
    pub account_id: u64,
    pub body: String,
    pub send_time: i64,
    #[serde(default)]
    pub update_time: i64,
    #[serde(default)]
    pub reactions: Vec<Reaction>,
    #[serde(default)]
    pub is_deleted: bool,
    #[serde(default)]
    pub is_bookmarked: bool,
}

impl Message {
    pub fn is_edited(&self) -> bool {
        self.update_time > 0 && self.update_time != self.send_time
    }

    pub fn numeric_id(&self) -> u64 {
        self.message_id.parse::<u64>().unwrap_or(0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Category {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub room_ids: Vec<u64>,
    #[serde(default)]
    pub sort_order: usize,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    #[default]
    Open,
    Done,
}

impl TaskStatus {
    #[allow(dead_code)]
    pub fn from_value(v: &Value) -> Self {
        match unwrap_value(v) {
            Value::Bool(b) => if *b { Self::Done } else { Self::Open },
            Value::Number(n) => if n.as_i64().unwrap_or(0) == 1 { Self::Done } else { Self::Open },
            Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "done" | "1" | "true" | "completed" => Self::Done,
                _ => Self::Open,
            },
            _ => Self::Open,
        }
    }

    pub fn as_api_str(&self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Done => "done",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "lowercase")]
pub enum TaskLimitType {
    #[default]
    None,
    Date,
    Time,
}

impl TaskLimitType {
    #[allow(dead_code)]
    pub fn from_value(v: &Value) -> Self {
        match unwrap_value(v) {
            Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "date" | "1" => Self::Date,
                "time" | "2" => Self::Time,
                _ => Self::None,
            },
            Value::Number(n) => match n.as_i64() {
                Some(1) => Self::Date,
                Some(2) => Self::Time,
                _ => Self::None,
            },
            _ => Self::None,
        }
    }

    pub fn as_api_str(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Date => "date",
            Self::Time => "time",
        }
    }
}

/// Per-assignee membership inside a Chatwork multi-assignee task group (`result.groups[*].assignments`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct TaskGroupAssignment {
    pub task_id: u64,
    pub account_id: u64,
    #[serde(default)]
    pub status: TaskStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Task {
    pub task_id: u64,
    pub room_id: u64,
    pub account_id: u64,
    #[serde(default)]
    pub assigned_by_account_id: u64,
    #[serde(default)]
    pub message_id: Option<String>,
    pub body: String,
    #[serde(default)]
    pub limit_time: i64,
    #[serde(default)]
    pub limit_type: TaskLimitType,
    #[serde(default)]
    pub status: TaskStatus,
    #[serde(default)]
    pub done_time: i64,
    #[serde(default)]
    pub group_key: String,
    #[serde(default)]
    pub group_assignments: Vec<TaskGroupAssignment>,
}

impl Task {
    #[allow(dead_code)]
    pub fn is_overdue(&self, now_unix: i64) -> bool {
        self.status == TaskStatus::Open && self.limit_time > 0 && self.limit_time < now_unix
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct FileAttachment {
    pub file_id: u64,
    pub room_id: u64,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub account_id: u64,
    #[serde(default)]
    pub uploader_name: String,
    pub filename: String,
    #[serde(default)]
    pub mime_type: String,
    #[serde(default)]
    pub filesize: u64,
    #[serde(default)]
    pub upload_time: i64,
    #[serde(default)]
    pub download_url: String,
    #[serde(default)]
    pub preview_url: String,
    #[serde(default)]
    pub thumbnail_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Bookmark {
    pub bookmark_id: String,
    pub room_id: u64,
    pub message_id: String,
    #[serde(default)]
    pub account_id: u64,
    pub body: String,
    #[serde(default)]
    pub send_time: i64,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ContactRequest {
    pub request_id: u64,
    pub account_id: u64,
    pub name: String,
    #[serde(default)]
    pub chatwork_id: String,
    #[serde(default)]
    pub organization_name: String,
    #[serde(default)]
    pub department: String,
    #[serde(default)]
    pub avatar_image_url: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub is_incoming: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SearchResult {
    pub room_id: u64,
    pub message_id: String,
    #[serde(default)]
    pub account_id: u64,
    pub body: String,
    #[serde(default)]
    pub send_time: i64,
    #[serde(default)]
    pub highlight: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct InviteLinkInfo {
    pub enabled: bool,
    pub url: String,
    pub code: String,
    pub need_acceptance: bool,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct UnreadSummary {
    pub total_unread: u32,
    pub total_mentions: u32,
    pub my_tasks_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct WsConfig {
    pub url: Option<String>,
    pub token: Option<String>,
    pub last_update_time: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct PusherConfig {
    pub key: String,
    pub cluster: String,
    pub channel_name: String,
    pub event_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct InitLoadData {
    pub my_id: u64,
    pub my_profile: Account,
    pub rooms: Vec<Room>,
    pub contacts: HashMap<u64, Contact>,
    /// All accounts discovered across `contact_dat`, `account_dat`, `user_dat`, `member_dat`,
    /// `organization_dat`, `my_dat`, and inline room member profiles.
    #[serde(default)]
    pub accounts: HashMap<u64, Account>,
    pub categories: Vec<Category>,
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub bookmarks: Vec<Bookmark>,
    pub unread_summary: UnreadSummary,
    pub ws_config: WsConfig,
    #[serde(default)]
    pub raw_update_info: Value,
    #[serde(default)]
    pub initial_last_id: String,
    #[serde(default)]
    pub pusher: Option<PusherConfig>,
}

/// Incremental realtime update payload decoded from `get_update.php` or WebSocket push.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum UpdateEvent {
    NewMessage(Message),
    EditedMessage(Message),
    DeletedMessage {
        room_id: u64,
        message_id: String,
    },
    ReactionUpdated {
        room_id: u64,
        message_id: String,
        reactions: Vec<Reaction>,
    },
    RoomUpdated(Room),
    RoomRemoved {
        room_id: u64,
    },
    TaskUpdated(Task),
    TaskRemoved {
        room_id: u64,
        task_id: u64,
    },
    UnreadChanged {
        room_id: u64,
        unread_num: u32,
        mention_num: u32,
        mytask_num: u32,
    },
    CategoriesUpdated(Vec<Category>),
    ContactUpdated(Contact),
    SyncCursor {
        last_update_time: i64,
    },
}

/// Per-room compact dirty signal decoded from live Chatwork `/gateway/get_update.php`
/// (`result.update_info.room[<room_id>]`), matching Chatwork Web `index.js`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UpdateRoomSignal {
    pub room_id: u64,
    /// `i` truthy: room info / new message / unread / read state changed.
    pub info_changed: bool,
    /// `lt`: latest room update Unix timestamp (`0` if omitted).
    pub last_update_time: i64,
    /// `a` truthy: room added / joined.
    pub added: bool,
    /// `rd` truthy && `!added`: room deleted / left.
    pub removed: bool,
    /// `s` present (including `0`/`false` unpin) or `p`/`d`/`m`/`team` truthy.
    pub meta_or_pin_changed: bool,
    /// `t`/`tc`/`te`/`td` truthy: tasks created, status-changed, edited, or deleted.
    pub tasks_changed: bool,
    /// `cd`: deleted message IDs.
    pub deleted_msg_ids: Vec<String>,
    /// `ce`: edited message IDs.
    pub edited_msg_ids: Vec<String>,
    /// `reaction`: message IDs whose reactions changed.
    pub reaction_msg_ids: Vec<String>,
    /// `received_mention.add`: newly received `@TO` mention message IDs.
    pub mention_msg_ids: Vec<String>,
}

/// Top-level compact signals decoded from live Chatwork `/gateway/get_update.php`
/// (`result.update_info`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UpdateInfoSignals {
    pub room_signals: Vec<UpdateRoomSignal>,
    pub categories_changed: bool,
    pub contacts_changed: bool,
}

// ── Schema-Tolerant Parsers for Chatwork Gateway JSON ────────────────────────

/// Parse a Chatwork `/gateway/init_load.php` JSON payload into `InitLoadData`.
pub fn parse_init_load(raw: &Value, fallback_my_id: u64, base_url: &str) -> InitLoadData {
    let result = raw.get("result").unwrap_or(raw);
    let obj = result.as_object();

    let my_id = obj
        .and_then(|o| pick_u64(o, &["myid", "my_id", "account_id"]))
        .filter(|&id| id > 0)
        .unwrap_or(fallback_my_id);

    // 1. Parse all account/contact maps (`contact_dat`, `account_dat`, `user_dat`, `member_dat`,
    // `organization_dat`, `my_dat`, etc.) into a unified map.
    let mut contacts = HashMap::new();
    for key in [
        "contact_dat",
        "contacts",
        "account_dat",
        "accounts",
        "users",
        "user_dat",
        "member_dat",
        "organization_dat",
        "org_dat",
    ] {
        if let Some(val) = result.get(key) {
            parse_accounts_into(
                val,
                base_url,
                key == "contact_dat" || key == "contacts",
                &mut contacts,
            );
        }
    }
    for key in ["my_account", "my_profile", "my_dat", "account_info"] {
        if let Some(my_info) = result.get(key) {
            if let Some(acc) = parse_account(my_info, Some(my_id), base_url, false) {
                contacts
                    .entry(acc.account_id)
                    .and_modify(|existing| merge_account(existing, &acc))
                    .or_insert(acc);
            }
        }
    }
    // Also collect any inline member profile objects embedded inside `room_dat[*].{m, members, member_dat}`.
    if let Some(room_map) = result
        .get("room_dat")
        .or_else(|| result.get("rooms"))
        .and_then(Value::as_object)
    {
        for rval in room_map.values() {
            if let Some(robj) = rval.as_object() {
                for mkey in ["member_dat", "members", "member_list", "m"] {
                    if let Some(mv) = robj.get(mkey) {
                        extract_inline_member_accounts(mv, base_url, &mut contacts);
                    }
                }
            }
        }
    }
    let accounts = contacts.clone();

    let my_profile = contacts.get(&my_id).cloned().unwrap_or_else(|| Account {
        account_id: my_id,
        name: format!("User {my_id}"),
        ..Default::default()
    });
    let my_room_id = obj
        .and_then(|o| pick_u64(o, &["my_room_id", "my_rid"]))
        .filter(|&id| id > 0)
        .or(my_profile.room_id);

    // Collect top-level pinned/sticky & muted room ID sets if provided separately from room_dat.
    const PIN_KEYS: &[&str] = &[
        "pin_list",
        "sticky_list",
        "favorite_room_list",
        "pin_room_list",
        "room_sticky",
        "room_pin_list",
        "pin_room_dat",
        "sticky_room_list",
        "pin",
        "sticky",
        "favorite_rooms",
    ];
    let mut pinned_rooms = HashSet::new();
    for &key in PIN_KEYS {
        if let Some(val) = result.get(key) {
            collect_room_id_flags(val, &mut pinned_rooms);
        }
    }
    for container_key in ["setting_dat", "my_dat", "my_status"] {
        if let Some(sub) = result.get(container_key) {
            for &key in PIN_KEYS {
                if let Some(val) = sub.get(key) {
                    collect_room_id_flags(val, &mut pinned_rooms);
                }
            }
        }
    }

    let mut muted_rooms = HashSet::new();
    for key in ["mute_list", "muted_room_list", "room_mute"] {
        if let Some(val) = result.get(key) {
            collect_room_id_flags(val, &mut muted_rooms);
        }
    }
    if let Some(setting_mute) = result.get("setting_dat").and_then(|s| s.get("mute")) {
        collect_room_id_flags(setting_mute, &mut muted_rooms);
    }

    // 2. Parse rooms (`room_dat` / `rooms`)
    let mut rooms = Vec::new();
    if let Some(room_val) = result.get("room_dat").or_else(|| result.get("rooms")) {
        rooms = parse_rooms_with_context(
            room_val,
            my_id,
            my_room_id,
            &contacts,
            &pinned_rooms,
            &muted_rooms,
            base_url,
        );
    }

    // 3. Parse categories from ALL known Chatwork `init_load.php` locations.
    let mut categories = extract_init_load_categories(raw, result);
    if categories.is_empty() {
        if let Some(room_dat) = result.get("room_dat").or_else(|| result.get("rooms")) {
            if let Some(cat_val) = room_dat.get("category_dat").or_else(|| room_dat.get("categories")) {
                categories = parse_categories(cat_val);
            }
        }
    }

    // 4. Parse tasks (`task_dat` / `my_task_dat` / `task_list` / `tasks` + per-room `room_dat[*].task_dat`)
    let mut tasks = Vec::new();
    let mut seen_tasks = HashSet::new();
    for key in ["task_dat", "my_task_dat", "task_list", "my_tasks", "tasks"] {
        if let Some(task_val) = result.get(key) {
            for task in parse_tasks(task_val, None) {
                if seen_tasks.insert(task.task_id) {
                    tasks.push(task);
                }
            }
        }
    }
    if let Some(room_map) = result
        .get("room_dat")
        .or_else(|| result.get("rooms"))
        .and_then(Value::as_object)
    {
        for (rid_str, rval) in room_map {
            let rid = rid_str.parse::<u64>().ok();
            if let Some(td) = rval.get("task_dat").or_else(|| rval.get("tasks")) {
                for task in parse_tasks(td, rid) {
                    if seen_tasks.insert(task.task_id) {
                        tasks.push(task);
                    }
                }
            }
        }
    }

    // 4b. Parse bookmarks if included in `init_load.php` (`bookmark_dat` / `bookmark_list` / `bookmarks`)
    let bookmarks = parse_bookmarks(raw);

    // 5. Compute unread summary
    let mut total_unread: u32 = 0;
    let mut total_mentions: u32 = 0;
    let mut my_tasks_count: u32 = 0;
    for room in &rooms {
        if !room.is_muted && !room.is_archived {
            total_unread = total_unread.saturating_add(room.unread_num);
            total_mentions = total_mentions.saturating_add(room.mention_num);
        }
        my_tasks_count = my_tasks_count.saturating_add(room.mytask_num);
    }
    if my_tasks_count == 0 && !tasks.is_empty() {
        my_tasks_count = tasks
            .iter()
            .filter(|t| t.account_id == my_id && t.status == TaskStatus::Open)
            .count() as u32;
    }

    // 6. WebSocket, Pusher & update cursor metadata
    let raw_update_info = result.get("update_info").cloned().unwrap_or(Value::Null);
    let initial_last_id = obj
        .map(|o| pick_str(o, &["last_id"]))
        .filter(|s| !s.is_empty() && s != "0")
        .or_else(|| {
            raw_update_info
                .as_object()
                .map(|o| pick_str(o, &["last_id"]))
                .filter(|s| !s.is_empty() && s != "0")
        })
        .unwrap_or_default();

    let pusher = result
        .get("pusher")
        .and_then(Value::as_object)
        .and_then(|o| {
            let key = pick_str(o, &["key", "app_key"]);
            let channel_name = pick_str(o, &["channel_name", "channel"]);
            if key.is_empty() || channel_name.is_empty() {
                return None;
            }
            let cluster = pick_str(o, &["cluster"]);
            let event_name = pick_str(o, &["event_name", "event"]);
            Some(PusherConfig {
                key,
                cluster: if cluster.is_empty() {
                    "chatwork".to_string()
                } else {
                    cluster
                },
                channel_name,
                event_name: if event_name.is_empty() {
                    "update".to_string()
                } else {
                    event_name
                },
            })
        });

    let last_update_time = obj
        .and_then(|o| pick_i64(o, &["last_update_time", "update_time", "lt", "server_time"]))
        .or_else(|| {
            raw_update_info
                .as_object()
                .and_then(|o| pick_i64(o, &["last_update_time", "update_time", "lt", "num"]))
        })
        .unwrap_or(0);

    let ws_obj = result
        .get("ws_config")
        .or_else(|| result.get("websocket"))
        .or_else(|| result.get("push"))
        .and_then(Value::as_object);
    let ws_config = WsConfig {
        url: ws_obj
            .map(|o| pick_str(o, &["url", "endpoint", "ws_url"]))
            .filter(|s| !s.is_empty()),
        token: ws_obj
            .map(|o| pick_str(o, &["token", "auth_token", "ticket"]))
            .filter(|s| !s.is_empty()),
        last_update_time,
    };

    InitLoadData {
        my_id,
        my_profile,
        rooms,
        contacts,
        accounts,
        categories,
        tasks,
        bookmarks,
        unread_summary: UnreadSummary {
            total_unread,
            total_mentions,
            my_tasks_count,
        },
        ws_config,
        raw_update_info,
        initial_last_id,
        pusher,
    }
}

fn extract_init_load_categories(raw: &Value, result: &Value) -> Vec<Category> {
    const CATEGORY_KEYS: &[&str] = &[
        "category_dat",
        "category_list",
        "custom_category_dat",
        "custom_category_list",
        "custom_categories",
        "room_category_dat",
        "room_category_list",
        "categories",
        "filter_dat",
        "room_filter_dat",
    ];
    const SUB_CONTAINERS: &[&str] = &["my_dat", "setting_dat", "settings", "user_setting"];

    let scan_known_then_dynamic = |container: &Value| -> Option<Vec<Category>> {
        for &key in CATEGORY_KEYS {
            if let Some(cat_val) = container.get(key) {
                let parsed = parse_categories(cat_val);
                if !parsed.is_empty() {
                    return Some(parsed);
                }
            }
        }
        if let Some(map) = container.as_object() {
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                if lower.contains("category") || lower.contains("cat_dat") {
                    let parsed = parse_categories(v);
                    if !parsed.is_empty() {
                        return Some(parsed);
                    }
                }
            }
        }
        None
    };

    if let Some(found) = scan_known_then_dynamic(result) {
        return found;
    }
    for &container_key in SUB_CONTAINERS {
        if let Some(sub) = result.get(container_key) {
            if let Some(found) = scan_known_then_dynamic(sub) {
                return found;
            }
        }
    }
    if !std::ptr::eq(raw, result) {
        if let Some(found) = scan_known_then_dynamic(raw) {
            return found;
        }
    }
    Vec::new()
}

pub fn parse_accounts_into(
    val: &Value,
    base_url: &str,
    mark_contact: bool,
    out: &mut HashMap<u64, Account>,
) {
    match val {
        Value::Object(map) => {
            for (key, entry) in map {
                let fallback_id = key.parse::<u64>().ok();
                if let Some(acc) = parse_account(entry, fallback_id, base_url, mark_contact) {
                    out.entry(acc.account_id)
                        .and_modify(|existing| merge_account(existing, &acc))
                        .or_insert(acc);
                }
            }
        }
        Value::Array(arr) => {
            for entry in arr {
                if let Some(acc) = parse_account(entry, None, base_url, mark_contact) {
                    out.entry(acc.account_id)
                        .and_modify(|existing| merge_account(existing, &acc))
                        .or_insert(acc);
                }
            }
        }
        _ => {}
    }
}

fn merge_account(dst: &mut Account, src: &Account) {
    if dst.name.is_empty() && !src.name.is_empty() {
        dst.name = src.name.clone();
    }
    if dst.chatwork_id.is_empty() && !src.chatwork_id.is_empty() {
        dst.chatwork_id = src.chatwork_id.clone();
    }
    if dst.organization_id == 0 && src.organization_id > 0 {
        dst.organization_id = src.organization_id;
    }
    if dst.organization_name.is_empty() && !src.organization_name.is_empty() {
        dst.organization_name = src.organization_name.clone();
    }
    if dst.department.is_empty() && !src.department.is_empty() {
        dst.department = src.department.clone();
    }
    if dst.title.is_empty() && !src.title.is_empty() {
        dst.title = src.title.clone();
    }
    if dst.url.is_empty() && !src.url.is_empty() {
        dst.url = src.url.clone();
    }
    if dst.introduction.is_empty() && !src.introduction.is_empty() {
        dst.introduction = src.introduction.clone();
    }
    if dst.mail.is_empty() && !src.mail.is_empty() {
        dst.mail = src.mail.clone();
    }
    if dst.address.is_empty() && !src.address.is_empty() {
        dst.address = src.address.clone();
    }
    if dst.tel_organization.is_empty() && !src.tel_organization.is_empty() {
        dst.tel_organization = src.tel_organization.clone();
    }
    if dst.tel_extension.is_empty() && !src.tel_extension.is_empty() {
        dst.tel_extension = src.tel_extension.clone();
    }
    if dst.tel_mobile.is_empty() && !src.tel_mobile.is_empty() {
        dst.tel_mobile = src.tel_mobile.clone();
    }
    if dst.facebook.is_empty() && !src.facebook.is_empty() {
        dst.facebook = src.facebook.clone();
    }
    if dst.twitter.is_empty() && !src.twitter.is_empty() {
        dst.twitter = src.twitter.clone();
    }
    if dst.skype.is_empty() && !src.skype.is_empty() {
        dst.skype = src.skype.clone();
    }
    if !src.avatar_image_url.is_empty()
        && (dst.avatar_image_url.is_empty()
            || (is_default_user_avatar_url(&dst.avatar_image_url)
                && !is_default_user_avatar_url(&src.avatar_image_url)))
    {
        dst.avatar_image_url = src.avatar_image_url.clone();
    }
    if dst.cover_image_url.is_empty() && !src.cover_image_url.is_empty() {
        dst.cover_image_url = src.cover_image_url.clone();
    }
    if dst.room_id.is_none() && src.room_id.is_some() {
        dst.room_id = src.room_id;
    }
    dst.is_contact |= src.is_contact;
}

/// Resolve a Chatwork profile cover path (`cv` / `cover_image_url`) to a full HTTPS CDN URL.
pub fn resolve_chatwork_cover_url(base_url: &str, raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "0" || trimmed.eq_ignore_ascii_case("null") {
        return String::new();
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") || trimmed.starts_with("//")
    {
        return sanitize_chatwork_url(base_url, trimmed);
    }
    if trimmed.starts_with('/') {
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("/cover/") {
            return format!("https://appdata.chatwork.com{trimmed}");
        }
        return sanitize_chatwork_url(base_url, trimmed);
    }
    if trimmed.starts_with("cover/") {
        return format!("https://appdata.chatwork.com/{trimmed}");
    }
    format!("https://appdata.chatwork.com/cover/{trimmed}")
}

pub fn parse_account(
    raw: &Value,
    fallback_id: Option<u64>,
    base_url: &str,
    mark_contact: bool,
) -> Option<Account> {
    let obj = raw.as_object()?;
    let account_id =
        pick_u64(obj, &["account_id", "aid", "id", "user_id", "identity"]).or(fallback_id)?;
    if account_id == 0 {
        return None;
    }
    let name = pick_str(obj, &["name", "nm", "nickname", "display_name"]);
    let chatwork_id = pick_str(obj, &["chatwork_id", "cwid", "cw_id"]);
    let is_deleted = pick_bool(obj, &["is_deleted", "deleted"]).unwrap_or(false);
    let mut avatar_image_url = pick_asset_url(
        obj,
        &[
            "avatar_image_url",
            "avatar_image_src",
            "avatar_src",
            "av",
            "avatar",
            "avatar_url",
            "icon_path",
            "ip",
            "ic",
            "icon",
            "i",
        ],
        base_url,
    );
    let mut has_explicit_avatar_key = [
        "avatar_image_url",
        "avatar_image_src",
        "avatar_src",
        "av",
        "avatar",
        "avatar_url",
    ]
    .iter()
    .any(|k| obj.contains_key(*k));
    if avatar_image_url.is_empty() {
        if let Some(profile_obj) = obj.get("profile").and_then(Value::as_object) {
            has_explicit_avatar_key |= [
                "profileImage",
                "profile_image",
                "avatar",
                "avatar_image_src",
                "av",
            ]
            .iter()
            .any(|k| profile_obj.contains_key(*k));
            avatar_image_url = pick_asset_url(
                profile_obj,
                &["profileImage", "profile_image", "avatar", "avatar_image_src", "av"],
                base_url,
            );
        }
    }
    if avatar_image_url.is_empty()
        && (has_explicit_avatar_key || !name.is_empty() || !chatwork_id.is_empty() || is_deleted)
    {
        avatar_image_url = default_user_avatar_url(account_id, is_deleted);
    }
    let room_id = pick_u64(obj, &["room_id", "rid"]).filter(|&id| id > 0);
    let is_contact = mark_contact || pick_bool(obj, &["is_contact", "contact"]).unwrap_or(false);

    let cover_raw = pick_str(obj, &["cover_image_url", "cv", "cover"]);
    let cover_image_url = resolve_chatwork_cover_url(base_url, &cover_raw);

    Some(Account {
        account_id,
        name,
        chatwork_id,
        organization_id: pick_u64(obj, &["organization_id", "gid", "oid", "org_id"]).unwrap_or(0),
        organization_name: pick_str(obj, &["organization_name", "onm", "org_name", "orgname"]),
        department: pick_str(obj, &["department", "dp", "dept"]),
        title: pick_str(obj, &["title", "tt", "tl"]),
        url: pick_str(obj, &["url"]),
        introduction: pick_str(obj, &["introduction", "intro"]),
        mail: pick_str(obj, &["mail", "email"]),
        address: pick_str(obj, &["address", "ad"]),
        tel_organization: pick_str(obj, &["tel_organization", "otel"]),
        tel_extension: pick_str(obj, &["tel_extension", "etel"]),
        tel_mobile: pick_str(obj, &["tel_mobile", "mtel"]),
        facebook: pick_str(obj, &["facebook", "fb"]),
        twitter: pick_str(obj, &["twitter", "tw"]),
        skype: pick_str(obj, &["skype", "sp"]),
        avatar_image_url,
        cover_image_url,
        room_id,
        is_bot: pick_bool(obj, &["is_bot", "bot"]).unwrap_or(false),
        is_deleted,
        is_contact,
    })
}

fn collect_room_id_flags(val: &Value, out: &mut HashSet<u64>) {
    match val {
        Value::Array(arr) => {
            for item in arr {
                if let Some(rid) = value_to_u64(item).filter(|&id| id > 0) {
                    out.insert(rid);
                }
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                if let Ok(rid) = k.parse::<u64>() {
                    if rid > 0 && value_to_bool(v).unwrap_or(true) {
                        out.insert(rid);
                    }
                }
            }
        }
        _ => {}
    }
}

fn value_to_strict_flag(value: &Value) -> Option<bool> {
    match unwrap_value(value) {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => match n.as_i64() {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None, // Reject counts like `s: 450` from being misread as boolean `true`!
        },
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" => Some(true),
            "0" | "false" | "no" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn pick_strict_flag(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<bool> {
    for &key in keys {
        if let Some(val) = obj.get(key) {
            if let Some(b) = value_to_strict_flag(val) {
                return Some(b);
            }
        }
    }
    None
}

fn is_canceled_room_value(obj: &serde_json::Map<String, Value>) -> bool {
    if pick_strict_flag(obj, &["deleted", "is_deleted", "removed"]).unwrap_or(false) {
        return true;
    }
    for key in ["type", "room_type", "tp", "status", "s"] {
        if let Some(Value::String(s)) = obj.get(key).map(unwrap_value) {
            let lower = s.trim().to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "canceled" | "cancelled" | "created" | "uncreateddirect" | "deleted"
            ) {
                return true;
            }
        }
    }
    false
}

#[allow(dead_code)]
pub fn parse_rooms(
    raw: &Value,
    my_id: u64,
    contacts: &HashMap<u64, Account>,
    base_url: &str,
) -> Vec<Room> {
    let empty_set = HashSet::new();
    let my_room_id = contacts.get(&my_id).and_then(|c| c.room_id);
    parse_rooms_with_context(raw, my_id, my_room_id, contacts, &empty_set, &empty_set, base_url)
}

fn parse_rooms_with_context(
    raw: &Value,
    my_id: u64,
    my_room_id: Option<u64>,
    contacts: &HashMap<u64, Account>,
    pinned_rooms: &HashSet<u64>,
    muted_rooms: &HashSet<u64>,
    base_url: &str,
) -> Vec<Room> {
    // Reverse lookup `direct_room_id -> peer contact` from `contact_dat[*].rid`.
    let mut contact_by_room: HashMap<u64, &Account> = HashMap::new();
    for acc in contacts.values() {
        if acc.account_id != my_id {
            if let Some(rid) = acc.room_id.filter(|&id| id > 0) {
                contact_by_room.entry(rid).or_insert(acc);
            }
        }
    }

    let mut rooms = Vec::new();
    let from_object = matches!(raw, Value::Object(_));
    match raw {
        Value::Object(map) => {
            for (idx, (key, entry)) in map.iter().enumerate() {
                let fallback_id = key.parse::<u64>().ok();
                if let Some(room) = parse_room_with_context(
                    entry,
                    fallback_id,
                    idx,
                    my_id,
                    my_room_id,
                    contacts,
                    &contact_by_room,
                    pinned_rooms,
                    muted_rooms,
                    base_url,
                ) {
                    rooms.push(room);
                }
            }
        }
        Value::Array(arr) => {
            for (idx, entry) in arr.iter().enumerate() {
                if let Some(room) = parse_room_with_context(
                    entry,
                    None,
                    idx,
                    my_id,
                    my_room_id,
                    contacts,
                    &contact_by_room,
                    pinned_rooms,
                    muted_rooms,
                    base_url,
                ) {
                    rooms.push(room);
                }
            }
        }
        _ => {}
    }

    // `serde_json::Map` is a BTreeMap (lexicographical room_id order), which scrambles the
    // sidebar unless sorted by real activity (`sticky DESC, last_update_time DESC, last_message_id DESC`).
    if from_object {
        rooms.sort_by(|a, b| {
            b.sticky
                .cmp(&a.sticky)
                .then_with(|| b.last_update_time.cmp(&a.last_update_time))
                .then_with(|| {
                    let b_mid = b.last_message_id.parse::<u64>().unwrap_or(0);
                    let a_mid = a.last_message_id.parse::<u64>().unwrap_or(0);
                    b_mid.cmp(&a_mid)
                })
                .then_with(|| b.room_id.cmp(&a.room_id))
        });
        for (idx, room) in rooms.iter_mut().enumerate() {
            room.server_index = idx;
        }
    }
    rooms
}

pub fn parse_room(
    raw: &Value,
    fallback_id: Option<u64>,
    server_index: usize,
    my_id: u64,
    contacts: &HashMap<u64, Account>,
    base_url: &str,
) -> Option<Room> {
    let mut contact_by_room: HashMap<u64, &Account> = HashMap::new();
    for acc in contacts.values() {
        if acc.account_id != my_id {
            if let Some(rid) = acc.room_id.filter(|&id| id > 0) {
                contact_by_room.entry(rid).or_insert(acc);
            }
        }
    }
    let empty_set = HashSet::new();
    let my_room_id = contacts.get(&my_id).and_then(|c| c.room_id);
    parse_room_with_context(
        raw,
        fallback_id,
        server_index,
        my_id,
        my_room_id,
        contacts,
        &contact_by_room,
        &empty_set,
        &empty_set,
        base_url,
    )
}

#[allow(clippy::too_many_arguments)]
fn parse_room_with_context(
    raw: &Value,
    fallback_id: Option<u64>,
    server_index: usize,
    my_id: u64,
    my_room_id: Option<u64>,
    contacts: &HashMap<u64, Account>,
    contact_by_room: &HashMap<u64, &Account>,
    pinned_rooms: &HashSet<u64>,
    muted_rooms: &HashSet<u64>,
    base_url: &str,
) -> Option<Room> {
    let obj = raw.as_object()?;
    let room_id = pick_u64(obj, &["room_id", "rid", "id", "identity"]).or(fallback_id)?;
    if room_id == 0 || is_canceled_room_value(obj) {
        return None;
    }

    // Members map (`m`: { "123": "admin", "456": "member" } or { "123": 1 }),
    // `members` / `member_dat` / `member_list`, or split `admin_ids` / `member_ids` / `readonly_ids`.
    // Note: in some Chatwork `room_dat` payloads `m` is an integer (`mention_num`), not a map!
    let mut members = HashMap::new();
    let mut member_ids = Vec::new();
    let mut seen_members = HashSet::new();
    let mut record_member = |aid: u64, role: RoomRole| {
        if aid == 0 {
            return;
        }
        members.entry(aid).or_insert(role);
        if seen_members.insert(aid) {
            member_ids.push(aid);
        }
    };
    for mkey in ["members", "member_dat", "member_list", "m"] {
        if let Some(m_val) = obj.get(mkey) {
            ingest_room_member_roles(m_val, &mut record_member);
        }
    }
    for (ids_key, role) in [
        ("admin_ids", RoomRole::Admin),
        ("member_ids", RoomRole::Member),
        ("readonly_ids", RoomRole::Readonly),
        ("admin", RoomRole::Admin),
        ("member", RoomRole::Member),
        ("readonly", RoomRole::Readonly),
    ] {
        if let Some(arr) = obj.get(ids_key).and_then(Value::as_array) {
            for item in arr {
                let aid = value_to_u64(item).or_else(|| {
                    item.as_object()
                        .and_then(|o| pick_u64(o, &["account_id", "aid", "id", "user_id"]))
                });
                if let Some(aid) = aid {
                    record_member(aid, role);
                }
            }
        }
    }
    drop(record_member);

    let mut name = pick_str(obj, &["name", "n", "room_name"]);
    let reverse_contact = contact_by_room.get(&room_id).copied();

    // Determine RoomType using structural truth first so numeric `t` (task count) or
    // varying numeric `tp` conventions can NEVER misclassify a room!
    let explicit_str_type = obj
        .get("type")
        .or_else(|| obj.get("room_type"))
        .or_else(|| obj.get("tp"))
        .or_else(|| obj.get("t"))
        .and_then(RoomType::from_explicit_string);

    let explicit_num_tp = obj
        .get("type")
        .or_else(|| obj.get("room_type"))
        .or_else(|| obj.get("tp"))
        .and_then(value_to_i64);

    // Detect peer account for direct chats (explicit field, reverse `contact_dat.rid`, or 2-member map).
    let mate_account_id = pick_u64(obj, &["mate", "mate_account_id", "aid", "account_id"])
        .filter(|&id| id > 0 && id != my_id)
        .or_else(|| reverse_contact.map(|c| c.account_id))
        .or_else(|| {
            if member_ids.len() == 2 && member_ids.contains(&my_id) {
                let other_id = member_ids.iter().copied().find(|&id| id != my_id)?;
                if name.is_empty()
                    || explicit_num_tp == Some(2)
                    || contacts
                        .get(&other_id)
                        .is_some_and(|c| !c.name.is_empty() && c.name == name)
                {
                    Some(other_id)
                } else {
                    None
                }
            } else {
                None
            }
        });

    let is_my_room = my_room_id == Some(room_id)
        || (member_ids.len() == 1 && member_ids[0] == my_id && name.is_empty());

    let is_mate_direct = mate_account_id.is_some_and(|mate_id| {
        member_ids.len() <= 2
            && (name.is_empty()
                || contacts
                    .get(&mate_id)
                    .is_some_and(|c| !c.name.is_empty() && c.name == name))
    });

    let room_type = if let Some(explicit) = explicit_str_type {
        explicit
    } else if is_my_room {
        RoomType::My
    } else if explicit_num_tp == Some(2) || reverse_contact.is_some() || is_mate_direct {
        RoomType::Direct
    } else if !name.is_empty() {
        // In Chatwork, custom-named rooms not matching a direct chat peer are Group rooms.
        RoomType::Group
    } else if member_ids.len() > 2 {
        RoomType::Group
    } else if mate_account_id.is_some() {
        RoomType::Direct
    } else if let Some(tp_num) = explicit_num_tp {
        match tp_num {
            2 => RoomType::Direct,
            3 => RoomType::My,
            1 => RoomType::Group,
            _ => RoomType::Group,
        }
    } else {
        RoomType::Group
    };

    // Role resolution: NEVER let stringified numeric `"r": "42"` (read message count)
    // short-circuit `members.get(&my_id)`!
    let mut role = obj
        .get("role")
        .and_then(|v| {
            let s = value_to_string(v);
            RoomRole::try_from_str_strict(&s).or_else(|| match s.trim() {
                "1" => Some(RoomRole::Admin),
                "2" => Some(RoomRole::Member),
                "3" => Some(RoomRole::Readonly),
                _ => None,
            })
        })
        .or_else(|| members.get(&my_id).copied())
        .or_else(|| {
            obj.get("r")
                .and_then(|v| RoomRole::try_from_str_strict(&value_to_string(v)))
        })
        .unwrap_or(RoomRole::Member);

    let is_archived = pick_strict_flag(obj, &["is_archived", "arch", "archived"]).unwrap_or(false);
    let has_readonly_flag = is_archived
        || pick_strict_flag(
            obj,
            &[
                "readonly",
                "read_only",
                "ro",
                "is_readonly",
                "is_read_only",
                "disable_post",
                "chat_disabled",
                "frozen",
                "is_frozen",
            ],
        ) == Some(true)
        || pick_strict_flag(obj, &["can_post", "can_chat", "writable", "postable"]) == Some(false);
    if has_readonly_flag {
        role = RoomRole::Readonly;
    }

    let is_group_room = room_type == RoomType::Group;
    let mut icon_path = pick_asset_url_with_kind(
        obj,
        &[
            "icon_path",
            "ip",
            "ic",
            "icon",
            "icon_preset",
            "i",
            "img",
            "room_icon",
            "icon_url",
            "avatar_image_url",
            "avatar_image_src",
            "av",
            "avatar",
        ],
        base_url,
        is_group_room,
    );
    // Support large numeric custom icon IDs (e.g. `ic: 1234567` / `icon_id: 1234567`);
    // group icons live under `/icon/` first (`candidate_avatar_urls` falls back to `/avatar/`).
    if icon_path.is_empty() {
        if let Some(icon_num) = pick_u64(obj, &["icon_id", "ic", "ip"]).filter(|&id| id >= 10_000) {
            icon_path = if is_group_room {
                format!("https://appdata.chatwork.com/icon/{icon_num}.rsz.png")
            } else {
                format!("https://appdata.chatwork.com/avatar/{icon_num}.rsz.png")
            };
        }
    }

    // Enrich Direct / MyChat names & avatars from contacts when server omits them, and
    // default Group rooms (or removed-contact Direct rooms) with no explicit icon to `ico_group.png`.
    if room_type == RoomType::Direct {
        let mate = mate_account_id
            .and_then(|id| contacts.get(&id))
            .or(reverse_contact);
        if let Some(mate) = mate {
            if name.is_empty() {
                name = mate.name.clone();
            }
            if icon_path.is_empty() {
                icon_path = mate.avatar_image_url.clone();
            }
            if icon_path.is_empty() && mate.is_deleted {
                icon_path = "https://appdata.chatwork.com/icon/ico_group.png".to_string();
            }
        } else if icon_path.is_empty() {
            // Removed/unknown direct-chat contact fallback (matches Chatwork Web `updateRoomData`).
            icon_path = "https://appdata.chatwork.com/icon/ico_group.png".to_string();
        }
    } else if room_type == RoomType::My {
        if name.is_empty() {
            name = "My Chat".to_string();
        }
        if icon_path.is_empty() {
            if let Some(me) = contacts.get(&my_id) {
                icon_path = me.avatar_image_url.clone();
            }
        }
    } else if room_type == RoomType::Group && icon_path.is_empty() {
        icon_path = "https://appdata.chatwork.com/icon/ico_group.png".to_string();
    }

    // Message / read / unread counts (handles all real Chatwork compact & verbose shapes):
    // - Verbose: `unread_num` / `unread` / `u` OR `message_num - read_num`
    // - Compact A: `s` = sum/total chats (>1), `r` = read count -> unread = `s - r`
    // - Compact B: `c` = total chats, `r` = read count -> unread = `c - r` (when `c >= r`)
    // - Compact C: `r` = total chats, `c` = read count (only when `c > 3`, avoiding room-type flag `c` in 0..=3!)
    let s_num = obj.get("s").and_then(value_to_u64);
    let r_num = obj
        .get("r")
        .filter(|v| !matches!(unwrap_value(v), Value::String(_)))
        .and_then(value_to_u64);
    let c_num = obj.get("c").and_then(value_to_u64);

    let explicit_msg_num = pick_u64(obj, &["message_num", "msg_num", "chat_num"]);
    let explicit_read_num = pick_u64(obj, &["read_num"]);

    let (message_num, computed_unread) = if let (Some(total), Some(read)) = (explicit_msg_num, explicit_read_num) {
        (total, total.saturating_sub(read).min(u32::MAX as u64) as u32)
    } else if let (Some(sum), Some(read)) = (s_num, r_num) {
        if sum >= read && (sum > 1 || c_num.is_none()) {
            (sum, sum.saturating_sub(read).min(u32::MAX as u64) as u32)
        } else if let Some(c) = c_num {
            if c >= read {
                (c, c.saturating_sub(read).min(u32::MAX as u64) as u32)
            } else if c > 3 {
                (read, read.saturating_sub(c).min(u32::MAX as u64) as u32)
            } else {
                (read, 0)
            }
        } else {
            (sum.max(read), 0)
        }
    } else if let (Some(c), Some(read)) = (c_num, r_num) {
        if c >= read {
            (c, c.saturating_sub(read).min(u32::MAX as u64) as u32)
        } else if c > 3 {
            (read, read.saturating_sub(c).min(u32::MAX as u64) as u32)
        } else {
            (read, 0)
        }
    } else {
        (explicit_msg_num.or(s_num).or(c_num).or(r_num).unwrap_or(0), 0)
    };

    let unread_num = pick_u32(obj, &["unread_num", "unread", "u"]).unwrap_or(computed_unread);

    // `m` can be an integer mention count OR a members map; only read `m` as mention_num when numeric.
    let m_as_num = obj
        .get("m")
        .filter(|v| matches!(unwrap_value(v), Value::Number(_)))
        .and_then(value_to_u32);
    let mention_num = pick_u32(obj, &["mention_num", "mn", "mention"])
        .or(m_as_num)
        .unwrap_or(0);

    // `t` in real Chatwork `room_dat` is mytask_num when numeric (not room_type).
    let t_as_num = obj
        .get("t")
        .filter(|v| matches!(unwrap_value(v), Value::Number(_)))
        .and_then(value_to_u32);
    let mytask_num = pick_u32(obj, &["mytask_num", "mt", "mytask"])
        .or(t_as_num)
        .unwrap_or(0);

    // Sticky / Pinned:
    // On live Chatwork `room_dat[rid]`, `s` is the sole sticky/pin flag (`1` when pinned,
    // omitted or `0` otherwise) and `c` is always the room's total message count (`chat_num`).
    // Keep the legacy heuristic for synthetic `{ "s": 1, "r": 0 }` payloads that omit both `c`
    // and `message_num` so 1-message unread rooms in legacy fixtures are never mispinned.
    let s_is_sticky = match obj.get("s").map(unwrap_value) {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::Number(n)) => match n.as_i64() {
            Some(0) => Some(false),
            Some(1) => {
                if explicit_msg_num.is_some()
                    || c_num.is_some()
                    || r_num.is_some_and(|r| r > 1)
                {
                    Some(true)
                } else {
                    Some(false)
                }
            }
            _ => None,
        },
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "0" | "false" | "no" => Some(false),
            "true" | "yes" => Some(true),
            "1" => {
                if explicit_msg_num.is_some()
                    || c_num.is_some()
                    || r_num.is_some_and(|r| r > 1)
                {
                    Some(true)
                } else {
                    Some(false)
                }
            }
            _ => None,
        },
        _ => None,
    };
    // NEVER include `"p"` here: in Chatwork's `room_dat[rid]`, `"p"` is `public` (group
    // invitation link enabled, 0|1), NOT pinned/sticky!
    let sticky = pinned_rooms.contains(&room_id)
        || pick_strict_flag(
            obj,
            &[
                "sticky",
                "pin",
                "pinned",
                "st",
                "pin_flg",
                "sticky_flg",
                "fav",
                "favorite",
            ],
        )
        .or(s_is_sticky)
        .unwrap_or(false);

    // Distinguish Unix timestamps (seconds / ms) vs 14+ digit Chatwork chat IDs in `lt`.
    // Note: `ln` in Chatwork `room_dat[rid]` is `link_name` (invitation link slug), not a timestamp.
    let mut last_message_id = pick_str(obj, &["last_message_id", "last_chat_id", "latest_chat_id"]);
    let raw_lt = pick_i64(obj, &["last_update_time", "updated_at", "lt"]).unwrap_or(0);
    let last_update_time = if raw_lt >= 10_000_000_000_000 {
        if last_message_id.is_empty() {
            last_message_id = raw_lt.to_string();
        }
        pick_i64(obj, &["last_update_time", "updated_at"])
            .filter(|&ts| ts > 0 && ts < 10_000_000_000_000)
            .map(|ts| if ts >= 1_000_000_000_000 { ts / 1000 } else { ts })
            .unwrap_or(0)
    } else if raw_lt >= 1_000_000_000_000 {
        raw_lt / 1000
    } else {
        raw_lt
    };

    let invite_info = extract_room_invite_link(obj, base_url);
    let invite_link_enabled = invite_info.enabled;
    let invite_link_url = if invite_info.url.is_empty() {
        None
    } else {
        Some(invite_info.url)
    };

    let is_muted = muted_rooms.contains(&room_id)
        || pick_strict_flag(obj, &["is_muted", "mute", "mu"]).unwrap_or(false);

    Some(Room {
        room_id,
        name,
        room_type,
        role,
        sticky,
        unread_num,
        mention_num,
        mytask_num,
        message_num,
        file_num: pick_u32(obj, &["file_num", "f"]).unwrap_or(0),
        task_num: pick_u32(obj, &["task_num", "tk"]).unwrap_or(mytask_num),
        icon_path,
        description: pick_str(obj, &["description", "d", "desc"]),
        last_update_time,
        last_message_id,
        is_muted,
        is_archived,
        mate_account_id,
        member_ids,
        member_roles: members.clone(),
        members,
        server_index,
        invite_link_enabled,
        invite_link_url,
    })
}

fn normalize_invite_link_url_and_code(raw: &str, base_url: &str) -> (String, String) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (String::new(), String::new());
    }
    let origin = {
        let b = base_url.trim().trim_end_matches('/');
        if b.is_empty() {
            "https://www.chatwork.com"
        } else {
            b
        }
    };
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        let code = trimmed
            .rsplit("/g/")
            .next()
            .filter(|seg| *seg != trimmed)
            .map(|seg| {
                seg.split(['?', '#'])
                    .next()
                    .unwrap_or("")
                    .trim_matches('/')
                    .to_string()
            })
            .unwrap_or_default();
        return (trimmed.to_string(), code);
    }
    if trimmed.starts_with("//") {
        let full = format!("https:{trimmed}");
        return normalize_invite_link_url_and_code(&full, origin);
    }
    let stripped = trimmed.trim_start_matches('/');
    let slug = stripped
        .strip_prefix("g/")
        .unwrap_or(stripped)
        .trim_matches('/')
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    if slug.is_empty() {
        return (String::new(), String::new());
    }
    (format!("{origin}/g/{slug}"), slug.to_string())
}

/// Extract Chatwork room invitation-link settings (`link`, `link_code`, `link_name`/`ln`,
/// `public`/`p`, `public_description`/`pd`, `join_need_accept`/`ja`, plus legacy
/// `invite_link_url`/`ln_url`/`ln_on`) from a room object, normalizing bare slugs to
/// `https://.../g/{code}`.
pub fn extract_room_invite_link(
    obj: &serde_json::Map<String, Value>,
    base_url: &str,
) -> InviteLinkInfo {
    let explicit_url = pick_str(obj, &["invite_link_url", "ln_url", "url"]);
    let explicit_code = pick_str(obj, &["link_code", "link_name", "ln", "code"]);
    let raw_link_slug_or_url = obj
        .get("link")
        .filter(|v| value_to_strict_flag(v).is_none())
        .map(value_to_string)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    let (url, inferred_code) = if !explicit_url.is_empty() {
        normalize_invite_link_url_and_code(&explicit_url, base_url)
    } else if !explicit_code.is_empty() {
        normalize_invite_link_url_and_code(&explicit_code, base_url)
    } else if !raw_link_slug_or_url.is_empty() {
        normalize_invite_link_url_and_code(&raw_link_slug_or_url, base_url)
    } else {
        (String::new(), String::new())
    };

    let code = if !explicit_code.is_empty()
        && !explicit_code.starts_with("http://")
        && !explicit_code.starts_with("https://")
    {
        explicit_code
            .trim()
            .trim_start_matches('/')
            .strip_prefix("g/")
            .unwrap_or(explicit_code.trim().trim_start_matches('/'))
            .trim_matches('/')
            .to_string()
    } else {
        inferred_code
    };

    let enabled = pick_strict_flag(obj, &["invite_link_enabled", "ln_on", "public", "p"])
        .or_else(|| obj.get("link").and_then(value_to_strict_flag))
        .unwrap_or(!url.is_empty());

    let need_acceptance =
        pick_strict_flag(obj, &["join_need_accept", "ja", "need_acceptance", "need_accept"])
            .unwrap_or(false);

    let description = pick_str(
        obj,
        &[
            "public_description",
            "pd",
            "link_description",
            "invite_description",
        ],
    );

    InviteLinkInfo {
        enabled,
        url,
        code,
        need_acceptance,
        description,
    }
}

fn extract_role_from_value(val: &Value) -> RoomRole {
    if let Some(obj) = val.as_object() {
        let raw_role = pick_str(obj, &["role", "r", "type", "permission"]);
        if !raw_role.is_empty() {
            return RoomRole::from_str_tolerant(&raw_role);
        }
    }
    RoomRole::from_str_tolerant(&value_to_string(val))
}

fn ingest_room_member_roles<F: FnMut(u64, RoomRole)>(m_val: &Value, record: &mut F) {
    match m_val {
        Value::Object(map) => {
            for (aid_str, role_val) in map {
                if let Ok(aid) = aid_str.parse::<u64>() {
                    if aid > 0 {
                        record(aid, extract_role_from_value(role_val));
                    }
                } else if let Some(mo) = role_val.as_object() {
                    if let Some(aid) = pick_u64(mo, &["account_id", "aid", "id", "user_id"]) {
                        if aid > 0 {
                            record(aid, extract_role_from_value(role_val));
                        }
                    }
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                if let Some(aid) = value_to_u64(item) {
                    if aid > 0 {
                        record(aid, RoomRole::Member);
                    }
                } else if let Some(mo) = item.as_object() {
                    if let Some(aid) = pick_u64(mo, &["account_id", "aid", "id", "user_id"]) {
                        if aid > 0 {
                            record(aid, extract_role_from_value(item));
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

fn extract_inline_member_accounts(
    val: &Value,
    base_url: &str,
    out: &mut HashMap<u64, Account>,
) {
    let mut maybe_ingest = |fallback_id: Option<u64>, entry: &Value| {
        let Some(obj) = entry.as_object() else {
            return;
        };
        let has_profile = obj.contains_key("name")
            || obj.contains_key("nm")
            || obj.contains_key("nickname")
            || obj.contains_key("av")
            || obj.contains_key("avatar")
            || obj.contains_key("avatar_image_url")
            || obj.contains_key("avatar_image_src");
        if !has_profile {
            return;
        }
        if let Some(acc) = parse_account(entry, fallback_id, base_url, false) {
            if !acc.name.is_empty() || !acc.avatar_image_url.is_empty() {
                out.entry(acc.account_id)
                    .and_modify(|existing| merge_account(existing, &acc))
                    .or_insert(acc);
            }
        }
    };
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                maybe_ingest(k.parse::<u64>().ok(), v);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                maybe_ingest(None, item);
            }
        }
        _ => {}
    }
}

/// Extract all account profiles embedded inside a gateway response (e.g., `load_chat.php`
/// `result.account_dat`, `contact_dat`, `user_dat`, `member_dat`, plus any inline sender
/// fields carried on `chat_list` messages or `file_dat` entries).
pub fn parse_response_accounts(
    raw: &Value,
    room_id: Option<u64>,
    base_url: &str,
) -> Vec<Account> {
    let result = raw.get("result").unwrap_or(raw);
    let mut map: HashMap<u64, Account> = HashMap::new();

    let mut scan_container = |container: &Value| {
        for key in [
            "account_dat",
            "accounts",
            "contact_dat",
            "contacts",
            "user_dat",
            "users",
            "organization_dat",
            "org_dat",
        ] {
            if let Some(val) = container.get(key) {
                parse_accounts_into(
                    val,
                    base_url,
                    key == "contact_dat" || key == "contacts",
                    &mut map,
                );
            }
        }
        for key in ["member_dat", "members", "member_list", "m"] {
            if let Some(val) = container.get(key) {
                extract_inline_member_accounts(val, base_url, &mut map);
            }
        }
        for msg_key in ["chat_list", "messages", "message_list"] {
            if let Some(list) = container.get(msg_key) {
                extract_message_sender_accounts(list, base_url, &mut map);
            }
        }
    };

    scan_container(result);
    if let Some(rid) = room_id {
        if let Some(room_obj) = result
            .get("room_dat")
            .or_else(|| result.get("rooms"))
            .and_then(|rd| rd.get(&rid.to_string()))
        {
            scan_container(room_obj);
        }
    }

    let mut accounts: Vec<Account> = map.into_values().collect();
    accounts.sort_by_key(|a| a.account_id);
    accounts
}

fn extract_message_sender_accounts(
    list: &Value,
    base_url: &str,
    out: &mut HashMap<u64, Account>,
) {
    let mut inspect_msg = |item: &Value| {
        let Some(obj) = item.as_object() else {
            return;
        };
        let aid = pick_u64(obj, &["account_id", "aid", "sender_id", "from_id"]).unwrap_or(0);
        for nested_key in ["account", "sender", "user"] {
            if let Some(nested) = obj.get(nested_key) {
                if let Some(acc) = parse_account(nested, (aid > 0).then_some(aid), base_url, false) {
                    if !acc.name.is_empty() || !acc.avatar_image_url.is_empty() {
                        out.entry(acc.account_id)
                            .and_modify(|existing| merge_account(existing, &acc))
                            .or_insert(acc);
                    }
                }
            }
        }
        if aid == 0 {
            return;
        }
        let name = pick_str(
            obj,
            &["sender_name", "account_name", "user_name", "name", "nm"],
        );
        let avatar_image_url = pick_asset_url(
            obj,
            &[
                "avatar_image_url",
                "avatar_image_src",
                "sender_avatar",
                "av",
                "avatar",
                "icon_path",
                "ic",
            ],
            base_url,
        );
        if name.is_empty() && avatar_image_url.is_empty() {
            return;
        }
        let acc = Account {
            account_id: aid,
            name,
            avatar_image_url,
            ..Default::default()
        };
        out.entry(aid)
            .and_modify(|existing| merge_account(existing, &acc))
            .or_insert(acc);
    };

    match list {
        Value::Array(arr) => {
            for item in arr {
                inspect_msg(item);
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                inspect_msg(item);
            }
        }
        _ => {}
    }
}

/// Extract room members (with roles and any inline or known profile fields) from a gateway
/// response (`load_chat.php`, `get_room_info.php`, etc.).
pub fn parse_response_room_members(
    raw: &Value,
    room_id: u64,
    known_accounts: &HashMap<u64, Account>,
    base_url: &str,
) -> Vec<RoomMember> {
    let result = raw.get("result").unwrap_or(raw);
    let mut roles: HashMap<u64, RoomRole> = HashMap::new();
    let mut inline_accounts: HashMap<u64, Account> = HashMap::new();

    let mut scan = |container: &Value| {
        let Some(obj) = container.as_object() else {
            return;
        };
        for mkey in ["member_dat", "members", "member_list", "room_members", "m"] {
            if let Some(m_val) = obj.get(mkey) {
                ingest_room_member_roles(m_val, &mut |aid, role| {
                    roles.entry(aid).or_insert(role);
                });
                extract_inline_member_accounts(m_val, base_url, &mut inline_accounts);
            }
        }
        for (ids_key, role) in [
            ("admin_ids", RoomRole::Admin),
            ("member_ids", RoomRole::Member),
            ("readonly_ids", RoomRole::Readonly),
            ("admin", RoomRole::Admin),
            ("member", RoomRole::Member),
            ("readonly", RoomRole::Readonly),
        ] {
            if let Some(arr) = obj.get(ids_key).and_then(Value::as_array) {
                for item in arr {
                    let aid = value_to_u64(item).or_else(|| {
                        item.as_object()
                            .and_then(|o| pick_u64(o, &["account_id", "aid", "id", "user_id"]))
                    });
                    if let Some(aid) = aid.filter(|&id| id > 0) {
                        roles.entry(aid).or_insert(role);
                    }
                }
            }
        }
    };

    scan(result);
    if let Some(room_obj) = result.get("room") {
        scan(room_obj);
    }
    if let Some(room_obj) = result
        .get("room_dat")
        .or_else(|| result.get("rooms"))
        .and_then(|rd| rd.get(&room_id.to_string()))
    {
        scan(room_obj);
    }

    let mut members: Vec<RoomMember> = roles
        .into_iter()
        .map(|(account_id, role)| {
            let inline = inline_accounts.get(&account_id);
            let known = known_accounts.get(&account_id);
            let pick = |f: fn(&Account) -> &str| -> String {
                inline
                    .map(f)
                    .filter(|s| !s.is_empty())
                    .or_else(|| known.map(f).filter(|s| !s.is_empty()))
                    .unwrap_or("")
                    .to_string()
            };
            RoomMember {
                account_id,
                role,
                name: pick(|a| &a.name),
                chatwork_id: pick(|a| &a.chatwork_id),
                organization_name: pick(|a| &a.organization_name),
                department: pick(|a| &a.department),
                avatar_image_url: pick(|a| &a.avatar_image_url),
            }
        })
        .collect();

    members.sort_by(|a, b| {
        let rank = |r: RoomRole| match r {
            RoomRole::Admin => 0u8,
            RoomRole::Member => 1u8,
            RoomRole::Readonly => 2u8,
        };
        rank(a.role)
            .cmp(&rank(b.role))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.account_id.cmp(&b.account_id))
    });
    members
}

pub fn parse_categories(raw: &Value) -> Vec<Category> {
    parse_categories_inner(raw, 0)
}

fn parse_categories_inner(raw: &Value, depth: usize) -> Vec<Category> {
    if depth > 3 {
        return Vec::new();
    }
    let mut entries: Vec<(Option<u64>, usize, Category)> = Vec::new();
    let mut from_object = false;

    match raw {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                if let Ok(decoded) = serde_json::from_str::<Value>(trimmed) {
                    return parse_categories_inner(&decoded, depth + 1);
                }
            }
            return Vec::new();
        }
        Value::Object(map) => {
            // Unwrap nested category containers (e.g. `filter_dat: { category_dat: {...} }`
            // or `category_dat: { custom: [...] }`).
            for wrapper_key in [
                "category_dat",
                "category_list",
                "custom_category_dat",
                "custom_category_list",
                "custom_category",
                "custom_categories",
                "room_category_dat",
                "room_category_list",
                "categories",
                "custom",
            ] {
                if let Some(inner) = map.get(wrapper_key) {
                    let nested = parse_categories_inner(inner, depth + 1);
                    if !nested.is_empty() {
                        return nested;
                    }
                }
            }
            for (k, inner) in map {
                let lower = k.to_ascii_lowercase();
                if lower.contains("category") || lower.contains("cat_dat") {
                    let nested = parse_categories_inner(inner, depth + 1);
                    if !nested.is_empty() {
                        return nested;
                    }
                }
            }
            if let Some(Value::Array(arr)) = map.get("list") {
                if arr.first().is_some_and(Value::is_object) {
                    let nested = parse_categories_inner(&Value::Array(arr.clone()), depth + 1);
                    if !nested.is_empty() {
                        return nested;
                    }
                }
            }

            from_object = true;
            for (idx, (key, entry)) in map.iter().enumerate() {
                if let Some((explicit_order, cat)) =
                    parse_category_with_order(entry, Some(key.as_str()), idx)
                {
                    entries.push((explicit_order, idx, cat));
                }
            }
        }
        Value::Array(arr) => {
            for (idx, entry) in arr.iter().enumerate() {
                if let Some((explicit_order, cat)) = parse_category_with_order(entry, None, idx) {
                    entries.push((explicit_order, idx, cat));
                }
            }
        }
        _ => {}
    }

    let has_explicit_order = entries.iter().any(|(ord, _, _)| ord.is_some());
    if has_explicit_order {
        entries.sort_by(|(ord_a, idx_a, _), (ord_b, idx_b, _)| {
            ord_a
                .unwrap_or(u64::MAX)
                .cmp(&ord_b.unwrap_or(u64::MAX))
                .then_with(|| idx_a.cmp(idx_b))
        });
    } else if from_object {
        // `serde_json::Map` is a `BTreeMap` (lexicographical key order, so `"10"` precedes `"2"`).
        // When keys are numeric IDs, sort numerically to preserve creation order.
        let all_numeric = entries.len() > 1
            && entries
                .iter()
                .all(|(_, _, c)| c.id.parse::<u64>().is_ok());
        if all_numeric {
            entries.sort_by_key(|(_, _, c)| c.id.parse::<u64>().unwrap_or(u64::MAX));
        }
    }

    let mut seen_ids = HashSet::new();
    let mut categories = Vec::with_capacity(entries.len());
    for (_, _, mut cat) in entries {
        if seen_ids.insert(cat.id.clone()) {
            cat.sort_order = categories.len();
            categories.push(cat);
        }
    }
    categories
}

pub fn parse_category(raw: &Value, fallback_id: Option<&str>, sort_order: usize) -> Option<Category> {
    parse_category_with_order(raw, fallback_id, sort_order).map(|(_, cat)| cat)
}

fn parse_category_with_order(
    raw: &Value,
    fallback_id: Option<&str>,
    sort_order: usize,
) -> Option<(Option<u64>, Category)> {
    let obj = raw.as_object()?;

    // Skip built-in/system filter tabs if `filter_dat` mixes preset filters with custom categories.
    if pick_strict_flag(obj, &["is_custom", "custom"]) == Some(false) {
        return None;
    }
    if let Some(cat_type) = obj
        .get("type")
        .or_else(|| obj.get("category_type"))
        .or_else(|| obj.get("filter_type"))
        .and_then(|v| unwrap_value(v).as_str())
    {
        if matches!(
            cat_type.trim().to_ascii_lowercase().as_str(),
            "all"
                | "unread"
                | "to"
                | "mention"
                | "task"
                | "direct"
                | "group"
                | "self"
                | "my"
                | "system"
                | "default"
                | "preset"
        ) {
            return None;
        }
    }

    let id = {
        let found = pick_str(obj, &["id", "category_id", "cid", "identity"]);
        if !found.is_empty() {
            found
        } else {
            fallback_id?.to_string()
        }
    };
    if id.is_empty() {
        return None;
    }

    let name = pick_str(obj, &["name", "n", "title", "label", "category_name", "cname"]);
    let room_list_val = obj
        .get("list")
        .or_else(|| obj.get("room_id_list"))
        .or_else(|| obj.get("room_ids"))
        .or_else(|| obj.get("roomIds"))
        .or_else(|| obj.get("rooms"))
        .or_else(|| obj.get("room_list"))
        .or_else(|| obj.get("rooms_id"))
        .or_else(|| obj.get("room_id_dat"))
        .or_else(|| obj.get("rid_list"))
        .or_else(|| obj.get("room_dat"))
        .or_else(|| obj.get("chat_list"))
        .or_else(|| obj.get("rids"))
        .or_else(|| obj.get("l"));

    // Guard against misinterpreting unrelated config sub-objects inside `filter_dat`.
    if name.is_empty() && room_list_val.is_none() {
        return None;
    }

    let mut room_ids = Vec::new();
    let mut seen = HashSet::new();
    if let Some(list) = room_list_val {
        collect_category_room_ids(list, &mut seen, &mut room_ids);
    }
    let explicit_order = pick_u64(obj, &["sort_order", "order", "position", "pos", "index", "seq"]);

    Some((
        explicit_order,
        Category {
            id,
            name,
            room_ids,
            sort_order,
        },
    ))
}

fn collect_category_room_ids(val: &Value, seen: &mut HashSet<u64>, out: &mut Vec<u64>) {
    match unwrap_value(val) {
        Value::Array(arr) => {
            for item in arr {
                let rid = value_to_u64(item).or_else(|| {
                    item.as_object()
                        .and_then(|o| pick_u64(o, &["room_id", "rid", "id", "identity"]))
                });
                if let Some(rid) = rid {
                    if rid > 0 && seen.insert(rid) {
                        out.push(rid);
                    }
                }
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                if let Ok(rid) = k.parse::<u64>() {
                    if rid > 0 && value_to_bool(v).unwrap_or(true) && seen.insert(rid) {
                        out.push(rid);
                    }
                } else if let Some(rid) = value_to_u64(v) {
                    if rid > 0 && seen.insert(rid) {
                        out.push(rid);
                    }
                }
            }
        }
        Value::String(s) => {
            for part in s.split([',', ' ', ';']) {
                if let Ok(rid) = part.trim().parse::<u64>() {
                    if rid > 0 && seen.insert(rid) {
                        out.push(rid);
                    }
                }
            }
        }
        _ => {}
    }
}

pub fn parse_messages(raw: &Value, room_id: u64, my_id: u64) -> Vec<Message> {
    let container = raw.get("result").unwrap_or(raw);
    let rid_key = room_id.to_string();
    let list = container
        .get("chat_list")
        .or_else(|| container.get("old_chat_list"))
        .or_else(|| container.get("chat_dat"))
        .or_else(|| container.get("chat_history"))
        .or_else(|| container.get("messages"))
        .or_else(|| container.get("message_list"))
        .or_else(|| {
            container.get("data").and_then(|d| {
                d.get("chat_list")
                    .or_else(|| d.get("old_chat_list"))
                    .or_else(|| d.get("chat_dat"))
                    .or_else(|| d.get("chat_history"))
                    .or_else(|| d.get("messages"))
                    .or_else(|| d.get("message_list"))
            })
        })
        .or_else(|| {
            container
                .get("room_dat")
                .and_then(|rd| rd.get(&rid_key))
                .and_then(|r| {
                    r.get("chat_list")
                        .or_else(|| r.get("old_chat_list"))
                        .or_else(|| r.get("chat_dat"))
                        .or_else(|| r.get("messages"))
                })
        })
        .unwrap_or(container);

    let mut out = Vec::new();
    match list {
        Value::Array(arr) => {
            for item in arr {
                if let Some(msg) = parse_message(item, room_id, None, my_id) {
                    out.push(msg);
                }
            }
        }
        Value::Object(map) => {
            for (k, item) in map {
                if let Some(msg) = parse_message(item, room_id, Some(k.as_str()), my_id) {
                    out.push(msg);
                }
            }
        }
        _ => {}
    }
    out.sort_by_key(|m| (m.send_time, m.numeric_id()));
    out
}

pub fn parse_message(
    raw: &Value,
    fallback_room_id: u64,
    fallback_message_id: Option<&str>,
    my_id: u64,
) -> Option<Message> {
    let obj = raw.as_object()?;
    let message_id = {
        let found = pick_str(obj, &["message_id", "id", "mid", "chat_id", "identity"]);
        if !found.is_empty() {
            found
        } else {
            fallback_message_id?.to_string()
        }
    };
    if message_id.is_empty() {
        return None;
    }
    let room_id = pick_u64(obj, &["room_id", "rid"]).unwrap_or(fallback_room_id);
    let account_id = pick_u64(obj, &["account_id", "aid", "sender_id", "from_id"]).unwrap_or(0);
    let body = pick_str(obj, &["body", "msg", "message", "text"]);
    let send_time = pick_i64(obj, &["send_time", "tm", "timestamp", "time"]).unwrap_or(0);
    let update_time = pick_i64(obj, &["update_time", "utm", "updated_at"]).unwrap_or(0);
    let is_deleted = pick_bool(obj, &["is_deleted", "deleted"]).unwrap_or(false)
        || body.trim() == "[deleted]";
    let is_bookmarked = pick_bool(obj, &["is_bookmarked", "bookmarked", "bm"]).unwrap_or(false);
    let reactions = obj
        .get("reactions")
        .or_else(|| obj.get("r"))
        .map(|v| parse_reactions(v, my_id))
        .unwrap_or_default();

    Some(Message {
        message_id,
        room_id,
        account_id,
        body,
        send_time,
        update_time,
        reactions,
        is_deleted,
        is_bookmarked,
    })
}

fn push_reaction_account_id(entry: &mut Vec<u64>, val: &Value) {
    if let Some(id) = value_to_u64(val).filter(|&id| id > 0) {
        if !entry.contains(&id) {
            entry.push(id);
        }
        return;
    }
    if let Some(obj) = unwrap_value(val).as_object() {
        if let Some(id) = pick_u64(obj, &["id", "account_id", "aid", "user_id"]).filter(|&id| id > 0)
        {
            if !entry.contains(&id) {
                entry.push(id);
            }
        }
    }
}

pub fn parse_reactions(raw: &Value, my_id: u64) -> Vec<Reaction> {
    let mut grouped: HashMap<String, Vec<u64>> = HashMap::new();
    let mut explicit_counts: HashMap<String, u32> = HashMap::new();
    let mut explicit_mine: HashMap<String, bool> = HashMap::new();
    let mut order: Vec<String> = Vec::new();

    match raw {
        Value::Array(arr) => {
            for item in arr {
                let Some(obj) = item.as_object() else {
                    continue;
                };
                let rtype = pick_str(obj, &["reaction_type", "type", "r_type", "rt", "name", "t"]);
                if rtype.is_empty() {
                    continue;
                }
                if !grouped.contains_key(&rtype) {
                    order.push(rtype.clone());
                }
                let entry = grouped.entry(rtype.clone()).or_default();
                if let Some(aids) = obj
                    .get("accounts")
                    .or_else(|| obj.get("account_ids"))
                    .or_else(|| obj.get("aids"))
                    .and_then(Value::as_array)
                {
                    for a in aids {
                        push_reaction_account_id(entry, a);
                    }
                } else if let Some(aid) = pick_u64(obj, &["account_id", "aid", "user_id", "id"]) {
                    if aid > 0 && !entry.contains(&aid) {
                        entry.push(aid);
                    }
                }
                if let Some(cnt) = pick_u32(obj, &["count", "num", "c"]) {
                    explicit_counts.insert(rtype.clone(), cnt);
                }
                if let Some(mine) = pick_bool(obj, &["reacted_by_me", "is_mine", "mine"]) {
                    explicit_mine.insert(rtype, mine);
                }
            }
        }
        Value::Object(map) => {
            for (rtype, val) in map {
                if rtype.is_empty() {
                    continue;
                }
                order.push(rtype.clone());
                let entry = grouped.entry(rtype.clone()).or_default();
                match val {
                    Value::Array(arr) => {
                        for a in arr {
                            push_reaction_account_id(entry, a);
                        }
                    }
                    Value::Number(n) => {
                        if let Some(cnt) = n.as_u64() {
                            explicit_counts.insert(rtype.clone(), cnt as u32);
                        }
                    }
                    Value::Object(inner) => {
                        if let Some(aids) = inner
                            .get("accounts")
                            .or_else(|| inner.get("account_ids"))
                            .or_else(|| inner.get("aids"))
                            .and_then(Value::as_array)
                        {
                            for a in aids {
                                push_reaction_account_id(entry, a);
                            }
                        }
                        if let Some(cnt) = pick_u32(inner, &["count", "num", "c"]) {
                            explicit_counts.insert(rtype.clone(), cnt);
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }

    order
        .into_iter()
        .filter_map(|rtype| {
            let account_ids = grouped.remove(&rtype).unwrap_or_default();
            let len_count = account_ids.len() as u32;
            let count = match explicit_counts.get(&rtype).copied() {
                Some(c) if len_count > 0 => c.max(len_count),
                Some(c) => c,
                None => len_count,
            };
            if count == 0 && account_ids.is_empty() {
                return None;
            }
            let reacted_by_me = explicit_mine
                .get(&rtype)
                .copied()
                .unwrap_or_else(|| my_id > 0 && account_ids.contains(&my_id));
            Some(Reaction {
                reaction_type: rtype,
                count,
                account_ids,
                reacted_by_me,
            })
        })
        .collect()
}

pub fn parse_tasks(raw: &Value, fallback_room_id: Option<u64>) -> Vec<Task> {
    let container = raw.get("result").unwrap_or(raw);
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    let mut push_unique = |task: Task| {
        if task.task_id > 0 && seen.insert(task.task_id) {
            out.push(task);
        }
    };

    let list = container
        .get("task_dat")
        .or_else(|| container.get("my_task_dat"))
        .or_else(|| container.get("task_list"))
        .or_else(|| container.get("my_task_list"))
        .or_else(|| container.get("my_tasks"))
        .or_else(|| container.get("tasks"))
        .unwrap_or(container);

    parse_tasks_container(list, fallback_room_id, None, 0, &mut push_unique);

    // Also inspect `result.room_dat[*].task_dat` if present.
    if let Some(room_map) = container
        .get("room_dat")
        .or_else(|| container.get("rooms"))
        .and_then(Value::as_object)
    {
        for (rid_str, rval) in room_map {
            let rid = rid_str.parse::<u64>().ok().or(fallback_room_id);
            if let Some(td) = rval
                .get("task_dat")
                .or_else(|| rval.get("task_list"))
                .or_else(|| rval.get("tasks"))
            {
                parse_tasks_container(td, rid, None, 1, &mut push_unique);
            }
        }
    }
    out
}

fn parse_tasks_container<F: FnMut(Task)>(
    val: &Value,
    fallback_room_id: Option<u64>,
    fallback_status: Option<TaskStatus>,
    depth: usize,
    out: &mut F,
) {
    if depth > 3 {
        return;
    }
    match val {
        Value::Array(arr) => {
            for item in arr {
                if let Some(mut task) = parse_task(item, None, fallback_room_id) {
                    if let Some(st) = fallback_status {
                        if item.get("status").is_none()
                            && item.get("st").is_none()
                            && item.get("done").is_none()
                            && task.done_time == 0
                        {
                            task.status = st;
                        }
                    }
                    out(task);
                }
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                if matches!(k.as_str(), "groups" | "assignments") {
                    continue;
                }
                if let Some(mut task) = parse_task(v, k.parse::<u64>().ok(), fallback_room_id) {
                    if let Some(st) = fallback_status {
                        if v.get("status").is_none()
                            && v.get("st").is_none()
                            && v.get("done").is_none()
                            && task.done_time == 0
                        {
                            task.status = st;
                        }
                    }
                    out(task);
                    continue;
                }
                // Handle `room_id -> { task_id -> task }`, `room_id -> [task...]`,
                // or `status ("open"/"done") -> ...`.
                let key_lower = k.trim().to_ascii_lowercase();
                let next_status = match key_lower.as_str() {
                    "open" => Some(TaskStatus::Open),
                    "done" | "completed" => Some(TaskStatus::Done),
                    _ => fallback_status,
                };
                let next_room = k.parse::<u64>().ok().or(fallback_room_id);
                if v.is_object() || v.is_array() {
                    parse_tasks_container(v, next_room, next_status, depth + 1, out);
                }
            }
        }
        _ => {}
    }
}

fn parse_done_datetime_str(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "0" || trimmed.starts_with("0000-00-00") {
        return None;
    }
    if let Ok(ts) = trimmed.parse::<i64>() {
        return (ts > 0).then_some(ts);
    }
    chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(trimmed, "%Y/%m/%d %H:%M:%S"))
        .ok()
        .map(|dt| dt.and_utc().timestamp())
        .filter(|&ts| ts > 0)
}

pub fn parse_task(
    raw: &Value,
    fallback_task_id: Option<u64>,
    fallback_room_id: Option<u64>,
) -> Option<Task> {
    let obj = raw.as_object()?;
    let task_id = pick_u64(obj, &["task_id", "tid", "id"]).or(fallback_task_id)?;
    let body = pick_str(obj, &["tn", "body", "b", "msg", "content", "text", "task"]);
    // Distinguish a real task object from a nested room-id map.
    if body.is_empty()
        && !obj.contains_key("tn")
        && !obj.contains_key("bid")
        && !obj.contains_key("aid")
        && !obj.contains_key("account_id")
        && !obj.contains_key("to_aid")
        && !obj.contains_key("st")
        && !obj.contains_key("status")
        && !obj.contains_key("done")
    {
        return None;
    }
    let room_id = pick_u64(obj, &["room_id", "rid"])
        .or(fallback_room_id)
        .unwrap_or(0);
    let account_id = pick_u64(
        obj,
        &["account_id", "aid", "assignee_id", "assigned_account_id", "to_aid"],
    )
    .unwrap_or(0);
    let assigned_by_account_id = pick_u64(
        obj,
        &[
            "bid",
            "assigned_by_account_id",
            "aaid",
            "from_aid",
            "assigner_id",
            "by_aid",
            "owner_aid",
        ],
    )
    .unwrap_or(0);
    let message_id = {
        let m = pick_str(obj, &["cid", "message_id", "mid", "chat_id"]);
        if m.is_empty() || m == "0" { None } else { Some(m) }
    };
    let limit_time = pick_i64(obj, &["limit_time", "lt", "due_time", "limit"]).unwrap_or(0);
    let limit_type = obj
        .get("limit_type")
        .or_else(|| obj.get("ltt"))
        .map(TaskLimitType::from_value)
        .unwrap_or_else(|| {
            if limit_time > 0 {
                TaskLimitType::Time
            } else {
                TaskLimitType::None
            }
        });
    let done_time = pick_i64(obj, &["done_time", "dt", "completed_at"])
        .filter(|&ts| ts > 0)
        .or_else(|| {
            let raw_dt = pick_str(obj, &["done_datetime", "done_at", "completed_datetime"]);
            parse_done_datetime_str(&raw_dt)
        })
        .unwrap_or(0);
    let status = obj
        .get("status")
        .or_else(|| obj.get("st"))
        .or_else(|| obj.get("done"))
        .map(TaskStatus::from_value)
        .unwrap_or_else(|| {
            if done_time > 0 {
                TaskStatus::Done
            } else {
                TaskStatus::Open
            }
        });

    let group_key = pick_str(obj, &["group_key", "groupKey", "gk"]);

    Some(Task {
        task_id,
        room_id,
        account_id,
        assigned_by_account_id,
        message_id,
        body,
        limit_time,
        limit_type,
        status,
        done_time,
        group_key,
        group_assignments: Vec::new(),
    })
}

/// Parse bookmarked messages from `load_bookmark.php`, `get_bookmark.php`, `init_load.php`,
/// or `load_chat.php?bookmark=1` responses across all real Chatwork shapes (flat array,
/// flat map, `room_id -> { message_id -> obj }`, `room_id -> [obj]`, `room_dat[*].chat_list`,
/// or nested `{ message: { ... } }` wrappers).
pub fn parse_bookmarks(raw: &Value) -> Vec<Bookmark> {
    let result = raw.get("result").unwrap_or(raw);
    let mut by_key: HashMap<(u64, String), Bookmark> = HashMap::new();

    let mut inserted_any = false;
    let mut insert_bm = |bm: Bookmark| {
        if bm.room_id == 0 || bm.message_id.is_empty() {
            return;
        }
        inserted_any = true;
        let key = (bm.room_id, bm.message_id.clone());
        match by_key.get_mut(&key) {
            Some(existing) => {
                if existing.body.is_empty() && !bm.body.is_empty() {
                    existing.body = bm.body;
                }
                if existing.account_id == 0 && bm.account_id > 0 {
                    existing.account_id = bm.account_id;
                }
                if existing.send_time == 0 && bm.send_time > 0 {
                    existing.send_time = bm.send_time;
                }
                if bm.created_at > existing.created_at {
                    existing.created_at = bm.created_at;
                }
            }
            None => {
                by_key.insert(key, bm);
            }
        }
    };

    let mut found_explicit_container = false;
    for key in [
        "bookmark_message_list",
        "bookmark_list",
        "bookmark_dat",
        "bookmarks",
        "my_bookmark_dat",
        "my_bookmarks",
        "bookmark_chat_list",
    ] {
        if let Some(val) = result.get(key) {
            found_explicit_container = true;
            parse_bookmarks_container(val, None, 0, &mut insert_bm);
        }
    }

    // `load_my_bookmark_messages` / `load_bookmark` responses may also return bookmarked messages
    // under `result.chat_list`, `result.messages`, `result.data`, or `result.room_dat[*].chat_list`.
    if !found_explicit_container {
        for key in ["chat_list", "messages", "data"] {
            if let Some(val) = result.get(key) {
                parse_bookmarks_container(val, None, 0, &mut insert_bm);
            }
        }
    }

    if let Some(room_map) = result
        .get("room_dat")
        .or_else(|| result.get("rooms"))
        .and_then(Value::as_object)
    {
        for (rid_str, rval) in room_map {
            let rid = rid_str.parse::<u64>().ok();
            for key in [
                "bookmark_message_list",
                "bookmark_list",
                "bookmark_dat",
                "bookmarks",
            ] {
                if let Some(bv) = rval.get(key) {
                    parse_bookmarks_container(bv, rid, 1, &mut insert_bm);
                }
            }
            if !found_explicit_container {
                if let Some(cl) = rval.get("chat_list").or_else(|| rval.get("messages")) {
                    parse_bookmarks_container(cl, rid, 1, &mut insert_bm);
                }
            }
        }
    }

    drop(insert_bm);
    if !inserted_any && !found_explicit_container && result.is_array() {
        let mut insert_bm2 = |bm: Bookmark| {
            if bm.room_id != 0 && !bm.message_id.is_empty() {
                by_key.entry((bm.room_id, bm.message_id.clone())).or_insert(bm);
            }
        };
        parse_bookmarks_container(result, None, 0, &mut insert_bm2);
    }

    let mut out: Vec<Bookmark> = by_key.into_values().collect();
    out.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.send_time.cmp(&a.send_time))
            .then_with(|| {
                let b_id = b.message_id.parse::<u64>().unwrap_or(0);
                let a_id = a.message_id.parse::<u64>().unwrap_or(0);
                b_id.cmp(&a_id)
            })
    });
    out
}

fn parse_bookmarks_container<F: FnMut(Bookmark)>(
    val: &Value,
    fallback_room_id: Option<u64>,
    depth: usize,
    out: &mut F,
) {
    if depth > 3 {
        return;
    }
    match val {
        Value::Array(arr) => {
            for item in arr {
                if let Some(bm) = parse_bookmark_item(item, fallback_room_id, None) {
                    out(bm);
                }
            }
        }
        Value::Object(map) => {
            for (k, item) in map {
                if let Some(bm) = parse_bookmark_item(item, fallback_room_id, Some(k.as_str())) {
                    out(bm);
                    continue;
                }
                // Handle `room_id -> { message_id -> bookmark }` or `room_id -> [bookmark...]`.
                let nested_room = k.parse::<u64>().ok().or(fallback_room_id);
                if item.is_object() || item.is_array() {
                    parse_bookmarks_container(item, nested_room, depth + 1, out);
                }
            }
        }
        _ => {}
    }
}

fn parse_bookmark_item(
    raw: &Value,
    fallback_room_id: Option<u64>,
    fallback_key: Option<&str>,
) -> Option<Bookmark> {
    let obj = raw.as_object()?;
    let nested_msg = obj
        .get("message")
        .or_else(|| obj.get("chat"))
        .and_then(Value::as_object);

    let room_id = pick_u64(obj, &["room_id", "rid"])
        .or_else(|| nested_msg.and_then(|m| pick_u64(m, &["room_id", "rid"])))
        .or(fallback_room_id)
        .unwrap_or(0);
    if room_id == 0 {
        return None;
    }

    // Prefer explicit message/chat ID keys before generic `id` (which could be `bookmark_id`
    // when `mid`/`chat_id` is also present).
    let explicit_msg_id = {
        let top = pick_str(obj, &["message_id", "chat_id", "mid"]);
        if !top.is_empty() {
            top
        } else if let Some(m) = nested_msg {
            pick_str(m, &["message_id", "chat_id", "mid", "id"])
        } else {
            String::new()
        }
    };
    let generic_id = pick_str(obj, &["id"]);
    let body = {
        let top = pick_str(obj, &["body", "msg", "text"]);
        if !top.is_empty() {
            top
        } else if let Some(m) = nested_msg {
            pick_str(m, &["body", "msg", "message", "text"])
        } else {
            pick_str(obj, &["message"])
        }
    };
    let account_id = pick_u64(obj, &["account_id", "aid", "sender_id", "from_id"])
        .or_else(|| {
            nested_msg
                .and_then(|m| pick_u64(m, &["account_id", "aid", "sender_id", "from_id"]))
        })
        .unwrap_or(0);
    let normalize_unix_ts = |ts: i64| -> i64 {
        if ts >= 1_000_000_000_000 {
            ts / 1000
        } else {
            ts
        }
    };
    let send_time = pick_i64(
        obj,
        &[
            "send_time",
            "tm",
            "timestamp",
            "time",
            "chat_time",
            "createdAt",
            "created_at",
        ],
    )
    .or_else(|| {
        nested_msg.and_then(|m| {
            pick_i64(
                m,
                &["send_time", "tm", "timestamp", "time", "createdAt", "created_at"],
            )
        })
    })
    .map(normalize_unix_ts)
    .unwrap_or(0);
    let created_at = pick_i64(
        obj,
        &[
            "created_at",
            "createdAt",
            "create_time",
            "bookmarked_at",
            "bm_tm",
            "bm_time",
            "bookmark_time",
            "ct",
            "updated_at",
            "utm",
        ],
    )
    .map(normalize_unix_ts)
    .unwrap_or(send_time);

    // Avoid mistaking a nested `room_id -> { mid -> obj }` map for a bookmark record.
    let looks_like_record = !explicit_msg_id.is_empty()
        || !body.is_empty()
        || account_id > 0
        || send_time > 0
        || created_at > 0
        || nested_msg.is_some();
    if !looks_like_record {
        return None;
    }

    let message_id = if !explicit_msg_id.is_empty() {
        explicit_msg_id
    } else if !generic_id.is_empty() {
        generic_id
    } else if let Some(k) = fallback_key.filter(|k| k.chars().all(|c| c.is_ascii_digit()) && !k.is_empty()) {
        k.to_string()
    } else {
        return None;
    };
    if message_id.is_empty() || message_id == "0" {
        return None;
    }

    let bookmark_id = {
        let id = pick_str(obj, &["bookmark_id", "bid", "id"]);
        if !id.is_empty() {
            id
        } else {
            fallback_key
                .map(str::to_string)
                .unwrap_or_else(|| format!("{room_id}-{message_id}"))
        }
    };

    Some(Bookmark {
        bookmark_id,
        room_id,
        message_id,
        account_id,
        body,
        send_time,
        created_at,
    })
}

/// Extract bookmarked message IDs for `room_id` from a `load_chat.php?bookmark=1` payload
/// (handles arrays of IDs, arrays of bookmark objects, or maps keyed by message ID / room ID).
pub fn extract_bookmarked_message_ids(raw: &Value, room_id: u64) -> HashSet<String> {
    let mut ids = HashSet::new();
    let result = raw.get("result").unwrap_or(raw);
    for key in [
        "bookmark_message_list",
        "bookmark_list",
        "bookmark_dat",
        "bookmarks",
    ] {
        if let Some(val) = result.get(key) {
            collect_bookmark_ids(val, room_id, &mut ids);
        }
    }
    if let Some(room_obj) = result
        .get("room_dat")
        .and_then(|rd| rd.get(&room_id.to_string()))
    {
        for key in [
            "bookmark_message_list",
            "bookmark_list",
            "bookmark_dat",
            "bookmarks",
        ] {
            if let Some(val) = room_obj.get(key) {
                collect_bookmark_ids(val, room_id, &mut ids);
            }
        }
    }
    ids
}

fn collect_bookmark_ids(val: &Value, room_id: u64, out: &mut HashSet<String>) {
    match val {
        Value::Array(arr) => {
            for item in arr {
                if let Some(obj) = item.as_object() {
                    let item_rid = pick_u64(obj, &["room_id", "rid"]);
                    if item_rid.is_some() && item_rid != Some(room_id) {
                        continue;
                    }
                    let mid = pick_str(obj, &["message_id", "chat_id", "mid", "id"]);
                    if !mid.is_empty() && mid != "0" {
                        out.insert(mid);
                    }
                } else {
                    let mid = value_to_string(item);
                    if !mid.is_empty() && mid != "0" && mid.chars().all(|c| c.is_ascii_digit()) {
                        out.insert(mid);
                    }
                }
            }
        }
        Value::Object(map) => {
            let rid_key = room_id.to_string();
            if let Some(scoped) = map.get(&rid_key) {
                if scoped.is_array() || scoped.is_object() {
                    collect_bookmark_ids(scoped, room_id, out);
                    return;
                }
            }
            for (k, v) in map {
                if let Some(obj) = v.as_object() {
                    let item_rid = pick_u64(obj, &["room_id", "rid"]);
                    if item_rid.is_some() && item_rid != Some(room_id) {
                        continue;
                    }
                    let mid = pick_str(obj, &["message_id", "chat_id", "mid", "id"]);
                    if !mid.is_empty() && mid != "0" {
                        out.insert(mid);
                    } else if k.chars().all(|c| c.is_ascii_digit()) {
                        out.insert(k.clone());
                    }
                } else if k.chars().all(|c| c.is_ascii_digit()) && value_to_bool(v).unwrap_or(true) {
                    out.insert(k.clone());
                }
            }
        }
        _ => {}
    }
}

/// Parse files matching `src/files.js` `normalizeFiles` (1:1 schema compatibility).
pub fn parse_files(
    raw: &Value,
    room_id: u64,
    base_url: &str,
    contacts: Option<&HashMap<u64, Account>>,
) -> Vec<FileAttachment> {
    let result = raw.get("result").unwrap_or(raw);
    let rid_key = room_id.to_string();
    let Some(list) = result
        .get("file_dat")
        .or_else(|| result.get("file_list"))
        .or_else(|| result.get("files"))
        .or_else(|| {
            result
                .get("room_dat")
                .and_then(|rd| rd.get(&rid_key))
                .and_then(|r| {
                    r.get("file_dat")
                        .or_else(|| r.get("file_list"))
                        .or_else(|| r.get("files"))
                })
        })
        .or_else(|| if result.is_array() { Some(result) } else { None })
    else {
        return Vec::new();
    };

    let mut seen = HashSet::new();
    let mut files = Vec::new();

    let mut ingest = |fallback_key: Option<&str>, item: &Value| {
        let Some(obj) = item.as_object() else {
            return;
        };
        let file_id = pick_u64(obj, &["file_id", "fid", "id", "identity"])
            .or_else(|| fallback_key.and_then(|k| k.parse::<u64>().ok()))
            .unwrap_or(0);
        let filename = pick_str(obj, &["filename", "file_name", "name", "fn"]);
        if file_id == 0 || filename.is_empty() || !seen.insert(file_id) {
            return;
        }
        let account_id = pick_u64(obj, &["account_id", "aid", "uploaded_by", "uid"]).unwrap_or(0);
        let uploader_name = contacts
            .and_then(|map| map.get(&account_id))
            .map(|acc| acc.name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| pick_str(obj, &["uploader_name", "account_name"]));
        let mut mime_type = pick_str(obj, &["mime_type", "content_type", "mime"]);
        if mime_type.is_empty() {
            let candidate = pick_str(obj, &["tp", "type"]);
            if candidate.contains('/') {
                mime_type = candidate;
            }
        }
        let filesize = pick_u64(obj, &["filesize", "file_size", "size", "fs", "sz"]).unwrap_or(0);
        let upload_time = pick_i64(
            obj,
            &["upload_time", "uploaded_at", "send_time", "tm", "create_time", "ct"],
        )
        .unwrap_or(0);
        let message_id = {
            let m = pick_str(obj, &["message_id", "mid", "chat_id"]);
            if m.is_empty() || m == "0" { None } else { Some(m) }
        };
        let raw_dl = pick_str(obj, &["download_url", "downloadUrl", "dl_url", "dlink", "url"]);
        let download_url = {
            let s = sanitize_chatwork_url(base_url, &raw_dl);
            if s.is_empty() {
                format!(
                    "{}/gateway/download_file.php?file_id={}&bin=1",
                    base_url.trim_end_matches('/'),
                    file_id
                )
            } else {
                s
            }
        };
        let preview_url = sanitize_chatwork_url(
            base_url,
            &pick_str(
                obj,
                &["preview_url", "previewUrl", "view_url", "preview", "image_url"],
            ),
        );
        let thumbnail_url = sanitize_chatwork_url(
            base_url,
            &pick_str(
                obj,
                &["thumbnail_url", "thumbnailUrl", "thumbnail", "thumb_url", "thumb"],
            ),
        );

        files.push(FileAttachment {
            file_id,
            room_id: pick_u64(obj, &["room_id", "rid"]).unwrap_or(room_id),
            message_id,
            account_id,
            uploader_name,
            filename,
            mime_type,
            filesize,
            upload_time,
            download_url,
            preview_url,
            thumbnail_url,
        });
    };

    match list {
        Value::Array(arr) => {
            for item in arr {
                ingest(None, item);
            }
        }
        Value::Object(map) => {
            for (k, item) in map {
                ingest(Some(k.as_str()), item);
            }
        }
        _ => {}
    }

    files.sort_by(|a, b| b.upload_time.cmp(&a.upload_time).then(b.file_id.cmp(&a.file_id)));
    files
}

/// Parse incremental update events from `get_update.php` or a WebSocket push payload.
pub fn parse_update_events(raw: &Value, my_id: u64, base_url: &str) -> Vec<UpdateEvent> {
    let result = raw.get("result").unwrap_or(raw);
    let mut events = Vec::new();
    let empty_contacts = HashMap::new();

    // Update cursor timestamp
    if let Some(obj) = result.as_object() {
        if let Some(ts) = pick_i64(obj, &["last_update_time", "update_time", "lt", "server_time"]) {
            if ts > 0 {
                events.push(UpdateEvent::SyncCursor { last_update_time: ts });
            }
        }
    }

    // Room-scoped updates inside `update_info.room_dat` or top-level `room_dat`
    let containers = [
        result,
        result.get("update_info").unwrap_or(&Value::Null),
        result.get("data").unwrap_or(&Value::Null),
    ];

    for container in containers {
        let Some(obj) = container.as_object() else {
            continue;
        };

        // Direct single event payload (e.g. WebSocket push)
        if let Some(event_type) = obj.get("type").or_else(|| obj.get("event")).and_then(Value::as_str) {
            let rid = pick_u64(obj, &["room_id", "rid"]).unwrap_or(0);
            match event_type {
                "message_created" | "chat_created" | "new_message" => {
                    if let Some(msg) = parse_message(container, rid, None, my_id) {
                        events.push(UpdateEvent::NewMessage(msg));
                    }
                }
                "message_updated" | "chat_updated" | "edited_message" => {
                    if let Some(msg) = parse_message(container, rid, None, my_id) {
                        events.push(UpdateEvent::EditedMessage(msg));
                    }
                }
                "message_deleted" | "chat_deleted" | "deleted_message" => {
                    let mid = pick_str(obj, &["message_id", "mid", "chat_id", "id"]);
                    if rid > 0 && !mid.is_empty() {
                        events.push(UpdateEvent::DeletedMessage {
                            room_id: rid,
                            message_id: mid,
                        });
                    }
                }
                "reaction_updated" | "message_reaction" => {
                    let mid = pick_str(obj, &["message_id", "mid", "chat_id"]);
                    if rid > 0 && !mid.is_empty() {
                        let reactions = obj
                            .get("reactions")
                            .or_else(|| obj.get("r"))
                            .map(|v| parse_reactions(v, my_id))
                            .unwrap_or_default();
                        events.push(UpdateEvent::ReactionUpdated {
                            room_id: rid,
                            message_id: mid,
                            reactions,
                        });
                    }
                }
                _ => {}
            }
        }

        // `room_dat` map (standard `get_update.php` response)
        if let Some(room_dat) = obj.get("room_dat").or_else(|| obj.get("rooms")).and_then(Value::as_object) {
            for (idx, (rid_str, rval)) in room_dat.iter().enumerate() {
                let Some(rid) = rid_str.parse::<u64>().ok().or_else(|| {
                    rval.as_object().and_then(|o| pick_u64(o, &["room_id", "rid"]))
                }) else {
                    continue;
                };
                let Some(robj) = rval.as_object() else {
                    continue;
                };

                // Deleted room marker
                if pick_bool(robj, &["deleted", "is_deleted", "removed"]).unwrap_or(false) {
                    events.push(UpdateEvent::RoomRemoved { room_id: rid });
                    continue;
                }

                // Messages in `chat_list`
                if let Some(chat_list) = robj.get("chat_list").or_else(|| {
                    robj.get("timeline").and_then(|t| t.get("chat_list"))
                }) {
                    let msgs = parse_messages(chat_list, rid, my_id);
                    for msg in msgs {
                        if msg.is_deleted {
                            events.push(UpdateEvent::DeletedMessage {
                                room_id: rid,
                                message_id: msg.message_id,
                            });
                        } else if msg.is_edited() {
                            events.push(UpdateEvent::EditedMessage(msg));
                        } else {
                            events.push(UpdateEvent::NewMessage(msg));
                        }
                    }
                }

                // Explicit deleted message IDs
                if let Some(del_ids) = robj.get("deleted_chat_ids").and_then(Value::as_array) {
                    for id_val in del_ids {
                        let mid = value_to_string(id_val);
                        if !mid.is_empty() {
                            events.push(UpdateEvent::DeletedMessage {
                                room_id: rid,
                                message_id: mid,
                            });
                        }
                    }
                }

                // Full room update vs unread-only delta
                if robj.contains_key("name") || robj.contains_key("n") || robj.contains_key("d") || robj.contains_key("description") {
                    if let Some(room) = parse_room(rval, Some(rid), idx, my_id, &empty_contacts, base_url) {
                        events.push(UpdateEvent::RoomUpdated(room));
                    }
                } else if robj.contains_key("unread_num")
                    || robj.contains_key("unread")
                    || robj.contains_key("u")
                    || robj.contains_key("mention_num")
                    || robj.contains_key("r")
                    || robj.contains_key("c")
                    || robj.contains_key("s")
                    || robj.contains_key("mn")
                    || robj.contains_key("mt")
                {
                    let s_num = robj.get("s").and_then(value_to_u64);
                    let r_num = robj
                        .get("r")
                        .filter(|v| !matches!(unwrap_value(v), Value::String(_)))
                        .and_then(value_to_u64);
                    let c_num = robj.get("c").and_then(value_to_u64);
                    let explicit_msg = pick_u64(robj, &["message_num", "msg_num", "chat_num"]);
                    let explicit_read = pick_u64(robj, &["read_num"]);
                    let computed_unread = if let (Some(total), Some(read)) = (explicit_msg, explicit_read) {
                        total.saturating_sub(read).min(u32::MAX as u64) as u32
                    } else if let (Some(sum), Some(read)) = (s_num, r_num) {
                        if sum >= read && (sum > 1 || c_num.is_none()) {
                            sum.saturating_sub(read).min(u32::MAX as u64) as u32
                        } else if let Some(c) = c_num {
                            if c >= read {
                                c.saturating_sub(read).min(u32::MAX as u64) as u32
                            } else if c > 3 {
                                read.saturating_sub(c).min(u32::MAX as u64) as u32
                            } else {
                                0
                            }
                        } else {
                            0
                        }
                    } else if let (Some(c), Some(read)) = (c_num, r_num) {
                        if c >= read {
                            c.saturating_sub(read).min(u32::MAX as u64) as u32
                        } else if c > 3 {
                            read.saturating_sub(c).min(u32::MAX as u64) as u32
                        } else {
                            0
                        }
                    } else {
                        0
                    };
                    let unread_num = pick_u32(robj, &["unread_num", "unread", "u"]).unwrap_or(computed_unread);
                    let m_num = robj
                        .get("m")
                        .filter(|v| matches!(unwrap_value(v), Value::Number(_)))
                        .and_then(value_to_u32);
                    let mention_num = pick_u32(robj, &["mention_num", "mn", "mention"])
                        .or(m_num)
                        .unwrap_or(0);
                    let t_num = robj
                        .get("t")
                        .filter(|v| matches!(unwrap_value(v), Value::Number(_)))
                        .and_then(value_to_u32);
                    let mytask_num = pick_u32(robj, &["mytask_num", "mt", "mytask"])
                        .or(t_num)
                        .unwrap_or(0);
                    events.push(UpdateEvent::UnreadChanged {
                        room_id: rid,
                        unread_num,
                        mention_num,
                        mytask_num,
                    });
                }

                // Tasks attached to the room delta
                if let Some(td) = robj.get("task_dat").or_else(|| robj.get("tasks")) {
                    for task in parse_tasks(td, Some(rid)) {
                        events.push(UpdateEvent::TaskUpdated(task));
                    }
                }
            }
        }

        // Top-level task updates
        if let Some(td) = obj.get("task_dat").or_else(|| obj.get("tasks")) {
            for task in parse_tasks(td, None) {
                events.push(UpdateEvent::TaskUpdated(task));
            }
        }

        // Category updates
        for cat_key in [
            "category_dat",
            "category_list",
            "custom_category_dat",
            "room_category_dat",
            "categories",
            "filter_dat",
        ] {
            if let Some(cd) = obj.get(cat_key) {
                let cats = parse_categories(cd);
                if !cats.is_empty() {
                    events.push(UpdateEvent::CategoriesUpdated(cats));
                    break;
                }
            }
        }

        // Contact updates
        if let Some(cd) = obj.get("contact_dat").or_else(|| obj.get("contacts")) {
            let mut map = HashMap::new();
            parse_accounts_into(cd, base_url, true, &mut map);
            for contact in map.into_values() {
                events.push(UpdateEvent::ContactUpdated(contact));
            }
        }
    }

    events
}

fn is_signal_truthy(val: Option<&Value>) -> bool {
    let Some(raw) = val else {
        return false;
    };
    match unwrap_value(raw) {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n
            .as_i64()
            .map(|x| x != 0)
            .or_else(|| n.as_u64().map(|x| x != 0))
            .or_else(|| n.as_f64().map(|x| x != 0.0))
            .unwrap_or(false),
        Value::String(s) => !matches!(
            s.trim().to_ascii_lowercase().as_str(),
            "" | "0" | "false" | "no" | "off"
        ),
        Value::Array(arr) => !arr.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

fn extract_signal_id_list(val: Option<&Value>) -> Vec<String> {
    let Some(raw) = val else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    match unwrap_value(raw) {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for k in keys {
                let id = k.trim();
                if !id.is_empty() && seen.insert(id.to_string()) {
                    out.push(id.to_string());
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                let id = value_to_string(item);
                let trimmed = id.trim();
                if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                    out.push(trimmed.to_string());
                }
            }
        }
        other => {
            let id = value_to_string(other);
            let trimmed = id.trim();
            if !trimmed.is_empty() && trimmed != "0" {
                out.push(trimmed.to_string());
            }
        }
    }
    out
}

/// Parse live Chatwork `/gateway/get_update.php` compact `result.update_info` signaling maps
/// (`room` singular map + `category` / `contact` / `account` dirty flags), matching Chatwork Web `index.js`.
pub fn parse_update_info_signals(raw: &Value) -> UpdateInfoSignals {
    let result = raw.get("result").unwrap_or(raw);
    let update_info = result.get("update_info");
    let ui_obj = update_info.and_then(Value::as_object);

    let room_map = ui_obj
        .and_then(|u| u.get("room"))
        .or_else(|| result.get("room"))
        .and_then(Value::as_object);

    let mut room_signals = Vec::new();
    if let Some(rmap) = room_map {
        for (rid_str, rval) in rmap {
            let Ok(room_id) = rid_str.trim().parse::<u64>() else {
                continue;
            };
            if room_id == 0 {
                continue;
            }
            let Some(robj) = rval.as_object() else {
                continue;
            };

            let added = is_signal_truthy(robj.get("a"));
            let removed = is_signal_truthy(robj.get("rd")) && !added;
            let info_changed = is_signal_truthy(robj.get("i"));
            let last_update_time =
                pick_i64(robj, &["lt", "last_update_time", "update_time"]).unwrap_or(0);
            // `s` (sticky/pin) can be `0`/`false` when unpinned on another device — presence counts.
            let meta_or_pin_changed = robj.get("s").is_some_and(|v| !v.is_null())
                || is_signal_truthy(robj.get("p"))
                || is_signal_truthy(robj.get("d"))
                || is_signal_truthy(robj.get("m"))
                || is_signal_truthy(robj.get("team"));
            let tasks_changed = is_signal_truthy(robj.get("t"))
                || is_signal_truthy(robj.get("tc"))
                || is_signal_truthy(robj.get("te"))
                || is_signal_truthy(robj.get("td"));
            let deleted_msg_ids = extract_signal_id_list(robj.get("cd"));
            let edited_msg_ids = extract_signal_id_list(robj.get("ce"));
            let reaction_msg_ids = extract_signal_id_list(robj.get("reaction"));
            let mention_msg_ids = robj
                .get("received_mention")
                .map(|rm| match unwrap_value(rm) {
                    Value::Object(m) => extract_signal_id_list(m.get("add")),
                    other => extract_signal_id_list(Some(other)),
                })
                .unwrap_or_default();

            let has_any_signal = info_changed
                || last_update_time > 0
                || added
                || removed
                || meta_or_pin_changed
                || tasks_changed
                || !deleted_msg_ids.is_empty()
                || !edited_msg_ids.is_empty()
                || !reaction_msg_ids.is_empty()
                || !mention_msg_ids.is_empty();
            if has_any_signal {
                room_signals.push(UpdateRoomSignal {
                    room_id,
                    info_changed,
                    last_update_time,
                    added,
                    removed,
                    meta_or_pin_changed,
                    tasks_changed,
                    deleted_msg_ids,
                    edited_msg_ids,
                    reaction_msg_ids,
                    mention_msg_ids,
                });
            }
        }
    }
    room_signals.sort_by_key(|s| s.room_id);

    let categories_changed = ui_obj.is_some_and(|u| is_signal_truthy(u.get("category")));
    let contacts_changed = ui_obj
        .is_some_and(|u| is_signal_truthy(u.get("contact")) || is_signal_truthy(u.get("account")));

    UpdateInfoSignals {
        room_signals,
        categories_changed,
        contacts_changed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_init_load_handles_compact_and_verbose_chatwork_schemas() {
        let payload = json!({
            "status": { "success": true },
            "result": {
                "myid": "1001",
                "last_update_time": 1700000500,
                "contact_dat": {
                    "1001": { "aid": 1001, "nm": "Binh", "av": "avatar/1001.rsz.png", "onm": "THK", "dp": "Eng" },
                    "2002": { "aid": "2002", "nm": "An Nguyen", "av": "/avatar/2002.png", "rid": 5002 }
                },
                "room_dat": {
                    "5001": {
                        "n": "Attendance infor_THKHN",
                        "t": 1,
                        "s": 1,
                        "r": 120,
                        "c": 115,
                        "mn": 2,
                        "mt": 1,
                        "d": "Leave notifications",
                        "m": { "1001": "admin", "2002": "readonly" },
                        "ic": "ico_group.png",
                        "lt": 1700000400
                    },
                    "5002": {
                        "t": 2,
                        "r": 10,
                        "c": 10,
                        "m": { "1001": "member", "2002": "member" }
                    },
                    "5003": {
                        "t": "my",
                        "unread_num": 0,
                        "m": { "1001": "admin" }
                    }
                },
                "category_dat": {
                    "cat-1": { "name": "Projects", "list": ["5001", 5002] }
                }
            }
        });

        let data = parse_init_load(&payload, 0, "https://www.chatwork.com");
        assert_eq!(data.my_id, 1001);
        assert_eq!(data.my_profile.name, "Binh");
        assert_eq!(
            data.my_profile.avatar_image_url,
            "https://appdata.chatwork.com/avatar/1001.rsz.png"
        );
        assert_eq!(data.rooms.len(), 3);

        let group = data.rooms.iter().find(|r| r.room_id == 5001).unwrap();
        assert_eq!(group.room_type, RoomType::Group);
        assert_eq!(group.role, RoomRole::Admin);
        assert!(group.sticky);
        assert_eq!(group.unread_num, 5);
        assert_eq!(group.mention_num, 2);
        assert_eq!(group.mytask_num, 1);

        let direct = data.rooms.iter().find(|r| r.room_id == 5002).unwrap();
        assert_eq!(direct.room_type, RoomType::Direct);
        assert_eq!(direct.name, "An Nguyen");
        assert_eq!(direct.mate_account_id, Some(2002));
        assert_eq!(
            direct.icon_path,
            "https://appdata.chatwork.com/avatar/2002.png"
        );

        let my_chat = data.rooms.iter().find(|r| r.room_id == 5003).unwrap();
        assert_eq!(my_chat.room_type, RoomType::My);
        assert_eq!(my_chat.name, "My Chat");

        assert_eq!(data.categories.len(), 1);
        assert_eq!(data.categories[0].room_ids, vec![5001, 5002]);
        assert_eq!(data.unread_summary.total_unread, 5);
        assert_eq!(data.unread_summary.total_mentions, 2);
        assert_eq!(data.ws_config.last_update_time, 1700000500);
    }

    #[test]
    fn parse_messages_reactions_and_files_with_mixed_schemas() {
        let msg_json = json!({
            "result": {
                "chat_list": [
                    {
                        "id": "1845000000000000001",
                        "aid": "2002",
                        "msg": "[To:1001]Hello!",
                        "tm": "1700000100",
                        "utm": 1700000200,
                        "reactions": [
                            { "reaction_type": "yes", "account_id": 1001 },
                            { "reaction_type": "yes", "account_id": 2002 }
                        ]
                    }
                ]
            }
        });
        let msgs = parse_messages(&msg_json, 5001, 1001);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].message_id, "1845000000000000001");
        assert!(msgs[0].is_edited());
        assert_eq!(msgs[0].reactions.len(), 1);
        assert_eq!(msgs[0].reactions[0].count, 2);
        assert!(msgs[0].reactions[0].reacted_by_me);

        // Live Chatwork Web `load_chat.php` reaction shape: `accounts: [{ "id": "<string_id>" }]`
        // without explicit `count` or `account_ids` keys, plus `"t"` fallback reaction_type key.
        let live_msg_json = json!({
            "result": {
                "chat_list": [
                    {
                        "id": "2185000000000000099",
                        "aid": "200002",
                        "msg": "Great work!",
                        "tm": 1797500100,
                        "utm": 0,
                        "reactions": [
                            {
                                "reaction_type": "roger",
                                "accounts": [{ "id": "100001" }, { "id": "200002" }]
                            },
                            {
                                "t": "moreSmile",
                                "accounts": [{ "id": 300003 }]
                            }
                        ]
                    }
                ]
            }
        });
        let live_msgs = parse_messages(&live_msg_json, 5001, 100001);
        assert_eq!(live_msgs.len(), 1);
        assert_eq!(live_msgs[0].reactions.len(), 2);
        assert_eq!(live_msgs[0].reactions[0].reaction_type, "roger");
        assert_eq!(live_msgs[0].reactions[0].count, 2);
        assert_eq!(live_msgs[0].reactions[0].account_ids, vec![100001, 200002]);
        assert!(live_msgs[0].reactions[0].reacted_by_me);
        assert_eq!(live_msgs[0].reactions[1].reaction_type, "moreSmile");
        assert_eq!(live_msgs[0].reactions[1].count, 1);
        assert_eq!(live_msgs[0].reactions[1].account_ids, vec![300003]);
        assert!(!live_msgs[0].reactions[1].reacted_by_me);

        let file_json = json!({
            "result": {
                "file_dat": {
                    "99": {
                        "fn": { "value": "spec.docx" },
                        "aid": "2002",
                        "fs": "12345",
                        "tm": 1700000300,
                        "download_url": "https://evil.example/steal.docx"
                    }
                }
            }
        });
        let files = parse_files(&file_json, 5001, "https://www.chatwork.com", None);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].file_id, 99);
        assert_eq!(files[0].filename, "spec.docx");
        // Untrusted foreign download_url must be sanitized back to Chatwork gateway!
        assert_eq!(
            files[0].download_url,
            "https://www.chatwork.com/gateway/download_file.php?file_id=99&bin=1"
        );
    }

    #[test]
    fn parse_update_events_extracts_new_edited_deleted_and_unread() {
        let payload = json!({
            "result": {
                "last_update_time": 1700009999,
                "update_info": {
                    "room_dat": {
                        "5001": {
                            "chat_list": [
                                { "id": "10", "aid": 2002, "msg": "hi", "tm": 1700009900, "utm": 0 },
                                { "id": "11", "aid": 2002, "msg": "edited", "tm": 1700009901, "utm": 1700009950 },
                                { "id": "12", "aid": 2002, "msg": "[deleted]", "tm": 1700009902 }
                            ],
                            "unread_num": 3,
                            "mention_num": 1,
                            "mytask_num": 2
                        }
                    }
                }
            }
        });
        let events = parse_update_events(&payload, 1001, "https://www.chatwork.com");
        assert!(events.iter().any(|e| matches!(e, UpdateEvent::SyncCursor { last_update_time: 1700009999 })));
        assert!(events.iter().any(|e| matches!(e, UpdateEvent::NewMessage(m) if m.message_id == "10")));
        assert!(events.iter().any(|e| matches!(e, UpdateEvent::EditedMessage(m) if m.message_id == "11")));
        assert!(events.iter().any(|e| matches!(e, UpdateEvent::DeletedMessage { room_id: 5001, message_id } if message_id == "12")));
        assert!(events.iter().any(|e| matches!(e, UpdateEvent::UnreadChanged { room_id: 5001, unread_num: 3, mention_num: 1, mytask_num: 2 })));
    }

    #[test]
    fn parse_init_load_handles_live_room_dat_sum_read_tasks_and_reverse_contact_direct_rooms() {
        let payload = json!({
            "status": { "success": true },
            "result": {
                "myid": 1001,
                "pin_list": [6001],
                "contact_dat": {
                    "1001": { "aid": 1001, "nm": "Binh", "av": "avatar/1001.png", "rid": 6003 },
                    "2002": { "aid": 2002, "nm": "Minh Tran", "av": "avatar/2002.png", "rid": 6002 }
                },
                "room_dat": {
                    "6001": {
                        "n": "Backend Core",
                        "s": 450,
                        "r": 447,
                        "m": 2,
                        "t": 2,
                        "ic": "ico_group",
                        "lt": 1700000100
                    },
                    "6002": {
                        "s": 500,
                        "r": 500,
                        "c": 1,
                        "lt": 1700000900
                    },
                    "6003": {
                        "s": 10,
                        "r": 10,
                        "lt": 1700000500
                    },
                    "6004": {
                        "n": "Deleted Group",
                        "tp": "canceled"
                    }
                }
            }
        });

        let data = parse_init_load(&payload, 0, "https://www.chatwork.com");
        // Canceled room 6004 must be filtered out.
        assert_eq!(data.rooms.len(), 3);

        // Pinned room 6001 sorts first; then 6002 (lt=900) before 6003 (lt=500).
        assert_eq!(data.rooms[0].room_id, 6001);
        assert_eq!(data.rooms[1].room_id, 6002);
        assert_eq!(data.rooms[2].room_id, 6003);

        let group = &data.rooms[0];
        assert_eq!(group.room_type, RoomType::Group);
        assert!(group.sticky);
        assert_eq!(group.unread_num, 3);
        assert_eq!(group.mention_num, 2);
        assert_eq!(group.mytask_num, 2);
        assert_eq!(
            group.icon_path,
            "https://appdata.chatwork.com/icon/ico_group.png"
        );

        let direct = &data.rooms[1];
        assert_eq!(direct.room_type, RoomType::Direct);
        assert_eq!(direct.name, "Minh Tran");
        assert_eq!(direct.mate_account_id, Some(2002));
        assert!(!direct.sticky); // s=500 MUST NOT set sticky=true!
        assert_eq!(direct.unread_num, 0); // c=1 MUST NOT produce 500-1=499 unread!
        assert_eq!(
            direct.icon_path,
            "https://appdata.chatwork.com/avatar/2002.png"
        );

        let my_chat = &data.rooms[2];
        assert_eq!(my_chat.room_type, RoomType::My);
        assert_eq!(my_chat.name, "My Chat");
        assert!(!my_chat.sticky);
    }

    #[test]
    fn resolve_chatwork_asset_url_handles_live_avatar_and_icon_formats() {
        let base = "https://www.chatwork.com";
        // Full URLs & protocol-relative URLs
        assert_eq!(
            resolve_chatwork_asset_url(base, "https://appdata.chatwork.com/avatar/12345.rsz.png"),
            "https://appdata.chatwork.com/avatar/12345.rsz.png"
        );
        assert_eq!(
            resolve_chatwork_asset_url(base, "//appdata.chatwork.com/avatar/12345.rsz.jpg"),
            "https://appdata.chatwork.com/avatar/12345.rsz.jpg"
        );
        assert_eq!(
            resolve_chatwork_asset_url(base, "appdata.chatwork.com/avatar/99.rsz.png"),
            "https://appdata.chatwork.com/avatar/99.rsz.png"
        );
        // Bare custom avatar filenames & hashed subpaths -> appdata.chatwork.com/avatar/
        assert_eq!(
            resolve_chatwork_asset_url(base, "12345.rsz.png"),
            "https://appdata.chatwork.com/avatar/12345.rsz.png"
        );
        assert_eq!(
            resolve_chatwork_asset_url(base, "1234/12345678.rsz.png"),
            "https://appdata.chatwork.com/avatar/1234/12345678.rsz.png"
        );
        // Relative /avatar/... and avatar/...
        assert_eq!(
            resolve_chatwork_asset_url(base, "/avatar/555.rsz.jpg"),
            "https://appdata.chatwork.com/avatar/555.rsz.jpg"
        );
        assert_eq!(
            resolve_chatwork_asset_url(base, "avatar/ico_default_red"),
            "https://appdata.chatwork.com/avatar/ico_default_red.png"
        );
        // Default user avatars live under /avatar/ (NOT /icon/ which returns 403!)
        assert_eq!(
            resolve_chatwork_asset_url(base, "ico_default_red"),
            "https://appdata.chatwork.com/avatar/ico_default_red.png"
        );
        assert_eq!(
            resolve_chatwork_asset_url(base, "ico_default_blue.png"),
            "https://appdata.chatwork.com/avatar/ico_default_blue.png"
        );
        assert_eq!(
            resolve_chatwork_asset_url(base, "ico_avatar_notfound"),
            "https://appdata.chatwork.com/avatar/ico_avatar_notfound.png"
        );
        assert_eq!(
            resolve_chatwork_asset_url(base, "default_green"),
            "https://appdata.chatwork.com/avatar/ico_default_green.png"
        );
        // Room preset icons live under /icon/
        assert_eq!(
            resolve_chatwork_asset_url(base, "ico_group"),
            "https://appdata.chatwork.com/icon/ico_group.png"
        );
        assert_eq!(
            resolve_chatwork_asset_url(base, "ico_project.png"),
            "https://appdata.chatwork.com/icon/ico_project.png"
        );
        assert_eq!(
            resolve_chatwork_asset_url(base, "meeting"),
            "https://appdata.chatwork.com/icon/ico_meeting.png"
        );
        // Invalid / non-asset values return empty string
        assert_eq!(resolve_chatwork_asset_url(base, "0"), "");
        assert_eq!(resolve_chatwork_asset_url(base, "42"), "");
        assert_eq!(resolve_chatwork_asset_url(base, "Hello I am an engineer"), "");
        assert_eq!(resolve_chatwork_asset_url(base, "javascript:alert(1)"), "");
        assert_eq!(resolve_chatwork_asset_url(base, "../secret.png"), "");

        // Protocol-relative & gateway-relative URLs in sanitize_chatwork_url
        assert_eq!(
            sanitize_chatwork_url(base, "//appdata.chatwork.com/thumbnail/99.png"),
            "https://appdata.chatwork.com/thumbnail/99.png"
        );
        assert_eq!(
            sanitize_chatwork_url(base, "gateway/download_file.php?file_id=77&bin=1"),
            "https://www.chatwork.com/gateway/download_file.php?file_id=77&bin=1"
        );
        assert_eq!(sanitize_chatwork_url(base, "//evil.example/a.png"), "");
    }

    #[test]
    fn parse_account_and_room_skip_zero_placeholders_and_read_compact_avatar_fields() {
        let acc_json = json!({
            "aid": 3003,
            "nm": "Linh",
            "av": "0",
            "avatar_image_src": "12345.rsz.png"
        });
        let acc = parse_account(&acc_json, None, "https://www.chatwork.com", true).unwrap();
        assert_eq!(
            acc.avatar_image_url,
            "https://appdata.chatwork.com/avatar/12345.rsz.png"
        );

        let room_json = json!({
            "n": "Design Team",
            "ic": 0,
            "ip": "ico_idea"
        });
        let room = parse_room(
            &room_json,
            Some(7001),
            0,
            1001,
            &HashMap::new(),
            "https://www.chatwork.com",
        )
        .unwrap();
        assert_eq!(
            room.icon_path,
            "https://appdata.chatwork.com/icon/ico_idea.png"
        );

        let room_i = json!({
            "n": "Custom Icon Room",
            "i": "555/998877.rsz.jpg"
        });
        let room2 = parse_room(
            &room_i,
            Some(7002),
            1,
            1001,
            &HashMap::new(),
            "https://www.chatwork.com",
        )
        .unwrap();
        assert_eq!(
            room2.icon_path,
            "https://appdata.chatwork.com/icon/555/998877.rsz.jpg"
        );
    }

    #[test]
    fn parse_categories_supports_all_init_load_locations_and_shapes() {
        // 1. Array of `{ category_id, name, room_id_list }` inside `my_dat.category_list`
        let payload_my_dat = json!({
            "result": {
                "myid": 1001,
                "my_dat": {
                    "category_list": [
                        { "category_id": 10, "name": "Engineering", "room_id_list": [101, "102"] },
                        { "category_id": 2, "name": "HR", "rooms": { "201": 1, "202": false } }
                    ]
                }
            }
        });
        let d1 = parse_init_load(&payload_my_dat, 0, "https://www.chatwork.com");
        assert_eq!(d1.categories.len(), 2);
        assert_eq!(d1.categories[0].id, "10");
        assert_eq!(d1.categories[0].room_ids, vec![101, 102]);
        assert_eq!(d1.categories[1].id, "2");
        assert_eq!(d1.categories[1].room_ids, vec![201]);

        // 2. `filter_dat` mixing built-in filters and nested custom categories + numeric key sorting
        let payload_filter = json!({
            "result": {
                "myid": 1001,
                "filter_dat": {
                    "all": { "type": "all", "name": "All" },
                    "10": { "name": "Second", "list": [501] },
                    "2": { "name": "First", "list": "502,503" },
                    "meta": { "selected": "all" }
                }
            }
        });
        let d2 = parse_init_load(&payload_filter, 0, "https://www.chatwork.com");
        assert_eq!(d2.categories.len(), 2);
        assert_eq!(d2.categories[0].id, "2");
        assert_eq!(d2.categories[0].name, "First");
        assert_eq!(d2.categories[0].room_ids, vec![502, 503]);
        assert_eq!(d2.categories[1].id, "10");
        assert_eq!(d2.categories[1].name, "Second");
        assert_eq!(d2.categories[1].room_ids, vec![501]);

        // 3. `room_category_dat` with explicit `order`
        let payload_room_cat = json!({
            "result": {
                "myid": 1001,
                "room_category_dat": {
                    "c1": { "name": "Late", "list": [1], "order": 2 },
                    "c2": { "name": "Early", "list": [2], "order": 1 }
                }
            }
        });
        let d3 = parse_init_load(&payload_room_cat, 0, "https://www.chatwork.com");
        assert_eq!(d3.categories.len(), 2);
        assert_eq!(d3.categories[0].name, "Early");
        assert_eq!(d3.categories[1].name, "Late");
    }

    #[test]
    fn parse_bookmarks_and_tasks_handle_nested_room_maps_and_init_load() {
        let nested_bm = json!({
            "status": { "success": true },
            "result": {
                "bookmark_dat": {
                    "5001": {
                        "184500001": {
                            "aid": 2002,
                            "msg": "Architecture RFC",
                            "tm": 1700000100,
                            "bm_tm": 1700000900
                        }
                    },
                    "5002": [
                        {
                            "id": "184500002",
                            "aid": 3003,
                            "msg": "Release checklist",
                            "tm": 1700000200,
                            "bookmarked_at": 1700000500
                        }
                    ]
                }
            }
        });
        let bms = parse_bookmarks(&nested_bm);
        assert_eq!(bms.len(), 2);
        assert_eq!(bms[0].room_id, 5001);
        assert_eq!(bms[0].message_id, "184500001");
        assert_eq!(bms[0].body, "Architecture RFC");
        assert_eq!(bms[0].created_at, 1700000900);
        assert_eq!(bms[1].room_id, 5002);
        assert_eq!(bms[1].message_id, "184500002");

        let chat_list_bm = json!({
            "status": { "success": true },
            "result": {
                "chat_list": [
                    {
                        "rid": 6001,
                        "id": "990001",
                        "aid": 1001,
                        "msg": "Saved note",
                        "tm": 1700001000
                    }
                ]
            }
        });
        let bms2 = parse_bookmarks(&chat_list_bm);
        assert_eq!(bms2.len(), 1);
        assert_eq!(bms2[0].room_id, 6001);
        assert_eq!(bms2[0].message_id, "990001");

        // `my_task_dat` nested as `room_id -> Array<task>` + `init_load` bookmarks
        let init_payload = json!({
            "result": {
                "myid": 1001,
                "my_task_dat": {
                    "5001": [
                        { "task_id": 77, "aid": 1001, "body": "Ship fix", "st": "open", "lt": 1700010000 }
                    ]
                },
                "bookmark_dat": {
                    "5001": {
                        "88001": { "aid": 2002, "msg": "Spec link", "tm": 1700000100 }
                    }
                }
            }
        });
        let init = parse_init_load(&init_payload, 0, "https://www.chatwork.com");
        assert_eq!(init.tasks.len(), 1);
        assert_eq!(init.tasks[0].task_id, 77);
        assert_eq!(init.tasks[0].room_id, 5001);
        assert_eq!(init.bookmarks.len(), 1);
        assert_eq!(init.bookmarks[0].message_id, "88001");

        // `extract_bookmarked_message_ids` from `load_chat.php?bookmark=1`
        let load_chat_bm = json!({
            "result": {
                "bookmark_list": ["184500001", { "chat_id": "184500002", "room_id": 5001 }]
            }
        });
        let bm_ids = extract_bookmarked_message_ids(&load_chat_bm, 5001);
        assert!(bm_ids.contains("184500001"));
        assert!(bm_ids.contains("184500002"));
    }

    #[test]
    fn candidate_avatar_urls_handles_group_icons_presets_and_rsz_fallbacks() {
        let base = "https://www.chatwork.com";

        // Verified presets keep a single exact URL (no wasted 403 retries) and never double-prefix `ico_ico_`.
        assert_eq!(
            candidate_avatar_urls("ico_group", base, true),
            vec!["https://appdata.chatwork.com/icon/ico_group.png"]
        );
        for preset in ["group", "study", "heart", "beer", "project", "travel"] {
            let expected = format!("https://appdata.chatwork.com/icon/ico_{preset}.png");
            assert_eq!(resolve_chatwork_room_icon_url(base, preset), expected);
            assert_eq!(
                resolve_chatwork_room_icon_url(base, &format!("ico_{preset}")),
                expected
            );
            assert_eq!(candidate_avatar_urls(preset, base, true), vec![expected]);
        }
        assert_eq!(
            candidate_avatar_urls("ico_default_blue", base, false),
            vec!["https://appdata.chatwork.com/avatar/ico_default_blue.png"]
        );

        // Custom `g_*` group icon tries `/icon/` variants FIRST, then `/avatar/` as last resort.
        assert_eq!(
            candidate_avatar_urls("g_12345.png", base, true),
            vec![
                "https://appdata.chatwork.com/icon/g_12345.png",
                "https://appdata.chatwork.com/icon/g_12345.rsz.png",
                "https://appdata.chatwork.com/avatar/g_12345.png",
                "https://appdata.chatwork.com/avatar/g_12345.rsz.png",
            ]
        );

        // Custom uploaded group icons (`RAXj5eWEMr.rsz.jpg`, `Lqjw31klAN.rsz.png`, `1234/123456.rsz.png`)
        // MUST try `/icon/` FIRST and fall back to `/avatar/` only as last resort!
        assert_eq!(
            resolve_chatwork_room_icon_url(base, "RAXj5eWEMr.rsz.jpg"),
            "https://appdata.chatwork.com/icon/RAXj5eWEMr.rsz.jpg"
        );
        assert_eq!(
            resolve_chatwork_room_icon_url(base, "Lqjw31klAN.rsz.png"),
            "https://appdata.chatwork.com/icon/Lqjw31klAN.rsz.png"
        );
        assert_eq!(
            resolve_chatwork_room_icon_url(base, "https://appdata.chatwork.com/icon/3729oKg8A5.rsz.png"),
            "https://appdata.chatwork.com/icon/3729oKg8A5.rsz.png"
        );
        assert_eq!(
            candidate_avatar_urls("RAXj5eWEMr.rsz.jpg", base, true),
            vec![
                "https://appdata.chatwork.com/icon/RAXj5eWEMr.rsz.jpg",
                "https://appdata.chatwork.com/icon/RAXj5eWEMr.jpg",
                "https://appdata.chatwork.com/avatar/RAXj5eWEMr.rsz.jpg",
                "https://appdata.chatwork.com/avatar/RAXj5eWEMr.jpg",
            ]
        );
        assert_eq!(
            candidate_avatar_urls("1234/123456.rsz.png", base, true),
            vec![
                "https://appdata.chatwork.com/icon/1234/123456.rsz.png",
                "https://appdata.chatwork.com/icon/1234/123456.png",
                "https://appdata.chatwork.com/avatar/1234/123456.rsz.png",
                "https://appdata.chatwork.com/avatar/1234/123456.png",
            ]
        );
        // Legacy cached `/avatar/` URL passed for a group still tries `/icon/` FIRST.
        assert_eq!(
            room_avatar_candidate_urls(
                "https://appdata.chatwork.com/avatar/RAXj5eWEMr.rsz.jpg",
                base,
                true
            ),
            vec![
                "https://appdata.chatwork.com/icon/RAXj5eWEMr.rsz.jpg",
                "https://appdata.chatwork.com/icon/RAXj5eWEMr.jpg",
                "https://appdata.chatwork.com/avatar/RAXj5eWEMr.rsz.jpg",
                "https://appdata.chatwork.com/avatar/RAXj5eWEMr.jpg",
            ]
        );

        // User avatar keeps `/avatar/` only (`.rsz.` + plain fallback) preserving exact extension.
        assert_eq!(
            candidate_avatar_urls("9999.rsz.jpg", base, false),
            vec![
                "https://appdata.chatwork.com/avatar/9999.rsz.jpg",
                "https://appdata.chatwork.com/avatar/9999.jpg",
            ]
        );

        // Numeric custom group icon ID >= 1000 tries `/icon/` before `/avatar/`.
        let numeric = candidate_avatar_urls("554433", base, true);
        assert_eq!(
            numeric,
            vec![
                "https://appdata.chatwork.com/icon/554433.rsz.png",
                "https://appdata.chatwork.com/icon/554433.png",
                "https://appdata.chatwork.com/icon/g_554433.png",
                "https://appdata.chatwork.com/avatar/554433.rsz.png",
                "https://appdata.chatwork.com/avatar/554433.png",
            ]
        );
        assert_eq!(
            candidate_avatar_urls("0", base, true),
            vec!["https://appdata.chatwork.com/icon/ico_group.png"]
        );
        assert!(candidate_avatar_urls("0", base, false).is_empty());
        assert!(candidate_avatar_urls("0/.", base, false).is_empty());
    }

    #[test]
    fn parse_room_maps_numeric_preset_icon_ids_and_defaults_omitted_group_icon_to_ico_group() {
        let base = "https://www.chatwork.com";
        let contacts = HashMap::new();

        // Official Chatwork Web `index.js` numeric preset table ("1".."17", "0" -> "group")
        let numeric_cases = [
            (0u64, "ico_group.png"),
            (1, "ico_group.png"),
            (2, "ico_check.png"),
            (3, "ico_document.png"),
            (4, "ico_meeting.png"),
            (5, "ico_event.png"),
            (6, "ico_project.png"),
            (7, "ico_business.png"),
            (8, "ico_study.png"),
            (9, "ico_security.png"),
            (10, "ico_star.png"),
            (11, "ico_idea.png"),
            (12, "ico_heart.png"),
            (13, "ico_magcup.png"),
            (14, "ico_beer.png"),
            (15, "ico_music.png"),
            (16, "ico_sports.png"),
            (17, "ico_travel.png"),
        ];

        for (code, filename) in numeric_cases {
            let expected = format!("https://appdata.chatwork.com/icon/{filename}");
            let code_str = code.to_string();
            assert_eq!(resolve_chatwork_room_icon_url(base, &code_str), expected);
            assert_eq!(candidate_avatar_urls(&code_str, base, true), vec![expected.clone()]);

            // Numeric JSON `ic: <code>`
            let room_num = parse_room(
                &json!({ "n": format!("Room {code}"), "ic": code }),
                Some(9000 + code),
                0,
                1001,
                &contacts,
                base,
            )
            .unwrap();
            assert_eq!(room_num.icon_path, expected);

            // String JSON `ic: "<code>"`
            let room_str = parse_room(
                &json!({ "n": format!("RoomStr {code}"), "ic": code_str }),
                Some(9100 + code),
                0,
                1001,
                &contacts,
                base,
            )
            .unwrap();
            assert_eq!(room_str.icon_path, expected);
        }

        // Omitted `ic` (or `ic: null`) on a Group room defaults to `ico_group.png`
        let omitted_group = parse_room(
            &json!({ "n": "Attendance infor_THKHN" }),
            Some(9201),
            0,
            1001,
            &contacts,
            base,
        )
        .unwrap();
        assert_eq!(omitted_group.room_type, RoomType::Group);
        assert_eq!(
            omitted_group.icon_path,
            "https://appdata.chatwork.com/icon/ico_group.png"
        );

        let null_ic_group = parse_room(
            &json!({ "n": "Công Đoàn THK", "ic": null }),
            Some(9202),
            0,
            1001,
            &contacts,
            base,
        )
        .unwrap();
        assert_eq!(
            null_ic_group.icon_path,
            "https://appdata.chatwork.com/icon/ico_group.png"
        );

        // `ic: 0` alongside explicit `ip: "ico_idea"` MUST still honor `ico_idea.png`
        let zero_ic_with_ip = parse_room(
            &json!({ "n": "Zero IC With IP", "ic": 0, "ip": "ico_idea" }),
            Some(9203),
            0,
            1001,
            &contacts,
            base,
        )
        .unwrap();
        assert_eq!(
            zero_ic_with_ip.icon_path,
            "https://appdata.chatwork.com/icon/ico_idea.png"
        );

        // Custom group icon filename STILL resolves directly to `/icon/<filename>`
        let custom_group = parse_room(
            &json!({ "n": "Custom Logo Group", "ic": "RAXj5eWEMr.rsz.jpg" }),
            Some(9204),
            0,
            1001,
            &contacts,
            base,
        )
        .unwrap();
        assert_eq!(
            custom_group.icon_path,
            "https://appdata.chatwork.com/icon/RAXj5eWEMr.rsz.jpg"
        );

        // Direct chat with missing/removed contact falls back cleanly to `ico_group.png`
        let orphan_dm = parse_room(
            &json!({ "n": "Removed Contact", "tp": 2 }),
            Some(9205),
            0,
            1001,
            &contacts,
            base,
        )
        .unwrap();
        assert_eq!(orphan_dm.room_type, RoomType::Direct);
        assert_eq!(
            orphan_dm.icon_path,
            "https://appdata.chatwork.com/icon/ico_group.png"
        );
    }

    #[test]
    fn parse_account_maps_empty_or_zero_dot_avatar_to_deterministic_default_and_preserves_extensions() {
        let base = "https://www.chatwork.com";

        // `"0/."` maps to `ico_default_<color>.png` using `account_id % 6`
        let acc_zero_dot = parse_account(
            &json!({ "aid": 600, "nm": "Blue User", "av": "0/." }),
            None,
            base,
            true,
        )
        .unwrap();
        assert_eq!(
            acc_zero_dot.avatar_image_url,
            "https://appdata.chatwork.com/avatar/ico_default_blue.png"
        );

        // Empty `av` maps deterministically by `account_id % 6`
        let acc_empty = parse_account(
            &json!({ "aid": 601, "nm": "Green User", "av": "" }),
            None,
            base,
            true,
        )
        .unwrap();
        assert_eq!(
            acc_empty.avatar_image_url,
            "https://appdata.chatwork.com/avatar/ico_default_green.png"
        );

        // Deleted user maps to `ico_avatar_notfound.png`
        let acc_deleted = parse_account(
            &json!({ "aid": 602, "nm": "Former Member", "av": "0/.", "is_deleted": true }),
            None,
            base,
            false,
        )
        .unwrap();
        assert_eq!(
            acc_deleted.avatar_image_url,
            "https://appdata.chatwork.com/avatar/ico_avatar_notfound.png"
        );

        // Real custom avatar overrides synthesized default during `merge_account`
        let mut merged = acc_zero_dot.clone();
        let richer = parse_account(
            &json!({ "aid": 600, "nm": "Blue User", "av": "600/custom.rsz.jpg" }),
            None,
            base,
            true,
        )
        .unwrap();
        assert_eq!(
            richer.avatar_image_url,
            "https://appdata.chatwork.com/avatar/600/custom.rsz.jpg"
        );
        merge_account(&mut merged, &richer);
        assert_eq!(
            merged.avatar_image_url,
            "https://appdata.chatwork.com/avatar/600/custom.rsz.jpg"
        );

        // Bare non-profile object `{ "id": 1 }` must NOT synthesize a bogus default avatar
        let bare = parse_account(&json!({ "id": 1 }), None, base, false).unwrap();
        assert!(bare.avatar_image_url.is_empty());

        // Group room with custom icon (`icon_preset: false`) resolves to `/icon/...` primary!
        let custom_group = parse_room(
            &json!({
                "n": "Design Guild",
                "icon_preset": false,
                "ip": "RAXj5eWEMr.rsz.jpg"
            }),
            Some(8899),
            0,
            1001,
            &HashMap::new(),
            base,
        )
        .unwrap();
        assert_eq!(
            custom_group.icon_path,
            "https://appdata.chatwork.com/icon/RAXj5eWEMr.rsz.jpg"
        );
    }

    #[test]
    fn parse_init_load_and_load_chat_extract_member_roles_and_accounts() {
        let init_json = json!({
            "result": {
                "myid": 1001,
                "contact_dat": {
                    "1001": { "aid": 1001, "nm": "Binh", "av": "1001.rsz.png" }
                },
                "account_dat": {
                    "2002": { "aid": 2002, "nm": "Tuan", "av": "2002.rsz.png" }
                },
                "room_dat": {
                    "8001": {
                        "n": "Core Team",
                        "ic": "g_8001.png",
                        "m": {
                            "1001": "admin",
                            "2002": 2,
                            "3003": "readonly"
                        }
                    }
                }
            }
        });
        let init = parse_init_load(&init_json, 0, "https://www.chatwork.com");
        assert!(init.accounts.contains_key(&1001));
        assert!(init.accounts.contains_key(&2002));
        let room = init.rooms.iter().find(|r| r.room_id == 8001).unwrap();
        assert_eq!(room.icon_path, "https://appdata.chatwork.com/icon/g_8001.png");
        assert_eq!(room.member_ids.len(), 3);
        assert_eq!(room.member_roles.get(&1001), Some(&RoomRole::Admin));
        assert_eq!(room.member_roles.get(&2002), Some(&RoomRole::Member));
        assert_eq!(room.member_roles.get(&3003), Some(&RoomRole::Readonly));

        // `load_chat.php` with `account_dat`, `member_dat`, and inline message sender info
        let load_chat_json = json!({
            "result": {
                "account_dat": {
                    "4004": { "aid": 4004, "nm": "Huy", "av": "4004.rsz.png" }
                },
                "member_dat": {
                    "1001": "admin",
                    "4004": "member",
                    "5005": { "role": "readonly", "nm": "Mai", "av": "5005.rsz.png" }
                },
                "chat_list": [
                    {
                        "id": "190001",
                        "aid": 6006,
                        "nm": "External Guest",
                        "av": "ico_default_green",
                        "msg": "Hello team!",
                        "tm": 1700001000
                    }
                ]
            }
        });
        let accounts = parse_response_accounts(&load_chat_json, Some(8001), "https://www.chatwork.com");
        assert!(accounts.iter().any(|a| a.account_id == 4004 && a.name == "Huy"));
        assert!(accounts.iter().any(|a| a.account_id == 5005 && a.name == "Mai"));
        assert!(accounts.iter().any(|a| {
            a.account_id == 6006
                && a.name == "External Guest"
                && a.avatar_image_url == "https://appdata.chatwork.com/avatar/ico_default_green.png"
        }));

        let acc_map: HashMap<u64, Account> = accounts
            .iter()
            .cloned()
            .map(|a| (a.account_id, a))
            .collect();
        let members = parse_response_room_members(&load_chat_json, 8001, &acc_map, "https://www.chatwork.com");
        assert_eq!(members.len(), 3);
        assert_eq!(members[0].account_id, 1001);
        assert_eq!(members[0].role, RoomRole::Admin);
        let huy = members.iter().find(|m| m.account_id == 4004).unwrap();
        assert_eq!(huy.name, "Huy");
        assert_eq!(huy.role, RoomRole::Member);
        let mai = members.iter().find(|m| m.account_id == 5005).unwrap();
        assert_eq!(mai.name, "Mai");
        assert_eq!(mai.role, RoomRole::Readonly);
    }

    #[test]
    fn room_role_strict_and_readonly_detection_ignore_stringified_read_counts() {
        assert_eq!(RoomRole::try_from_str_strict("admin"), Some(RoomRole::Admin));
        assert_eq!(RoomRole::try_from_str_strict("normal"), Some(RoomRole::Member));
        assert_eq!(RoomRole::try_from_str_strict("ro"), Some(RoomRole::Readonly));
        assert_eq!(RoomRole::try_from_str_strict("viewer"), Some(RoomRole::Readonly));
        assert_eq!(RoomRole::try_from_str_strict("42"), None);
        assert_eq!(RoomRole::from_str_tolerant("ro"), RoomRole::Readonly);
        assert_eq!(RoomRole::from_str_tolerant("viewer"), RoomRole::Readonly);

        // Stringified read count `"r": "42"` MUST NOT short-circuit `m[my_id] = "readonly"`.
        let r1 = parse_room(
            &json!({
                "n": "Announcements",
                "r": "42",
                "s": 42,
                "m": { "1001": "readonly", "2002": "admin" }
            }),
            Some(9001),
            0,
            1001,
            &HashMap::new(),
            "https://www.chatwork.com",
        )
        .unwrap();
        assert_eq!(r1.role, RoomRole::Readonly);

        // `"readonly"` member array must set `my_id` to Readonly WITHOUT marking admins readonly.
        let r2_readonly = parse_room(
            &json!({
                "n": "Company Broadcast",
                "admin": [2002],
                "readonly": [1001]
            }),
            Some(9002),
            0,
            1001,
            &HashMap::new(),
            "https://www.chatwork.com",
        )
        .unwrap();
        assert_eq!(r2_readonly.role, RoomRole::Readonly);

        let r2_admin = parse_room(
            &json!({
                "n": "Company Broadcast",
                "admin": [2002],
                "readonly": [1001]
            }),
            Some(9002),
            0,
            2002,
            &HashMap::new(),
            "https://www.chatwork.com",
        )
        .unwrap();
        assert_eq!(r2_admin.role, RoomRole::Admin);

        // Explicit non-writable / frozen / archived flags must force Readonly.
        for extra in [
            json!({ "n": "Frozen", "m": { "1001": "member" }, "frozen": true }),
            json!({ "n": "NoPost", "m": { "1001": "member" }, "can_post": false }),
            json!({ "n": "DisablePost", "m": { "1001": "member" }, "disable_post": 1 }),
            json!({ "n": "Archived", "m": { "1001": "admin" }, "is_archived": true }),
            json!({ "n": "CompactRo", "r": "ro" }),
        ] {
            let rm = parse_room(
                &extra,
                Some(9003),
                0,
                1001,
                &HashMap::new(),
                "https://www.chatwork.com",
            )
            .unwrap();
            assert_eq!(rm.role, RoomRole::Readonly, "failed for payload {extra}");
        }

        // `parse_messages` supports `old_chat_list`, `chat_dat`, `chat_history`, and `data.chat_list`.
        for payload in [
            json!({ "result": { "old_chat_list": [{ "id": "101", "aid": 2, "msg": "a", "tm": 1 }] } }),
            json!({ "result": { "chat_dat": [{ "id": "101", "aid": 2, "msg": "a", "tm": 1 }] } }),
            json!({ "result": { "chat_history": [{ "id": "101", "aid": 2, "msg": "a", "tm": 1 }] } }),
            json!({ "result": { "data": { "chat_list": [{ "id": "101", "aid": 2, "msg": "a", "tm": 1 }] } } }),
        ] {
            let msgs = parse_messages(&payload, 5001, 1001);
            assert_eq!(msgs.len(), 1, "failed for payload {payload}");
            assert_eq!(msgs[0].message_id, "101");
        }
    }

    #[test]
    fn parse_categories_handles_json_stringified_payloads_dynamic_keys_and_room_list_aliases() {
        // 1. JSON-stringified `category_dat`
        let stringified = json!({
            "result": {
                "myid": 1001,
                "category_dat": r#"{"11":{"name":"Clients","rooms_id":[5001,5002]},"12":{"name":"Internal","rid_list":["6001"]}}"#
            }
        });
        let d1 = parse_init_load(&stringified, 0, "https://www.chatwork.com");
        assert_eq!(d1.categories.len(), 2);
        assert_eq!(d1.categories[0].id, "11");
        assert_eq!(d1.categories[0].name, "Clients");
        assert_eq!(d1.categories[0].room_ids, vec![5001, 5002]);
        assert_eq!(d1.categories[1].id, "12");
        assert_eq!(d1.categories[1].room_ids, vec![6001]);

        // 2. Dynamic `*category*` / `*cat_dat*` key inside `setting_dat` + `room_id_dat` / `chat_list` aliases
        let dynamic_key = json!({
            "result": {
                "myid": 1001,
                "setting_dat": {
                    "sidebar_user_category_map": [
                        { "id": "cat-a", "name": "Ops", "room_id_dat": { "7001": 1, "7002": true } },
                        { "id": "cat-b", "name": "QA", "chat_list": [8001] },
                        { "id": "cat-c", "name": "Design", "room_dat": [9001] }
                    ]
                }
            }
        });
        let d2 = parse_init_load(&dynamic_key, 0, "https://www.chatwork.com");
        assert_eq!(d2.categories.len(), 3);
        assert_eq!(d2.categories[0].name, "Ops");
        assert_eq!(d2.categories[0].room_ids, vec![7001, 7002]);
        assert_eq!(d2.categories[1].name, "QA");
        assert_eq!(d2.categories[1].room_ids, vec![8001]);
        assert_eq!(d2.categories[2].name, "Design");
        assert_eq!(d2.categories[2].room_ids, vec![9001]);

        // 3. Dynamic `*cat_dat*` key at top level of `result` with JSON-stringified array
        let cat_dat_str = json!({
            "result": {
                "myid": 1001,
                "my_cat_dat": r#"[{"category_id": 99, "name": "VIP", "list": [1234]}]"#
            }
        });
        let d3 = parse_init_load(&cat_dat_str, 0, "https://www.chatwork.com");
        assert_eq!(d3.categories.len(), 1);
        assert_eq!(d3.categories[0].id, "99");
        assert_eq!(d3.categories[0].name, "VIP");
        assert_eq!(d3.categories[0].room_ids, vec![1234]);
    }

    #[test]
    fn pinned_and_direct_chat_detection_avoid_false_positives_and_honor_nested_pin_lists() {
        let payload = json!({
            "result": {
                "myid": 1001,
                "setting_dat": {
                    "pin_list": [9102]
                },
                "my_status": {
                    "favorite_rooms": { "9103": true }
                },
                "contact_dat": {
                    "2002": { "aid": 2002, "nm": "Lan Pham", "av": "2002.rsz.png" },
                    "3003": { "aid": 3003, "nm": "Duc Le", "av": "3003.rsz.png" }
                },
                "room_dat": {
                    "9101": {
                        "n": "Brand New Group",
                        "s": 1,
                        "r": 0,
                        "lt": 1700001000
                    },
                    "9102": {
                        "n": "Pinned via Setting",
                        "s": 50,
                        "r": 50,
                        "lt": 1700000900
                    },
                    "9103": {
                        "n": "Pinned via MyStatus",
                        "s": 12,
                        "r": 12,
                        "lt": 1700000800
                    },
                    "9104": {
                        "n": "Pinned via st flag",
                        "st": 1,
                        "s": 30,
                        "r": 30,
                        "lt": 1700000700
                    },
                    "9105": {
                        "n": "Lan Pham",
                        "m": { "1001": "member", "2002": "member" },
                        "s": 5,
                        "r": 5,
                        "lt": 1700000600
                    },
                    "9106": {
                        "n": "Two-Person Project",
                        "m": { "1001": "admin", "2002": "member" },
                        "s": 5,
                        "r": 5,
                        "lt": 1700000500
                    },
                    "9107": {
                        "n": "Custom Direct Label",
                        "tp": 2,
                        "m": { "1001": "member", "3003": "member" },
                        "s": 3,
                        "r": 3,
                        "lt": 1700000400
                    }
                }
            }
        });

        let init = parse_init_load(&payload, 0, "https://www.chatwork.com");

        // 1-message unread room (`s: 1, r: 0`) MUST be unread=1 and NOT pinned!
        let r_new = init.rooms.iter().find(|r| r.room_id == 9101).unwrap();
        assert!(!r_new.sticky);
        assert_eq!(r_new.unread_num, 1);
        assert_eq!(r_new.room_type, RoomType::Group);

        // `setting_dat.pin_list`, `my_status.favorite_rooms`, and per-room `st: 1` MUST be pinned!
        assert!(init.rooms.iter().find(|r| r.room_id == 9102).unwrap().sticky);
        assert!(init.rooms.iter().find(|r| r.room_id == 9103).unwrap().sticky);
        assert!(init.rooms.iter().find(|r| r.room_id == 9104).unwrap().sticky);

        // 2-member direct chat with populated `n` matching contact name -> `RoomType::Direct`!
        let r_dm = init.rooms.iter().find(|r| r.room_id == 9105).unwrap();
        assert_eq!(r_dm.room_type, RoomType::Direct);
        assert_eq!(r_dm.mate_account_id, Some(2002));
        assert_eq!(r_dm.icon_path, "https://appdata.chatwork.com/avatar/2002.rsz.png");

        // 2-member group chat with custom project name != contact name -> stays `RoomType::Group`!
        let r_grp = init.rooms.iter().find(|r| r.room_id == 9106).unwrap();
        assert_eq!(r_grp.room_type, RoomType::Group);

        // Explicit `tp: 2` with populated `n` -> `RoomType::Direct`!
        let r_tp2 = init.rooms.iter().find(|r| r.room_id == 9107).unwrap();
        assert_eq!(r_tp2.room_type, RoomType::Direct);
        assert_eq!(r_tp2.mate_account_id, Some(3003));
    }

    #[test]
    fn parse_bookmarks_message_list_and_room_invite_link_fields() {
        // 1. `load_my_bookmark_messages.php` returns `result.bookmark_message_list` with
        //    `room_id`/`rid`, `message_id`/`chat_id`/`id`, `account_id`/`aid`, `body`/`msg`, `createdAt`.
        let bm_payload = json!({
            "status": { "success": true },
            "result": {
                "bookmark_message_list": [
                    {
                        "room_id": 5001,
                        "message_id": "184500001",
                        "account_id": 2002,
                        "body": "Important deployment note",
                        "createdAt": 1700001234
                    },
                    {
                        "rid": 5002,
                        "chat_id": "184500002",
                        "aid": 3003,
                        "msg": "Compact alias bookmark",
                        "tm": 1700002000
                    }
                ]
            }
        });
        let bookmarks = parse_bookmarks(&bm_payload);
        assert_eq!(bookmarks.len(), 2);
        assert_eq!(bookmarks[0].room_id, 5002);
        assert_eq!(bookmarks[0].message_id, "184500002");
        assert_eq!(bookmarks[0].account_id, 3003);
        assert_eq!(bookmarks[0].body, "Compact alias bookmark");
        assert_eq!(bookmarks[0].send_time, 1700002000);
        assert_eq!(bookmarks[1].room_id, 5001);
        assert_eq!(bookmarks[1].message_id, "184500001");
        assert_eq!(bookmarks[1].account_id, 2002);
        assert_eq!(bookmarks[1].body, "Important deployment note");
        assert_eq!(bookmarks[1].send_time, 1700001234);
        assert_eq!(bookmarks[1].created_at, 1700001234);

        let ids_5001 = extract_bookmarked_message_ids(&bm_payload, 5001);
        assert!(ids_5001.contains("184500001"));
        assert!(!ids_5001.contains("184500002"));

        // 2. `parse_room` + `extract_room_invite_link`: `link`, `link_code`, `public`,
        //    `public_description`, `join_need_accept` with bare slug -> `https://.../g/{code}`.
        let contacts = HashMap::new();
        let room_slug = json!({
            "n": "Public Engineering",
            "t": "group",
            "public": 1,
            "link_code": "eng-invite-42",
            "public_description": "Join the core engineering room",
            "join_need_accept": 1
        });
        let parsed_slug = parse_room(
            &room_slug,
            Some(8801),
            0,
            1001,
            &contacts,
            "https://www.chatwork.com",
        )
        .expect("room with link_code should parse");
        assert!(parsed_slug.invite_link_enabled);
        assert_eq!(
            parsed_slug.invite_link_url.as_deref(),
            Some("https://www.chatwork.com/g/eng-invite-42")
        );
        let invite_info =
            extract_room_invite_link(room_slug.as_object().unwrap(), "https://www.chatwork.com");
        assert!(invite_info.enabled);
        assert_eq!(invite_info.code, "eng-invite-42");
        assert_eq!(invite_info.url, "https://www.chatwork.com/g/eng-invite-42");
        assert!(invite_info.need_acceptance);
        assert_eq!(invite_info.description, "Join the core engineering room");

        // Bare slug in `link` + disabled `public: 0`
        let room_disabled = json!({
            "n": "Private Group",
            "t": "group",
            "public": 0,
            "link": "dormant-slug"
        });
        let parsed_disabled = parse_room(
            &room_disabled,
            Some(8802),
            1,
            1001,
            &contacts,
            "https://kcw.kddi.ne.jp",
        )
        .expect("disabled invite room should parse");
        assert!(!parsed_disabled.invite_link_enabled);
        assert_eq!(
            parsed_disabled.invite_link_url.as_deref(),
            Some("https://kcw.kddi.ne.jp/g/dormant-slug")
        );

        // Numeric flag `link: 0` with empty `link_code` must NOT become `/g/0`
        let room_no_link = json!({
            "n": "No Link Group",
            "t": "group",
            "link": 0,
            "link_code": ""
        });
        let parsed_no_link = parse_room(
            &room_no_link,
            Some(8803),
            2,
            1001,
            &contacts,
            "https://www.chatwork.com",
        )
        .expect("no-link room should parse");
        assert!(!parsed_no_link.invite_link_enabled);
        assert_eq!(parsed_no_link.invite_link_url, None);
    }

    #[test]
    fn parse_task_handles_live_chatwork_tn_bid_cid_and_done_datetime_wire_keys() {
        let payload = json!({
            "status": { "success": true },
            "result": {
                "task_dat": {
                    "512345678": {
                        "id": "512345678",
                        "rid": "433620062",
                        "tn": "Review PR #144",
                        "bid": "100001",
                        "aid": 22334455,
                        "lt": 1797490000,
                        "limit_type": "date",
                        "st": "open",
                        "cid": "2185308580100833280",
                        "tm": 1797400000,
                        "group_key": "uuid",
                        "done_datetime": "0000-00-00 00:00:00"
                    },
                    "512345679": {
                        "id": "512345679",
                        "rid": "433620062",
                        "tn": "Deploy hotfix v2.26.22",
                        "bid": 100001,
                        "aid": "22334455",
                        "lt": "1797490100",
                        "limit_type": "time",
                        "cid": "",
                        "done_datetime": "2026-12-17 14:30:00"
                    }
                }
            }
        });

        let tasks = parse_tasks(&payload, None);
        assert_eq!(tasks.len(), 2);

        let open_task = tasks.iter().find(|t| t.task_id == 512345678).unwrap();
        assert_eq!(open_task.room_id, 433620062);
        assert_eq!(open_task.body, "Review PR #144");
        assert_eq!(open_task.assigned_by_account_id, 100001);
        assert_eq!(open_task.account_id, 22334455);
        assert_eq!(
            open_task.message_id.as_deref(),
            Some("2185308580100833280")
        );
        assert_eq!(open_task.limit_time, 1797490000);
        assert_eq!(open_task.limit_type, TaskLimitType::Date);
        assert_eq!(open_task.status, TaskStatus::Open);
        assert_eq!(open_task.done_time, 0);
        assert_eq!(open_task.group_key, "uuid");
        assert!(open_task.group_assignments.is_empty());

        // When explicit `status`/`st`/`done` is absent and `done_datetime` is non-zero,
        // `done_time` parses from `YYYY-MM-DD HH:MM:SS` and classifies `TaskStatus::Done`.
        let done_task = tasks.iter().find(|t| t.task_id == 512345679).unwrap();
        assert_eq!(done_task.room_id, 433620062);
        assert_eq!(done_task.body, "Deploy hotfix v2.26.22");
        assert_eq!(done_task.assigned_by_account_id, 100001);
        assert_eq!(done_task.account_id, 22334455);
        assert_eq!(done_task.message_id, None);
        assert_eq!(done_task.limit_time, 1797490100);
        assert_eq!(done_task.limit_type, TaskLimitType::Time);
        assert_eq!(done_task.status, TaskStatus::Done);
        assert!(done_task.done_time > 0);
    }

    #[test]
    fn parse_init_load_extracts_live_last_id_and_pusher_config() {
        let live_last_id = "123456_0000000000000000000000000000000012345";
        let payload = json!({
            "status": { "success": true },
            "result": {
                "myid": 100001,
                "last_id": live_last_id,
                "update_info": {
                    "num": 42,
                    "last_update_time": 1797490123
                },
                "pusher": {
                    "key": "cw_live_key_abc123",
                    "cluster": "chatwork",
                    "channel_name": "private-user-100001",
                    "event_name": "update"
                },
                "room_dat": {}
            }
        });

        let init = parse_init_load(&payload, 0, "https://www.chatwork.com");
        assert_eq!(init.initial_last_id, live_last_id);
        assert_eq!(
            init.pusher,
            Some(PusherConfig {
                key: "cw_live_key_abc123".into(),
                cluster: "chatwork".into(),
                channel_name: "private-user-100001".into(),
                event_name: "update".into(),
            })
        );

        // Missing cluster/event_name fall back to defaults `"chatwork"` and `"update"`;
        // `update_info.last_id` is used when top-level `result.last_id` is absent.
        let fallback_payload = json!({
            "status": { "success": true },
            "result": {
                "myid": 100001,
                "update_info": {
                    "last_id": "654321_0000000000000000000000000000000099999"
                },
                "pusher": {
                    "key": "cw_key_only",
                    "channel_name": "private-user-99"
                }
            }
        });
        let init_fb = parse_init_load(&fallback_payload, 0, "https://www.chatwork.com");
        assert_eq!(
            init_fb.initial_last_id,
            "654321_0000000000000000000000000000000099999"
        );
        assert_eq!(
            init_fb.pusher,
            Some(PusherConfig {
                key: "cw_key_only".into(),
                cluster: "chatwork".into(),
                channel_name: "private-user-99".into(),
                event_name: "update".into(),
            })
        );

        // Incomplete pusher object (missing channel_name) yields None.
        let no_channel = json!({
            "status": { "success": true },
            "result": {
                "pusher": { "key": "cw_key_only" }
            }
        });
        assert_eq!(
            parse_init_load(&no_channel, 1, "https://www.chatwork.com").pusher,
            None
        );
    }

    #[test]
    fn parse_update_info_signals_decodes_live_compact_room_map_and_ignores_idle_empty_maps() {
        // 1. Live idle get_update.php response -> zero signals
        let idle = json!({
            "status": { "success": true },
            "result": {
                "announce_id": 123,
                "last_id": "123456_0000000000000000000000000000000000001",
                "update_info": {
                    "account": {},
                    "announce_room": {},
                    "category": {},
                    "contact": {},
                    "num": 0,
                    "room": {},
                    "team": false
                }
            }
        });
        let idle_sig = parse_update_info_signals(&idle);
        assert!(idle_sig.room_signals.is_empty());
        assert!(!idle_sig.categories_changed);
        assert!(!idle_sig.contacts_changed);

        // 2. Live active get_update.php response with compact room signals
        let active = json!({
            "status": { "success": true },
            "result": {
                "last_id": "123456_0000000000000000000000000000000000002",
                "update_info": {
                    "num": 3,
                    "room": {
                        "100": {
                            "i": 1,
                            "lt": 1797500123,
                            "received_mention": { "add": ["2185001"] },
                            "ce": { "2184999": 1 },
                            "cd": { "2184990": 1 },
                            "reaction": { "2184995": 1 },
                            "tc": { "512": 0 }
                        },
                        "200": {
                            "rd": 1
                        },
                        "300": {
                            "rd": 1,
                            "a": 1,
                            "s": 0
                        }
                    },
                    "category": { "1": 1 },
                    "contact": { "a": [4455] }
                }
            }
        });
        let parsed = parse_update_info_signals(&active);
        assert!(parsed.categories_changed);
        assert!(parsed.contacts_changed);
        assert_eq!(parsed.room_signals.len(), 3);

        let r100 = &parsed.room_signals[0];
        assert_eq!(r100.room_id, 100);
        assert!(r100.info_changed);
        assert_eq!(r100.last_update_time, 1797500123);
        assert_eq!(r100.mention_msg_ids, vec!["2185001"]);
        assert_eq!(r100.edited_msg_ids, vec!["2184999"]);
        assert_eq!(r100.deleted_msg_ids, vec!["2184990"]);
        assert_eq!(r100.reaction_msg_ids, vec!["2184995"]);
        assert!(r100.tasks_changed);
        assert!(!r100.removed);

        let r200 = &parsed.room_signals[1];
        assert_eq!(r200.room_id, 200);
        assert!(r200.removed);

        // `rd: 1` with `a: 1` is treated as added (not removed); `s: 0` (unpin) sets `meta_or_pin_changed`
        let r300 = &parsed.room_signals[2];
        assert_eq!(r300.room_id, 300);
        assert!(r300.added);
        assert!(!r300.removed);
        assert!(r300.meta_or_pin_changed);
    }

    #[test]
    fn chatwork_profile_url_validates_id_and_blocks_injection() {
        assert_eq!(
            chatwork_profile_url("alice_dev").as_deref(),
            Some("https://www.chatwork.com/alice_dev")
        );
        assert_eq!(
            chatwork_profile_url("  @john.doe-42  ").as_deref(),
            Some("https://www.chatwork.com/john.doe-42")
        );
        for invalid in [
            "",
            "   ",
            "@",
            ".",
            "..",
            "../admin",
            "alice..bob",
            "alice/profile",
            "alice\\profile",
            "alice?x=1",
            "alice#frag",
            "alice bob",
            "https://evil.test/x",
            "nguyễn",
        ] {
            assert_eq!(
                chatwork_profile_url(invalid),
                None,
                "expected None for invalid chatwork_id {invalid:?}"
            );
        }
    }

    #[test]
    fn public_invite_link_flag_p_does_not_auto_pin_groups_and_s_pin_works_on_empty_or_private_rooms() {
        let payload = json!({
            "status": { "success": true },
            "result": {
                "myid": 100001,
                "room_dat": {
                    // Live Chatwork group with public invite link enabled (`p: 1`, `ln: "team-slug"`), NOT pinned (`s` omitted)
                    "7101": {
                        "tp": 1,
                        "n": "Engineering Group",
                        "c": 120,
                        "r": 120,
                        "f": 4,
                        "t": 2,
                        "lt": 1700002000,
                        "mid": 100001,
                        "mute": 0,
                        "m": { "100001": 1, "100002": 2 },
                        "p": 1,
                        "ln": "team-slug",
                        "ja": 1
                    },
                    // Pinned private group (`p: 0`, `s: 1`, `c: 50`) — `p: 0` MUST NOT suppress `s: 1`!
                    "7102": {
                        "tp": 1,
                        "n": "Private Pinned Group",
                        "c": 50,
                        "r": 48,
                        "f": 0,
                        "t": 0,
                        "lt": 1700001900,
                        "mid": 100001,
                        "mute": 0,
                        "m": { "100001": 1, "100002": 2 },
                        "p": 0,
                        "s": 1
                    },
                    // Newly created pinned empty room (`c: 0`, `r: 0`, `s: 1`) MUST be sticky!
                    "7103": {
                        "tp": 1,
                        "n": "Fresh Pinned Room",
                        "c": 0,
                        "r": 0,
                        "f": 0,
                        "t": 0,
                        "lt": 1700001800,
                        "mid": 100001,
                        "mute": 0,
                        "m": { "100001": 1 },
                        "p": 1,
                        "ln": "9876543210",
                        "s": "1"
                    },
                    // Legacy synthetic 1-message unread room (`s: 1`, `r: 0`, NO `c`) MUST stay unpinned!
                    "7104": {
                        "n": "Legacy One Msg Unread",
                        "s": 1,
                        "r": 0,
                        "lt": 1700001700
                    }
                }
            }
        });

        let init = parse_init_load(&payload, 100001, "https://www.chatwork.com");

        let r7101 = init.rooms.iter().find(|r| r.room_id == 7101).unwrap();
        assert!(!r7101.sticky, "p: 1 (public invite link) must NEVER auto-pin group");
        assert!(r7101.invite_link_enabled);
        assert_eq!(
            r7101.invite_link_url.as_deref(),
            Some("https://www.chatwork.com/g/team-slug")
        );

        let r7102 = init.rooms.iter().find(|r| r.room_id == 7102).unwrap();
        assert!(r7102.sticky, "p: 0 must NOT block real s: 1 sticky pin");
        assert!(!r7102.invite_link_enabled);
        assert_eq!(r7102.unread_num, 2);

        let r7103 = init.rooms.iter().find(|r| r.room_id == 7103).unwrap();
        assert!(r7103.sticky, "newly created empty room with c: 0, r: 0, s: \"1\" must stay pinned");
        assert_eq!(r7103.last_update_time, 1700001800, "numeric ln slug must not override lt");
        assert_eq!(
            r7103.invite_link_url.as_deref(),
            Some("https://www.chatwork.com/g/9876543210")
        );

        let r7104 = init.rooms.iter().find(|r| r.room_id == 7104).unwrap();
        assert!(!r7104.sticky, "legacy synthetic s: 1, r: 0 without c must remain unpinned");
        assert_eq!(r7104.unread_num, 1);
    }

    #[test]
    fn parse_account_extracts_all_detail_profile_and_cover_fields() {
        let compact = json!({
            "aid": 99001,
            "gid": 4200,
            "name": "Minh Tran",
            "cwid": "minh_thk",
            "onm": "THK Holdings",
            "dp": "Core Platform",
            "tt": "Staff Engineer",
            "ad": "Hanoi, Vietnam",
            "url": "https://thk.example.com",
            "mail": "minh@example.com",
            "otel": "+84-24-1111-2222",
            "etel": "1042",
            "mtel": "+84-90-333-4444",
            "intro": "Building native Rust apps",
            "fb": "minhtran.dev",
            "tw": "minh_rs",
            "sp": "minh.skype",
            "av": "99001.rsz.png",
            "cv": "99001_cover.jpg",
            "is_deleted": false
        });
        let acc = parse_account(&compact, None, "https://www.chatwork.com", false)
            .expect("compact detail profile should parse");
        assert_eq!(acc.account_id, 99001);
        assert_eq!(acc.organization_id, 4200);
        assert_eq!(acc.name, "Minh Tran");
        assert_eq!(acc.chatwork_id, "minh_thk");
        assert_eq!(acc.organization_name, "THK Holdings");
        assert_eq!(acc.department, "Core Platform");
        assert_eq!(acc.title, "Staff Engineer");
        assert_eq!(acc.address, "Hanoi, Vietnam");
        assert_eq!(acc.url, "https://thk.example.com");
        assert_eq!(acc.mail, "minh@example.com");
        assert_eq!(acc.tel_organization, "+84-24-1111-2222");
        assert_eq!(acc.tel_extension, "1042");
        assert_eq!(acc.tel_mobile, "+84-90-333-4444");
        assert_eq!(acc.introduction, "Building native Rust apps");
        assert_eq!(acc.facebook, "minhtran.dev");
        assert_eq!(acc.twitter, "minh_rs");
        assert_eq!(acc.skype, "minh.skype");
        assert_eq!(
            acc.avatar_image_url,
            "https://appdata.chatwork.com/avatar/99001.rsz.png"
        );
        assert_eq!(
            acc.cover_image_url,
            "https://appdata.chatwork.com/cover/99001_cover.jpg"
        );

        // Verbose `send_profile_setting.php` result keys
        let verbose = json!({
            "name": "Minh Tran Updated",
            "orgname": "THK Labs",
            "department": "Desktop",
            "title": "Principal Engineer",
            "address": "Tokyo",
            "url": "https://example.org",
            "email": "minh2@example.org",
            "tel_organization": "03-0000-1111",
            "tel_extension": "200",
            "tel_mobile": "090-1111-2222",
            "introduction": "Hello!",
            "facebook": "fb2",
            "twitter": "tw2",
            "skype": "sp2"
        });
        let acc2 = parse_account(&verbose, Some(99001), "https://www.chatwork.com", false)
            .expect("verbose profile response should parse");
        assert_eq!(acc2.name, "Minh Tran Updated");
        assert_eq!(acc2.organization_name, "THK Labs");
        assert_eq!(acc2.department, "Desktop");
        assert_eq!(acc2.title, "Principal Engineer");
        assert_eq!(acc2.address, "Tokyo");
        assert_eq!(acc2.mail, "minh2@example.org");
        assert_eq!(acc2.tel_organization, "03-0000-1111");
        assert_eq!(acc2.tel_extension, "200");
        assert_eq!(acc2.tel_mobile, "090-1111-2222");
        assert_eq!(acc2.introduction, "Hello!");
        assert_eq!(acc2.facebook, "fb2");
        assert_eq!(acc2.twitter, "tw2");
        assert_eq!(acc2.skype, "sp2");
        assert_eq!(resolve_chatwork_cover_url("https://www.chatwork.com", "0"), "");
    }
}
