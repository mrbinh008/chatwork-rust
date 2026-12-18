//! Multi-provider AI Assistant client (`reqwest` + `serde_json` + headless CLI + MCP HTTP/SSE).
//!
//! Supports:
//! - OpenAI-compatible HTTP chat completions (`OpenAI`, `OpenRouter`, `Groq`, `Ollama`, `Custom`)
//! - Google Gemini (`POST {base_url}/models/{model}:generateContent` with `x-goog-api-key`)
//! - Anthropic Claude (`POST {base_url}/messages` with `x-api-key` + `anthropic-version: 2023-06-01`)
//! - Local AI CLIs (`AgyCli`, `CodexCli`, `ClaudeCli`, `GeminiCli`, `CustomCli`) with Windows
//!   `CREATE_NO_WINDOW`, UTF-8 stdin piping, ANSI stripping, and 90-second kill-on-timeout
//! - MCP Server over HTTP / Web (`McpHttp`) using JSON-RPC 2.0 Streamable HTTP + SSE
//! - Gemini Web (`GeminiWeb`, modeled after `Sophomoresty/gemini-web2api`) with multi-format
//!   cookie import, RFC 3174 SHA-1 `SAPISIDHASH`, `/app` bootstrap (`bl` + `SNlM0e`), and
//!   `StreamGenerate` response parsing
//!
//! Security guarantee: API keys and cookies are NEVER placed in URL query strings, `Debug` output,
//! tracing logs, or returned error messages.

use crate::config::{AiConfig, AiProviderKind, AiResponseLanguage};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::debug;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const AI_CONNECT_TIMEOUT_SECS: u64 = 12;
const AI_REQUEST_TIMEOUT_SECS: u64 = 45;
const CLI_TIMEOUT_SECS: u64 = 180;
const MCP_REQUEST_TIMEOUT_SECS: u64 = 45;
const MAX_SINGLE_MESSAGE_CHARS: usize = 1_200;
const MAX_TOTAL_CONTEXT_CHARS: usize = 20_000;
const MAX_CLI_PROMPT_CHARS: usize = 12_000;
const MAX_AGY_ARGV_PROMPT_CHARS: usize = 24_000;
const ANTHROPIC_API_VERSION: &str = "2023-06-01";
const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
const OPENROUTER_REFERER: &str = "https://thk-chat.local";
const OPENROUTER_TITLE: &str = "THK-Chat";
const GEMINI_WEB_ORIGIN: &str = "https://gemini.google.com";
const GEMINI_WEB_DEFAULT_BL: &str = "boq_gemini-web-uiserver_20261217.03_p0";
const GEMINI_WEB_CHROME_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36";
const MAX_FETCHED_MODELS: usize = 40;
const CLI_MODELS_TIMEOUT_SECS: u64 = 30;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1);
static GEMINI_WEB_REQ_SEQ: AtomicU64 = AtomicU64::new(1);

/// High-level AI Assistant action invoked from room info, message menu, composer, or AI settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiActionKind {
    SummarizeRoom,
    DraftMessage,
    DraftReply,
    ImproveDraft,
    TranslateDraft,
    TestConnection,
}

impl AiActionKind {
    /// Short stable label for diagnostics and UI headers.
    pub fn label(self) -> &'static str {
        match self {
            Self::SummarizeRoom => "SummarizeRoom",
            Self::DraftMessage => "DraftMessage",
            Self::DraftReply => "DraftReply",
            Self::ImproveDraft => "ImproveDraft",
            Self::TranslateDraft => "TranslateDraft",
            Self::TestConnection => "TestConnection",
        }
    }
}

/// Compact representation of a Chatwork message supplied as context to the AI provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiContextMessage {
    pub sender: String,
    pub time_label: String,
    pub body: String,
}

/// Complete request passed into `run_ai_request`.
#[derive(Clone)]
pub struct AiRequest {
    pub config: AiConfig,
    pub api_key: String,
    pub action: AiActionKind,
    pub user_prompt: String,
    pub tone_hint: String,
    pub room_name: String,
    pub room_context: Vec<AiContextMessage>,
    pub reply_target: Option<AiContextMessage>,
    pub target_language: Option<String>,
    pub app_language_code: String,
}

impl fmt::Debug for AiRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiRequest")
            .field("provider", &self.config.provider)
            .field("model", &self.config.effective_model())
            .field("base_url", &mask_url_secrets(&self.config.effective_base_url()))
            .field("cli_command", &self.config.effective_cli_command())
            .field("mcp_tool_name", &self.config.mcp_tool_name)
            .field(
                "api_key",
                if self.api_key.trim().is_empty() {
                    &"<empty>"
                } else {
                    &"[REDACTED]"
                },
            )
            .field("action", &self.action)
            .field("room_name", &self.room_name)
            .field("room_context_len", &self.room_context.len())
            .field("has_reply_target", &self.reply_target.is_some())
            .field("target_language", &self.target_language)
            .field("app_language_code", &self.app_language_code)
            .finish()
    }
}

/// Structured result returned by `run_ai_request`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiResponse {
    pub content: String,
    pub model: String,
    pub provider_name: String,
    pub latency_ms: u64,
}

/// Discovered MCP server tool entry returned by `list_mcp_tools`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpToolInfo {
    pub name: String,
    pub description: String,
    pub suggested_prompt_arg: String,
}

/// Normalized Google/Gemini Web cookie bundle imported from browser extensions or raw headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedGeminiWebCookie {
    pub cookie_header: String,
    pub sapisid: Option<String>,
    pub cookie_count: usize,
    pub has_sapisid: bool,
    pub has_psid: bool,
}

impl ParsedGeminiWebCookie {
    /// Serialize into compact JSON (`{"cookie": ..., "sapisid": ...}`) for DPAPI storage in `ai_keys.dat`.
    pub fn to_storage_json(&self) -> String {
        let mut obj = Map::new();
        obj.insert("cookie".to_string(), Value::String(self.cookie_header.clone()));
        if let Some(ref sapisid) = self.sapisid {
            obj.insert("sapisid".to_string(), Value::String(sapisid.clone()));
        }
        Value::Object(obj).to_string()
    }
}

fn is_google_gemini_cookie_domain(domain: &str) -> bool {
    let d = domain.trim().to_ascii_lowercase();
    d.is_empty() || d == "google.com" || d == ".google.com" || d.ends_with(".google.com")
}

fn score_gemini_cookie_domain(domain: &str) -> u8 {
    match domain.trim().to_ascii_lowercase().as_str() {
        ".google.com" => 5,
        "google.com" => 4,
        ".gemini.google.com" => 3,
        "gemini.google.com" => 2,
        _ => 1,
    }
}

fn ingest_gemini_cookie_pair(
    map: &mut HashMap<String, (String, u8, usize)>,
    next_order: &mut usize,
    raw_name: &str,
    raw_value: &str,
    score: u8,
) {
    let name = raw_name.trim();
    let value = raw_value.trim();
    if name.is_empty()
        || name.contains('=')
        || name.contains(';')
        || name.chars().any(|c| c.is_whitespace() || c.is_control())
        || value.contains('\r')
        || value.contains('\n')
        || value.contains(';')
    {
        return;
    }
    match map.get_mut(name) {
        Some(existing) => {
            if score > existing.1 || (score == existing.1 && !value.is_empty() && existing.0.is_empty()) {
                existing.0 = value.to_string();
                existing.1 = score;
            }
        }
        None => {
            let ord = *next_order;
            *next_order += 1;
            map.insert(name.to_string(), (value.to_string(), score, ord));
        }
    }
}

fn parse_raw_cookie_header_into(
    raw: &str,
    map: &mut HashMap<String, (String, u8, usize)>,
    next_order: &mut usize,
) {
    let trimmed = raw.trim();
    let without_prefix = if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("cookie:") {
        trimmed[7..].trim()
    } else {
        trimmed
    };
    let single_line = without_prefix.replace(['\r', '\n'], "");
    for part in single_line.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            ingest_gemini_cookie_pair(map, next_order, k, v, 2);
        }
    }
}

fn parse_cookie_json_array_into(
    arr: &[Value],
    map: &mut HashMap<String, (String, u8, usize)>,
    next_order: &mut usize,
) {
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let domain = obj
            .get("domain")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !is_google_gemini_cookie_domain(domain) {
            continue;
        }
        let Some(name) = obj.get("name").and_then(Value::as_str) else {
            continue;
        };
        let value = match obj.get("value") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => continue,
        };
        let score = score_gemini_cookie_domain(domain);
        ingest_gemini_cookie_pair(map, next_order, name, &value, score);
    }
}

/// Parse Google/Gemini Web cookies from ALL 5 common export formats:
/// 1. `gemini-cookie-sync-extension` JSON object (`{"cookie": "...", "sapisid": "..."}`)
/// 2. Cookie-Editor / EditThisCookie / Chrome JSON array (`[{"name", "value", "domain"}, ...]`)
/// 3. Wrapped JSON (`{"cookies": [...]}`) or flat JSON map (`{"SAPISID": "...", ...}`)
/// 4. Raw `Cookie:` header string (`name=value; name2=value2`)
/// 5. Netscape `cookies.txt` (7 tab-separated columns, supporting `#HttpOnly_` prefixes)
pub fn parse_gemini_web_cookie_input(raw: &str) -> Result<ParsedGeminiWebCookie, String> {
    let trimmed = raw.trim().trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err(
            "Cookie đầu vào trống. Hãy import file JSON hoặc dán chuỗi Cookie từ gemini.google.com."
                .to_string(),
        );
    }

    let mut map: HashMap<String, (String, u8, usize)> = HashMap::new();
    let mut next_order = 0usize;
    let mut explicit_sapisid: Option<String> = None;

    if let Ok(json_val) = serde_json::from_str::<Value>(trimmed) {
        match json_val {
            Value::Array(arr) => {
                parse_cookie_json_array_into(&arr, &mut map, &mut next_order);
            }
            Value::Object(obj) => {
                if let Some(cookie_str) = obj.get("cookie").and_then(Value::as_str) {
                    parse_raw_cookie_header_into(cookie_str, &mut map, &mut next_order);
                    if let Some(sap) = obj
                        .get("sapisid")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        explicit_sapisid = Some(sap.to_string());
                    }
                } else if let Some(cookies_arr) = obj.get("cookies").and_then(Value::as_array) {
                    parse_cookie_json_array_into(cookies_arr, &mut map, &mut next_order);
                } else if obj.get("name").and_then(Value::as_str).is_some()
                    && obj.get("value").is_some()
                {
                    parse_cookie_json_array_into(
                        &[Value::Object(obj)],
                        &mut map,
                        &mut next_order,
                    );
                } else {
                    for (k, v) in obj {
                        if let Some(val_str) = v.as_str() {
                            ingest_gemini_cookie_pair(&mut map, &mut next_order, &k, val_str, 2);
                        }
                    }
                }
            }
            _ => {}
        }
    } else {
        // Detect Netscape `cookies.txt` (7 tab-separated columns, including `#HttpOnly_` rows).
        let is_netscape = trimmed.lines().any(|line| {
            let clean = line.trim();
            let stripped = clean.strip_prefix("#HttpOnly_").unwrap_or(clean);
            !stripped.is_empty() && !stripped.starts_with('#') && stripped.split('\t').count() >= 7
        });

        if is_netscape {
            for line in trimmed.lines() {
                let clean = line.trim();
                if clean.is_empty() {
                    continue;
                }
                let stripped = clean.strip_prefix("#HttpOnly_").unwrap_or(clean);
                if stripped.starts_with('#') {
                    continue;
                }
                let cols: Vec<&str> = stripped.split('\t').collect();
                if cols.len() < 7 {
                    continue;
                }
                let domain = cols[0];
                if !is_google_gemini_cookie_domain(domain) {
                    continue;
                }
                let name = cols[5];
                let value = cols[6];
                let score = score_gemini_cookie_domain(domain);
                ingest_gemini_cookie_pair(&mut map, &mut next_order, name, value, score);
            }
        } else {
            parse_raw_cookie_header_into(trimmed, &mut map, &mut next_order);
        }
    }

    if map.is_empty() {
        return Err(
            "Không tìm thấy cặp cookie hợp lệ (name=value) cho Google/Gemini. Hãy kiểm tra lại file JSON hoặc chuỗi Cookie."
                .to_string(),
        );
    }

    let mut ordered: Vec<(&String, &String, usize)> = map
        .iter()
        .map(|(k, (v, _, ord))| (k, v, *ord))
        .collect();
    ordered.sort_by_key(|(_, _, ord)| *ord);

    let cookie_header = ordered
        .iter()
        .map(|(k, v, _)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");

    let sapisid = ["SAPISID", "__Secure-1PAPISID", "__Secure-3PAPISID"]
        .iter()
        .find_map(|k| map.get(*k).map(|(v, _, _)| v.clone()).filter(|v| !v.is_empty()))
        .or(explicit_sapisid);

    let has_sapisid = sapisid.is_some();
    let has_psid = ["__Secure-1PSID", "__Secure-3PSID", "SID"]
        .iter()
        .any(|k| map.get(*k).is_some_and(|(v, _, _)| !v.is_empty()));

    Ok(ParsedGeminiWebCookie {
        cookie_header,
        sapisid,
        cookie_count: ordered.len(),
        has_sapisid,
        has_psid,
    })
}

/// Summarize a saved DPAPI Gemini Web cookie entry into `(cookie_count, has_sapisid, has_psid)`
/// without exposing any secret values.
pub fn summarize_saved_gemini_cookie(raw_saved: &str) -> Option<(usize, bool, bool)> {
    if raw_saved.trim().is_empty() {
        return None;
    }
    parse_gemini_web_cookie_input(raw_saved)
        .ok()
        .map(|p| (p.cookie_count, p.has_sapisid, p.has_psid))
}

/// Pure-Rust RFC 3174 SHA-1 hex digest (zero external crates).
fn sha1_hex(data: &[u8]) -> String {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(((data.len() + 9 + 63) / 64) * 64);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0x00);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    format!("{h0:08x}{h1:08x}{h2:08x}{h3:08x}{h4:08x}")
}

/// Build Google `SAPISIDHASH` authorization header value for `https://gemini.google.com`.
fn make_sapisidhash(sapisid: &str, ts: i64) -> String {
    let payload = format!("{ts} {sapisid} {GEMINI_WEB_ORIGIN}");
    format!("SAPISIDHASH {ts}_{}", sha1_hex(payload.as_bytes()))
}

fn resolve_gemini_web_model(raw_model: &str) -> (u8, u8, String) {
    let trimmed = raw_model.trim();
    let effective = if trimmed.is_empty() {
        "gemini-3.6-flash"
    } else {
        trimmed
    };
    let (base_raw, think_override) = match effective.split_once("@think=") {
        Some((b, t)) => (b.trim(), t.trim().parse::<u8>().ok().map(|n| n.min(4))),
        None => (effective, None),
    };
    let lower = base_raw.to_ascii_lowercase();
    let (mode, default_think) = if lower.contains("thinking-lite") {
        (5u8, 0u8)
    } else if lower.contains("thinking") {
        (2u8, 0u8)
    } else if lower.contains("pro") {
        (3u8, 4u8)
    } else if lower.contains("flash-lite") {
        (6u8, 4u8)
    } else if lower.contains("auto") {
        (4u8, 4u8)
    } else {
        (1u8, 4u8)
    };
    let think = think_override.unwrap_or(default_think).min(4);
    (mode, think, effective.to_string())
}

type GeminiWebSessionCache = HashMap<(String, String), (String, Option<String>)>;

fn gemini_web_session_cache() -> &'static RwLock<GeminiWebSessionCache> {
    static CACHE: OnceLock<RwLock<GeminiWebSessionCache>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn generate_uuid_v4_like() -> String {
    let seq = GEMINI_WEB_REQ_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seed = format!("{}-{}-{}-thk-gemini-web", std::process::id(), nanos, seq);
    let hex = sha1_hex(seed.as_bytes());
    format!(
        "{}-{}-4{}-8{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[13..16],
        &hex[17..20],
        &hex[20..32]
    )
}

fn build_gemini_web_stream_payload(
    combined_prompt: &str,
    model_id: u8,
    think_mode: u8,
    temporary_chats: bool,
) -> Result<String, String> {
    let mut inner = vec![Value::Null; 80];
    inner[0] = json!([combined_prompt, 0, null, null, null, null, 0]);
    inner[1] = json!(["en"]);
    inner[2] = json!(["", "", "", null, null, null, null, null, null, ""]);
    inner[6] = json!([0]);
    inner[7] = json!(1);
    inner[10] = json!(1);
    inner[11] = json!(0);
    inner[17] = json!([[think_mode]]);
    inner[18] = json!(0);
    inner[27] = json!(1);
    inner[30] = json!([4]);
    if temporary_chats {
        inner[41] = json!([1]);
        inner[45] = json!(1);
    } else {
        inner[41] = json!([2]);
    }
    inner[53] = json!(0);
    inner[59] = json!(generate_uuid_v4_like());
    inner[61] = json!([]);
    inner[68] = json!(1);
    inner[79] = json!(model_id);

    let inner_str = serde_json::to_string(&inner)
        .map_err(|e| format!("Failed to encode Gemini Web inner payload: {e}"))?;
    let outer = json!([Value::Null, inner_str]);
    serde_json::to_string(&outer)
        .map_err(|e| format!("Failed to encode Gemini Web outer payload: {e}"))
}

fn extract_gemini_web_bootstrap_tokens(html: &str) -> (String, Option<String>) {
    static CFB2H_RE: OnceLock<Regex> = OnceLock::new();
    static BL_FALLBACK_RE: OnceLock<Regex> = OnceLock::new();
    static SNLM_RE: OnceLock<Regex> = OnceLock::new();
    let cfb2h_re = CFB2H_RE.get_or_init(|| Regex::new(r#""cfb2h"\s*:\s*"([^"]+)""#).unwrap());
    let bl_fallback_re = BL_FALLBACK_RE.get_or_init(|| {
        Regex::new(r"boq_(?:assistant-bard-web-server|gemini-web-uiserver)_\d+\.\d+_p\d+").unwrap()
    });
    let snlm_re = SNLM_RE.get_or_init(|| Regex::new(r#""SNlM0e"\s*:\s*"([^"]+)""#).unwrap());

    let bl = cfb2h_re
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| bl_fallback_re.find(html).map(|m| m.as_str().to_string()))
        .unwrap_or_else(|| GEMINI_WEB_DEFAULT_BL.to_string());
    let snlm0e = snlm_re
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|s| !s.is_empty());
    (bl, snlm0e)
}

fn gemini_version_sort_key(model: &str) -> (u32, u32, u8) {
    let rest = model.strip_prefix("gemini-").unwrap_or(model);
    let ver_part = rest.split('-').next().unwrap_or("");
    let mut nums = ver_part.split('.');
    let major = nums.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let minor = nums.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let tier = if model.contains("pro") {
        4
    } else if model.contains("thinking") {
        3
    } else if model.contains("flash-lite") {
        1
    } else if model.contains("flash") {
        2
    } else {
        0
    };
    (major, minor, tier)
}

/// Extract live chat model IDs from `gemini.google.com/app` HTML, strictly filtering out
/// UI/CSS/media tokens and sorting newest-first (appending `gemini-auto` if absent).
fn extract_gemini_web_models_from_html(html: &str) -> Vec<String> {
    static MODEL_RE: OnceLock<Regex> = OnceLock::new();
    let re = MODEL_RE.get_or_init(|| Regex::new(r"(?i)\bgemini-\d+(?:\.\d+)?-[a-z0-9.-]+").unwrap());

    const BLOCKED_SUBSTRINGS: &[&str] = &[
        "image",
        "tts",
        "panel",
        "-bg",
        "-text",
        "uiserver",
        "signed-out",
        "advanced",
        "lesson",
        "banner",
        "priority",
        "promo",
        "for-mac",
        "imagen",
        "veo",
        "lyria",
        "embedding",
        "audio",
        "video",
        "icon",
        "logo",
        "badge",
        "button",
        "modal",
        "tooltip",
        "theme",
        "font",
        ".js",
        ".css",
        ".png",
        ".svg",
        ".jpg",
        ".webp",
        ".woff",
    ];

    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for m in re.find_iter(html) {
        let candidate = m
            .as_str()
            .trim_end_matches(['.', '-'])
            .to_ascii_lowercase();
        if candidate.len() < 10 || candidate.len() > 48 {
            continue;
        }
        if BLOCKED_SUBSTRINGS.iter().any(|bad| candidate.contains(bad)) {
            continue;
        }
        if seen.insert(candidate.clone()) {
            found.push(candidate);
        }
    }

    found.sort_by(|a, b| {
        gemini_version_sort_key(b)
            .cmp(&gemini_version_sort_key(a))
            .then_with(|| a.cmp(b))
    });
    if !seen.contains("gemini-auto") {
        found.push("gemini-auto".to_string());
    }
    found.truncate(MAX_FETCHED_MODELS);
    found
}

/// Parse `agy models` stdout (`<model_id>\t<display_name>`) into deduplicated live model IDs.
fn parse_agy_models_output(raw: &str) -> Vec<String> {
    let clean = strip_ansi_codes(raw);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in clean.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('-')
            || trimmed.starts_with('=')
            || trimmed.starts_with('#')
        {
            continue;
        }
        let first_col = trimmed
            .split('\t')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim();
        if first_col.is_empty() {
            continue;
        }
        let lower = first_col.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "id" | "model" | "models" | "name" | "available" | "default"
        ) || !first_col.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        {
            continue;
        }
        if seen.insert(first_col.to_string()) {
            out.push(first_col.to_string());
            if out.len() >= MAX_FETCHED_MODELS {
                break;
            }
        }
    }
    out
}

fn parse_openai_like_models_json(raw: &Value) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let push_id = |seen: &mut HashSet<String>, out: &mut Vec<String>, s: &str| {
        let t = s.trim();
        if !t.is_empty() && seen.insert(t.to_string()) && out.len() < MAX_FETCHED_MODELS {
            out.push(t.to_string());
        }
    };

    if let Some(arr) = raw.get("data").and_then(Value::as_array) {
        for item in arr {
            if let Some(id) = item
                .get("id")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
            {
                push_id(&mut seen, &mut out, id);
            }
        }
    }
    if out.is_empty() {
        if let Some(arr) = raw.get("models").and_then(Value::as_array) {
            for item in arr {
                if let Some(name) = item
                    .get("name")
                    .or_else(|| item.get("model"))
                    .or_else(|| item.get("id"))
                    .and_then(Value::as_str)
                {
                    push_id(&mut seen, &mut out, name);
                }
            }
        }
    }
    out
}

fn parse_gemini_api_models_json(raw: &Value) -> Vec<String> {
    let Some(arr) = raw.get("models").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in arr {
        if let Some(methods) = item.get("supportedGenerationMethods").and_then(Value::as_array) {
            let supports_gen = methods
                .iter()
                .filter_map(Value::as_str)
                .any(|m| m.eq_ignore_ascii_case("generateContent"));
            if !supports_gen {
                continue;
            }
        }
        let Some(name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        let stripped = name.trim().trim_start_matches("models/");
        if !stripped.is_empty() && seen.insert(stripped.to_string()) {
            out.push(stripped.to_string());
            if out.len() >= MAX_FETCHED_MODELS {
                break;
            }
        }
    }
    out
}

fn parse_cloudflare_models_json(raw: &Value) -> Vec<String> {
    let Some(arr) = raw.get("result").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in arr {
        if let Some(name) = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if seen.insert(name.to_string()) {
                out.push(name.to_string());
                if out.len() >= MAX_FETCHED_MODELS {
                    break;
                }
            }
        }
    }
    out
}

fn extract_cloudflare_account_id_from_config(config: &AiConfig) -> Option<String> {
    let explicit = config.cloudflare_account_id.trim();
    if !explicit.is_empty() {
        return Some(explicit.to_string());
    }
    let url_str = config.effective_base_url();
    if let Some((_, after)) = url_str.split_once("/accounts/") {
        let seg = after.split('/').next().unwrap_or("").trim();
        if !seg.is_empty() && seg != "{ACCOUNT_ID}" {
            return Some(seg.to_string());
        }
    }
    None
}

/// Dynamically fetch live available models for the configured AI provider from the web/server/CLI
/// (instead of relying on static hardcoded preset lists).
pub async fn fetch_provider_models(config: &AiConfig, api_key: &str) -> Result<Vec<String>, String> {
    let provider = config.provider;
    let key = api_key.trim();

    match provider {
        AiProviderKind::GeminiWeb => {
            let parsed_cookie = if key.is_empty() {
                None
            } else {
                parse_gemini_web_cookie_input(key).ok()
            };
            let auth_user: String = config
                .gemini_web_auth_user
                .trim()
                .chars()
                .filter(|c| c.is_ascii_digit())
                .take(2)
                .collect();
            let prefix = if auth_user.is_empty() {
                String::new()
            } else {
                format!("/u/{auth_user}")
            };
            let app_url = format!("{GEMINI_WEB_ORIGIN}{prefix}/app");
            let http = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(AI_CONNECT_TIMEOUT_SECS))
                .timeout(Duration::from_secs(20))
                .build()
                .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

            let mut req_builder = http
                .get(&app_url)
                .header("User-Agent", GEMINI_WEB_CHROME_UA)
                .header(
                    "Accept",
                    "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                )
                .header("Accept-Language", "en-US,en;q=0.9");
            if !auth_user.is_empty() {
                req_builder = req_builder.header("X-Goog-AuthUser", &auth_user);
            }
            if let Some(ref c) = parsed_cookie {
                req_builder = req_builder.header("Cookie", &c.cookie_header);
            }

            let resp = req_builder.send().await.map_err(|e| {
                let msg = map_transport_error(provider, GEMINI_WEB_ORIGIN, &e, "", false);
                scrub_gemini_web_secrets(&msg, parsed_cookie.as_ref())
            })?;
            let status = resp.status();
            let html = resp.text().await.map_err(|e| {
                let msg = map_transport_error(provider, GEMINI_WEB_ORIGIN, &e, "", false);
                scrub_gemini_web_secrets(&msg, parsed_cookie.as_ref())
            })?;
            if !status.is_success() {
                let msg = map_http_error(provider, "models", status.as_u16(), &html, "", false);
                return Err(scrub_gemini_web_secrets(&msg, parsed_cookie.as_ref()));
            }

            // Opportunistically warm `(bl, snlm0e)` session cache from the fetched `/app` HTML.
            let cookie_hash = parsed_cookie
                .as_ref()
                .map(|c| sha1_hex(c.cookie_header.as_bytes()))
                .unwrap_or_else(|| "anon".to_string());
            let tokens = extract_gemini_web_bootstrap_tokens(&html);
            if let Ok(mut guard) = gemini_web_session_cache().write() {
                guard.insert((auth_user, cookie_hash), tokens);
            }

            Ok(extract_gemini_web_models_from_html(&html))
        }

        AiProviderKind::AgyCli => {
            let cmd_raw = config.effective_cli_command();
            let exe_path = resolve_cli_executable(&cmd_raw).ok_or_else(|| {
                format!(
                    "Không tìm thấy CLI \"{cmd_raw}\" trong PATH để tải danh sách model."
                )
            })?;
            let raw_out = tokio::task::spawn_blocking(move || -> Result<String, String> {
                let mut cmd = if cfg!(windows) && is_windows_batch_script(&exe_path) {
                    let mut c = Command::new("cmd.exe");
                    c.arg("/D").arg("/C").arg(&exe_path).arg("models");
                    c
                } else {
                    let mut c = Command::new(&exe_path);
                    c.arg("models");
                    c
                };
                cmd.current_dir(cli_sandbox_cwd())
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped());
                #[cfg(windows)]
                cmd.creation_flags(CREATE_NO_WINDOW);

                let mut child = cmd
                    .spawn()
                    .map_err(|e| format!("Failed to run `agy models`: {e}"))?;
                let stdout_h = child.stdout.take().map(|mut p| {
                    std::thread::spawn(move || {
                        let mut b = Vec::new();
                        let _ = p.read_to_end(&mut b);
                        b
                    })
                });
                let stderr_h = child.stderr.take().map(|mut p| {
                    std::thread::spawn(move || {
                        let mut b = Vec::new();
                        let _ = p.read_to_end(&mut b);
                        b
                    })
                });

                let deadline = Instant::now() + Duration::from_secs(CLI_MODELS_TIMEOUT_SECS);
                let status = loop {
                    match child.try_wait() {
                        Ok(Some(st)) => break st,
                        Ok(None) => {
                            if Instant::now() >= deadline {
                                kill_child_tree(&mut child);
                                return Err(format!(
                                    "`agy models` timed out after {CLI_MODELS_TIMEOUT_SECS}s."
                                ));
                            }
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        Err(e) => {
                            kill_child_tree(&mut child);
                            return Err(format!("Failed waiting for `agy models`: {e}"));
                        }
                    }
                };
                let stdout_bytes = stdout_h.and_then(|h| h.join().ok()).unwrap_or_default();
                let stderr_bytes = stderr_h.and_then(|h| h.join().ok()).unwrap_or_default();
                let stdout_text = String::from_utf8_lossy(&stdout_bytes).into_owned();
                if !status.success() && stdout_text.trim().is_empty() {
                    let err_txt =
                        truncate_chars(&strip_ansi_codes(&String::from_utf8_lossy(&stderr_bytes)), 240);
                    return Err(format!("`agy models` failed: {err_txt}"));
                }
                Ok(stdout_text)
            })
            .await
            .map_err(|e| format!("CLI model fetch worker failed: {e}"))??;

            Ok(parse_agy_models_output(&raw_out))
        }

        AiProviderKind::OpenAi
        | AiProviderKind::OpenRouter
        | AiProviderKind::Groq
        | AiProviderKind::Ollama
        | AiProviderKind::Custom => {
            if provider.requires_api_key() && key.is_empty() {
                return Err(format!(
                    "Cần API key cho {} để tải danh sách model.",
                    provider.display_name()
                ));
            }
            let base_url = validate_base_url(&config.effective_base_url(), provider, false)?;
            let clean_base = base_url
                .trim_end_matches("/chat/completions")
                .trim_end_matches('/');
            let models_url = format!("{clean_base}/models");

            let http = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(AI_CONNECT_TIMEOUT_SECS))
                .timeout(Duration::from_secs(20))
                .build()
                .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

            let mut req_b = http.get(&models_url);
            if !key.is_empty() {
                req_b = req_b.header("Authorization", format!("Bearer {key}"));
            }
            if provider == AiProviderKind::OpenRouter {
                req_b = req_b
                    .header("HTTP-Referer", OPENROUTER_REFERER)
                    .header("X-Title", OPENROUTER_TITLE);
            }

            let primary_result = match req_b.send().await {
                Ok(resp) if resp.status().is_success() => resp
                    .text()
                    .await
                    .ok()
                    .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                    .map(|v| parse_openai_like_models_json(&v))
                    .unwrap_or_default(),
                Ok(resp) => {
                    let st = resp.status().as_u16();
                    let body = resp.text().await.unwrap_or_default();
                    if provider != AiProviderKind::Ollama {
                        return Err(map_http_error(provider, "models", st, &body, key, false));
                    }
                    Vec::new()
                }
                Err(e) => {
                    if provider != AiProviderKind::Ollama {
                        return Err(map_transport_error(provider, &base_url, &e, key, false));
                    }
                    Vec::new()
                }
            };

            if !primary_result.is_empty() || provider != AiProviderKind::Ollama {
                return Ok(primary_result);
            }

            // Ollama fallback: `{origin}/api/tags`
            let origin = url::Url::parse(&base_url)
                .map(|u| u.origin().ascii_serialization())
                .unwrap_or_else(|_| "http://localhost:11434".to_string());
            let tags_url = format!("{}/api/tags", origin.trim_end_matches('/'));
            let resp = http
                .get(&tags_url)
                .send()
                .await
                .map_err(|e| map_transport_error(provider, &origin, &e, key, false))?;
            let st = resp.status();
            let body = resp
                .text()
                .await
                .map_err(|e| map_transport_error(provider, &origin, &e, key, false))?;
            if !st.is_success() {
                return Err(map_http_error(provider, "api/tags", st.as_u16(), &body, key, false));
            }
            let val: Value = serde_json::from_str(&body)
                .map_err(|e| scrub_secret(&format!("Invalid JSON from Ollama: {e}"), key))?;
            Ok(parse_openai_like_models_json(&val))
        }

        AiProviderKind::Gemini => {
            if key.is_empty() {
                return Err("Cần Google Gemini API key để tải danh sách model.".to_string());
            }
            let base_url = validate_base_url(&config.effective_base_url(), provider, false)?;
            let models_url = format!("{}/models", base_url.trim_end_matches('/'));
            let http = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(AI_CONNECT_TIMEOUT_SECS))
                .timeout(Duration::from_secs(20))
                .build()
                .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

            let resp = http
                .get(&models_url)
                .header("x-goog-api-key", key)
                .send()
                .await
                .map_err(|e| map_transport_error(provider, &base_url, &e, key, false))?;
            let st = resp.status();
            let body = resp
                .text()
                .await
                .map_err(|e| map_transport_error(provider, &base_url, &e, key, false))?;
            if !st.is_success() {
                return Err(map_http_error(provider, "models", st.as_u16(), &body, key, false));
            }
            let val: Value = serde_json::from_str(&body)
                .map_err(|e| scrub_secret(&format!("Invalid JSON from Gemini API: {e}"), key))?;
            Ok(parse_gemini_api_models_json(&val))
        }

        AiProviderKind::Anthropic => {
            if key.is_empty() {
                return Err("Cần Anthropic API key để tải danh sách model.".to_string());
            }
            let base_url = validate_base_url(&config.effective_base_url(), provider, false)?;
            let clean_base = base_url.trim_end_matches("/messages").trim_end_matches('/');
            let models_url = format!("{clean_base}/models");
            let http = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(AI_CONNECT_TIMEOUT_SECS))
                .timeout(Duration::from_secs(20))
                .build()
                .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

            let resp = http
                .get(&models_url)
                .header("x-api-key", key)
                .header("anthropic-version", ANTHROPIC_API_VERSION)
                .send()
                .await
                .map_err(|e| map_transport_error(provider, &base_url, &e, key, false))?;
            let st = resp.status();
            let body = resp
                .text()
                .await
                .map_err(|e| map_transport_error(provider, &base_url, &e, key, false))?;
            if !st.is_success() {
                return Err(map_http_error(provider, "models", st.as_u16(), &body, key, false));
            }
            let val: Value = serde_json::from_str(&body)
                .map_err(|e| scrub_secret(&format!("Invalid JSON from Anthropic: {e}"), key))?;
            Ok(parse_openai_like_models_json(&val))
        }

        AiProviderKind::Cloudflare => {
            if key.is_empty() {
                return Err("Cần Cloudflare API Token để tải danh sách model.".to_string());
            }
            let Some(account_id) = extract_cloudflare_account_id_from_config(config) else {
                return Err(
                    "Chưa nhập Cloudflare Account ID để tải danh sách model từ Cloudflare Workers AI."
                        .to_string(),
                );
            };
            let url = format!(
                "https://api.cloudflare.com/client/v4/accounts/{account_id}/ai/models/search?task=Text+Generation&per_page=50"
            );
            let http = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(AI_CONNECT_TIMEOUT_SECS))
                .timeout(Duration::from_secs(20))
                .build()
                .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

            let resp = http
                .get(&url)
                .header("Authorization", format!("Bearer {key}"))
                .send()
                .await
                .map_err(|e| {
                    map_transport_error(provider, "https://api.cloudflare.com", &e, key, false)
                })?;
            let st = resp.status();
            let body = resp.text().await.map_err(|e| {
                map_transport_error(provider, "https://api.cloudflare.com", &e, key, false)
            })?;
            if !st.is_success() {
                return Err(map_http_error(provider, "models/search", st.as_u16(), &body, key, false));
            }
            let val: Value = serde_json::from_str(&body)
                .map_err(|e| scrub_secret(&format!("Invalid JSON from Cloudflare: {e}"), key))?;
            Ok(parse_cloudflare_models_json(&val))
        }

        AiProviderKind::CodexCli
        | AiProviderKind::ClaudeCli
        | AiProviderKind::GeminiCli
        | AiProviderKind::CustomCli
        | AiProviderKind::McpHttp => Ok(Vec::new()),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum GeminiWebParseError {
    BardError(i64),
    Empty,
}

fn extract_bard_error_code(raw: &str) -> Option<i64> {
    static BARD_ERR_RE: OnceLock<Regex> = OnceLock::new();
    let re = BARD_ERR_RE.get_or_init(|| {
        Regex::new(r#"BardErrorInfo["'\s,\]]*\[\s*(\d+)"#).unwrap()
    });
    re.captures(raw)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<i64>().ok())
}

fn find_first_i64_in_value(val: &Value) -> Option<i64> {
    match val {
        Value::Number(n) => n.as_i64(),
        Value::Array(arr) => arr.iter().find_map(find_first_i64_in_value),
        _ => None,
    }
}

/// Strip Gemini Web internal code-execution fence metadata blocks (`code_reference` / `code_stdout`).
fn clean_gemini_web_text(text: &str) -> String {
    static CODE_META_RE: OnceLock<Regex> = OnceLock::new();
    static MULTI_NL_RE: OnceLock<Regex> = OnceLock::new();
    let code_re = CODE_META_RE.get_or_init(|| {
        Regex::new(r"(?s)```(?:python|javascript|text)?code_(?:reference|stdout)&code_event_index=[^\r\n]*\r?\n.*?```")
            .unwrap()
    });
    let nl_re = MULTI_NL_RE.get_or_init(|| Regex::new(r"\n{3,}").unwrap());
    let stripped = code_re.replace_all(text, "");
    let normalized = stripped.replace("\r\n", "\n");
    let collapsed = nl_re.replace_all(&normalized, "\n\n");
    collapsed.trim().to_string()
}

/// Extract generated assistant text (or `BardErrorInfo [N]`) from Gemini Web `StreamGenerate` output.
fn extract_gemini_web_response_text(raw: &str) -> Result<String, GeminiWebParseError> {
    let mut latest_text: Option<String> = None;
    let mut detected_error_code = extract_bard_error_code(raw);

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed == ")]}'"
            || trimmed.chars().all(|c| c.is_ascii_digit())
            || !trimmed.starts_with('[')
        {
            continue;
        }
        let Ok(Value::Array(outer_frames)) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        for frame_val in outer_frames {
            let Some(frame) = frame_val.as_array() else {
                continue;
            };
            if frame.first().and_then(Value::as_str) != Some("wrb.fr") {
                continue;
            }
            if let Some(inner_str) = frame.get(2).and_then(Value::as_str) {
                if let Ok(inner_val) = serde_json::from_str::<Value>(inner_str) {
                    if let Some(parts) = inner_val
                        .get(4)
                        .and_then(Value::as_array)
                        .and_then(|cands| cands.first())
                        .and_then(Value::as_array)
                        .and_then(|cand0| cand0.get(1))
                        .and_then(Value::as_array)
                    {
                        let joined: String = parts
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("");
                        if !joined.trim().is_empty() {
                            let replace = latest_text
                                .as_ref()
                                .is_none_or(|prev| joined.len() >= prev.len());
                            if replace {
                                latest_text = Some(joined);
                            }
                        }
                    }
                }
            } else if detected_error_code.is_none() {
                if let Some(err_meta) = frame.get(5) {
                    let meta_str = err_meta.to_string();
                    detected_error_code = extract_bard_error_code(&meta_str).or_else(|| {
                        find_first_i64_in_value(err_meta).filter(|&code| code >= 100)
                    });
                }
            }
        }
    }

    if let Some(raw_text) = latest_text {
        let cleaned = clean_gemini_web_text(&raw_text);
        if !cleaned.is_empty() {
            return Ok(cleaned);
        }
    }

    if let Some(code) = detected_error_code {
        return Err(GeminiWebParseError::BardError(code));
    }

    Err(GeminiWebParseError::Empty)
}

fn scrub_gemini_web_secrets(text: &str, parsed: Option<&ParsedGeminiWebCookie>) -> String {
    let mut out = mask_url_secrets(text);
    if let Some(cookie) = parsed {
        if cookie.cookie_header.len() >= 4 {
            out = out.replace(&cookie.cookie_header, "[REDACTED_COOKIE]");
        }
        if let Some(ref sap) = cookie.sapisid {
            if sap.len() >= 4 {
                out = out.replace(sap, "[REDACTED_SAPISID]");
            }
        }
        for seg in cookie.cookie_header.split(';') {
            if let Some((_, val)) = seg.split_once('=') {
                let v = val.trim();
                if v.len() >= 8 {
                    out = out.replace(v, "[REDACTED]");
                }
            }
        }
    }
    out
}

fn format_gemini_web_bard_error(code: i64, is_vi: bool) -> String {
    if is_vi {
        format!(
            "Gemini Web trả về BardErrorInfo [{code}]. Cookie Google có thể đã hết hạn, model không khả dụng cho tài khoản này, hoặc tài khoản Google Workspace cần đặt Auth User (ví dụ: 1 cho /u/1) tại Cài đặt → Trợ lý AI."
        )
    } else {
        format!(
            "Gemini Web returned BardErrorInfo [{code}]. Your Google cookie may have expired, the selected model may be unavailable for this account, or Google Workspace may require setting Auth User (e.g. 1 for /u/1) in Settings -> AI Assistant."
        )
    }
}

async fn bootstrap_gemini_web_session(
    http: &reqwest::Client,
    auth_user: &str,
    cookie_hash: &str,
    parsed_cookie: Option<&ParsedGeminiWebCookie>,
    force_refresh: bool,
) -> (String, Option<String>) {
    let cache_key = (auth_user.to_string(), cookie_hash.to_string());
    if !force_refresh {
        if let Ok(guard) = gemini_web_session_cache().read() {
            if let Some(entry) = guard.get(&cache_key) {
                return entry.clone();
            }
        }
    }

    let prefix = if auth_user.is_empty() {
        String::new()
    } else {
        format!("/u/{auth_user}")
    };
    let app_url = format!("{GEMINI_WEB_ORIGIN}{prefix}/app");
    let mut req_builder = http
        .get(&app_url)
        .header("User-Agent", GEMINI_WEB_CHROME_UA)
        .header(
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .header("Accept-Language", "en-US,en;q=0.9");
    if !auth_user.is_empty() {
        req_builder = req_builder.header("X-Goog-AuthUser", auth_user);
    }
    if let Some(c) = parsed_cookie {
        req_builder = req_builder.header("Cookie", &c.cookie_header);
    }

    let tokens = match req_builder.send().await {
        Ok(resp) => match resp.text().await {
            Ok(html) => extract_gemini_web_bootstrap_tokens(&html),
            Err(_) => (GEMINI_WEB_DEFAULT_BL.to_string(), None),
        },
        Err(_) => (GEMINI_WEB_DEFAULT_BL.to_string(), None),
    };

    if let Ok(mut guard) = gemini_web_session_cache().write() {
        guard.insert(cache_key, tokens.clone());
    }
    tokens
}

async fn run_gemini_web_request(req: AiRequest, is_vi: bool) -> Result<AiResponse, String> {
    let parsed_cookie = if req.api_key.trim().is_empty() {
        None
    } else {
        Some(parse_gemini_web_cookie_input(&req.api_key)?)
    };

    let auth_user: String = req
        .config
        .gemini_web_auth_user
        .trim()
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(2)
        .collect();
    let prefix = if auth_user.is_empty() {
        String::new()
    } else {
        format!("/u/{auth_user}")
    };

    let cookie_hash = parsed_cookie
        .as_ref()
        .map(|c| sha1_hex(c.cookie_header.as_bytes()))
        .unwrap_or_else(|| "anon".to_string());

    let (model_id, think_mode, model_label) = resolve_gemini_web_model(&req.config.effective_model());
    let (system_prompt, user_prompt) = build_prompts(&req);
    let combined_prompt = format_combined_prompt(&system_prompt, &user_prompt, req.action);
    let temporary_chats = req.config.gemini_web_temporary_chats;

    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(AI_CONNECT_TIMEOUT_SECS))
        .timeout(Duration::from_secs(AI_REQUEST_TIMEOUT_SECS))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client for Gemini Web: {e}"))?;

    debug!(
        "Running Gemini Web request: model={} mode={} think={} auth_user={} has_cookie={} temp_chat={} action={}",
        model_label,
        model_id,
        think_mode,
        if auth_user.is_empty() { "default" } else { &auth_user },
        parsed_cookie.is_some(),
        temporary_chats,
        req.action.label()
    );

    let started = Instant::now();

    for attempt in 0..2u8 {
        let force_refresh = attempt > 0;
        let (bl, snlm0e) = bootstrap_gemini_web_session(
            &http,
            &auth_user,
            &cookie_hash,
            parsed_cookie.as_ref(),
            force_refresh,
        )
        .await;

        let f_req =
            build_gemini_web_stream_payload(&combined_prompt, model_id, think_mode, temporary_chats)?;
        let req_seq = GEMINI_WEB_REQ_SEQ.fetch_add(1, Ordering::Relaxed);
        let reqid = 100_000u64 + ((req_seq.wrapping_mul(100_000)) % 8_900_000);
        let endpoint = format!(
            "{GEMINI_WEB_ORIGIN}{prefix}/_/BardChatUi/data/assistant.lamda.BardFrontendService/StreamGenerate?bl={bl}&hl=en&_reqid={reqid}&rt=c"
        );

        let mut form_fields: Vec<(&str, String)> = vec![("f.req", f_req)];
        if let Some(ref at) = snlm0e {
            form_fields.push(("at", at.clone()));
        }

        let mut builder = http
            .post(&endpoint)
            .header("Content-Type", "application/x-www-form-urlencoded;charset=UTF-8")
            .header("Origin", GEMINI_WEB_ORIGIN)
            .header("Referer", format!("{GEMINI_WEB_ORIGIN}{prefix}/app"))
            .header("X-Same-Domain", "1")
            .header("User-Agent", GEMINI_WEB_CHROME_UA)
            .form(&form_fields);

        if !auth_user.is_empty() {
            builder = builder.header("X-Goog-AuthUser", &auth_user);
        }
        if let Some(ref c) = parsed_cookie {
            builder = builder.header("Cookie", &c.cookie_header);
            if let Some(ref sap) = c.sapisid {
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                builder = builder.header("Authorization", make_sapisidhash(sap, ts));
            }
        }

        let resp = builder.send().await.map_err(|e| {
            let msg = map_transport_error(
                AiProviderKind::GeminiWeb,
                GEMINI_WEB_ORIGIN,
                &e,
                "",
                is_vi,
            );
            scrub_gemini_web_secrets(&msg, parsed_cookie.as_ref())
        })?;

        let status = resp.status();
        let raw_body = resp.text().await.map_err(|e| {
            let msg = map_transport_error(
                AiProviderKind::GeminiWeb,
                GEMINI_WEB_ORIGIN,
                &e,
                "",
                is_vi,
            );
            scrub_gemini_web_secrets(&msg, parsed_cookie.as_ref())
        })?;

        if status.as_u16() == 405 && attempt == 0 {
            if let Ok(mut guard) = gemini_web_session_cache().write() {
                guard.remove(&(auth_user.clone(), cookie_hash.clone()));
            }
            continue;
        }

        if !status.is_success() {
            let msg = map_http_error(
                AiProviderKind::GeminiWeb,
                &model_label,
                status.as_u16(),
                &raw_body,
                "",
                is_vi,
            );
            return Err(scrub_gemini_web_secrets(&msg, parsed_cookie.as_ref()));
        }

        match extract_gemini_web_response_text(&raw_body) {
            Ok(content) => {
                return Ok(AiResponse {
                    content,
                    model: model_label,
                    provider_name: AiProviderKind::GeminiWeb.display_name().to_string(),
                    latency_ms: started.elapsed().as_millis() as u64,
                });
            }
            Err(GeminiWebParseError::BardError(code)) => {
                if attempt == 0 {
                    if let Ok(mut guard) = gemini_web_session_cache().write() {
                        guard.remove(&(auth_user.clone(), cookie_hash.clone()));
                    }
                    continue;
                }
                return Err(format_gemini_web_bard_error(code, is_vi));
            }
            Err(GeminiWebParseError::Empty) => {
                if attempt == 0 {
                    if let Ok(mut guard) = gemini_web_session_cache().write() {
                        guard.remove(&(auth_user.clone(), cookie_hash.clone()));
                    }
                    continue;
                }
                return Err(if is_vi {
                    "Gemini Web không trả về nội dung văn bản. Hãy kiểm tra lại Cookie Google (hoặc đặt Auth User = 1 nếu dùng tài khoản Workspace /u/1)."
                        .to_string()
                } else {
                    "Gemini Web returned no text output. Please verify your Google Cookie (or set Auth User = 1 for Google Workspace /u/1 accounts)."
                        .to_string()
                });
            }
        }
    }

    Err(if is_vi {
        "Yêu cầu tới Gemini Web thất bại sau khi làm mới phiên.".to_string()
    } else {
        "Gemini Web request failed after session refresh.".to_string()
    })
}

/// Auto-detect installed local AI CLI executables (`agy`, `codex`, `claude`, `gemini`)
/// across `PATH` and common user bin directories.
///
/// Returns `HashMap<provider_id, resolved_executable_path>`, e.g.:
/// - `"agy-cli"` -> `"C:\\Users\\...\\agy.exe"`
/// - `"codex-cli"` -> `"C:\\Users\\...\\codex.cmd"`
pub fn detect_installed_ai_clis() -> HashMap<String, String> {
    let search_dirs = default_cli_search_dirs();
    let mut detected = HashMap::new();
    for (provider, bin) in [
        (AiProviderKind::AgyCli, "agy"),
        (AiProviderKind::CodexCli, "codex"),
        (AiProviderKind::ClaudeCli, "claude"),
        (AiProviderKind::GeminiCli, "gemini"),
    ] {
        if let Some(path) = resolve_cli_executable_in_dirs(bin, &search_dirs) {
            detected.insert(
                provider.id().to_string(),
                path.to_string_lossy().into_owned(),
            );
        }
    }
    detected
}

/// Safely resolve a CLI executable name or explicit file path.
///
/// On Windows, strictly resolves in preference order `.exe` -> `.cmd` -> `.bat`
/// and NEVER selects `.ps1` scripts (avoiding PowerShell ExecutionPolicy blocks).
pub fn resolve_cli_executable(cmd: &str) -> Option<PathBuf> {
    let search_dirs = default_cli_search_dirs();
    resolve_cli_executable_in_dirs(cmd, &search_dirs)
}

fn default_cli_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut seen = HashSet::new();
    let mut push_dir = |p: PathBuf| {
        if p.as_os_str().is_empty() {
            return;
        }
        #[cfg(windows)]
        let key = p.to_string_lossy().to_ascii_lowercase();
        #[cfg(not(windows))]
        let key = p.to_string_lossy().into_owned();
        if seen.insert(key) {
            dirs.push(p);
        }
    };

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            push_dir(dir);
        }
    }

    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let base = PathBuf::from(local);
            push_dir(base.join("agy").join("bin"));
            push_dir(base.join("hermes").join("node"));
        }
        if let Some(roaming) = std::env::var_os("APPDATA") {
            push_dir(PathBuf::from(roaming).join("npm"));
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let base = PathBuf::from(profile);
            push_dir(base.join(".local").join("bin"));
            push_dir(base.join(".claude").join("local"));
        }
    }

    #[cfg(not(windows))]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let base = PathBuf::from(home);
            push_dir(base.join(".local").join("bin"));
            push_dir(base.join(".claude").join("local"));
            push_dir(base.join(".npm-global").join("bin"));
        }
        push_dir(PathBuf::from("/usr/local/bin"));
        push_dir(PathBuf::from("/opt/homebrew/bin"));
    }

    dirs
}

fn is_ps1_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ps1"))
}

fn is_windows_batch_script(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
}

#[cfg(not(windows))]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.is_file()
        && std::fs::metadata(path)
            .map(|m| (m.permissions().mode() & 0o111) != 0)
            .unwrap_or(false)
}

fn resolve_candidate_in_dir(dir: &Path, name: &str) -> Option<PathBuf> {
    let raw = Path::new(name);
    #[cfg(windows)]
    {
        if let Some(ext) = raw.extension().and_then(|e| e.to_str()) {
            if ext.eq_ignore_ascii_case("ps1") {
                // Never pick `.ps1`; try sibling `.exe` -> `.cmd` -> `.bat`.
                let stem = raw.file_stem()?.to_string_lossy();
                for preferred in ["exe", "cmd", "bat"] {
                    let cand = dir.join(format!("{stem}.{preferred}"));
                    if cand.is_file() {
                        return Some(cand);
                    }
                }
                return None;
            }
            let exact = dir.join(name);
            return exact.is_file().then_some(exact);
        }
        for preferred in ["exe", "cmd", "bat"] {
            let cand = dir.join(format!("{name}.{preferred}"));
            if cand.is_file() {
                return Some(cand);
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        let exact = dir.join(raw);
        if is_executable_file(&exact) {
            return Some(exact);
        }
        None
    }
}

fn resolve_explicit_cli_path(path: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if is_ps1_extension(path) {
            for preferred in ["exe", "cmd", "bat"] {
                let cand = path.with_extension(preferred);
                if cand.is_file() {
                    return Some(cand);
                }
            }
            return None;
        }
        if path.extension().is_some() {
            return path.is_file().then(|| path.to_path_buf());
        }
        for preferred in ["exe", "cmd", "bat"] {
            let cand = path.with_extension(preferred);
            if cand.is_file() {
                return Some(cand);
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        if is_ps1_extension(path) {
            return None;
        }
        is_executable_file(path).then(|| path.to_path_buf())
    }
}

fn resolve_cli_executable_in_dirs(cmd: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let trimmed = cmd.trim().trim_matches('"').trim_matches('\'').trim();
    if trimmed.is_empty() {
        return None;
    }

    let has_path_hint = trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.starts_with('.')
        || (trimmed.len() >= 2 && trimmed.as_bytes()[1] == b':');
    if has_path_hint {
        return resolve_explicit_cli_path(Path::new(trimmed));
    }

    for dir in dirs {
        if let Some(found) = resolve_candidate_in_dir(dir, trimmed) {
            return Some(found);
        }
    }
    None
}

/// Shell-like argument splitter supporting `'single'` and `"double"` quotes while
/// preserving literal Windows backslashes outside quotes.
pub(crate) fn split_cli_args(raw: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = raw.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
        } else if in_double {
            if ch == '"' {
                in_double = false;
            } else if ch == '\\' {
                match chars.peek().copied() {
                    Some('"') | Some('\\') => {
                        if let Some(escaped) = chars.next() {
                            current.push(escaped);
                        }
                    }
                    _ => current.push(ch),
                }
            } else {
                current.push(ch);
            }
        } else if ch.is_whitespace() {
            if has_token {
                args.push(std::mem::take(&mut current));
                has_token = false;
            }
        } else if ch == '\'' {
            in_single = true;
            has_token = true;
        } else if ch == '"' {
            in_double = true;
            has_token = true;
        } else {
            current.push(ch);
            has_token = true;
        }
    }
    if has_token {
        args.push(current);
    }
    args
}

/// Remove ANSI CSI/OSC terminal escape sequences cleanly from CLI output.
pub(crate) fn strip_ansi_codes(input: &str) -> String {
    static CSI_RE: OnceLock<Regex> = OnceLock::new();
    static OSC_RE: OnceLock<Regex> = OnceLock::new();
    let csi = CSI_RE.get_or_init(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]").unwrap());
    let osc = OSC_RE.get_or_init(|| Regex::new(r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)").unwrap());
    let no_csi = csi.replace_all(input, "");
    let no_osc = osc.replace_all(&no_csi, "");
    no_osc.replace('\r', "")
}

fn format_combined_prompt(system_prompt: &str, user_prompt: &str, action: AiActionKind) -> String {
    if matches!(action, AiActionKind::TestConnection) {
        return user_prompt.to_string();
    }
    let sys = system_prompt.trim();
    let usr = user_prompt.trim();
    if sys.is_empty() {
        usr.to_string()
    } else {
        format!("System instructions:\n{sys}\n\nUser request:\n{usr}")
    }
}

struct TempFileGuard(Option<PathBuf>);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(ref p) = self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Dedicated empty working directory for AI CLI subprocesses so agentic CLIs
/// never waste time scanning thousands of unrelated files inside `%TEMP%`.
fn cli_sandbox_cwd() -> PathBuf {
    let dir = std::env::temp_dir().join("thk-chat-ai-empty");
    if std::fs::create_dir_all(&dir).is_ok() {
        dir
    } else {
        std::env::temp_dir()
    }
}

/// Forcefully terminate a CLI subprocess and (on Windows) its entire child
/// process tree (e.g., `cmd.exe /D /C codex.cmd` -> `node.exe` -> child binary).
fn kill_child_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        let pid = child.id().to_string();
        let mut tk = Command::new("taskkill");
        tk.args(["/F", "/T", "/PID", &pid])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        let _ = tk.status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn clamp_cli_prompt(combined_prompt: &str, action: AiActionKind) -> String {
    if matches!(action, AiActionKind::SummarizeRoom | AiActionKind::DraftMessage)
        && combined_prompt.chars().count() > MAX_CLI_PROMPT_CHARS
    {
        truncate_chars(combined_prompt, MAX_CLI_PROMPT_CHARS.saturating_sub(3))
    } else {
        combined_prompt.to_string()
    }
}

fn format_cli_timeout_error(provider: AiProviderKind, is_vi: bool) -> String {
    let mut msg = if is_vi {
        format!(
            "CLI {} quá thời gian chờ ({CLI_TIMEOUT_SECS}s) và đã bị dừng.",
            provider.display_name()
        )
    } else {
        format!(
            "{} timed out after {CLI_TIMEOUT_SECS}s and was terminated.",
            provider.display_name()
        )
    };
    if matches!(provider, AiProviderKind::AgyCli) {
        if is_vi {
            msg.push_str(
                " Mẹo: chọn model '-low' (vd. gemini-4-carbon-low) hoặc chạy 'agy server start' để phản hồi nhanh hơn.",
            );
        } else {
            msg.push_str(
                " Tip: pick a '-low' model (e.g. gemini-4-carbon-low) or run 'agy server start' for faster responses.",
            );
        }
    }
    msg
}

fn make_codex_temp_output_path() -> PathBuf {
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "thk-chat-codex-{}-{}-{}.txt",
        std::process::id(),
        nanos,
        seq
    ))
}

struct CliInvocation {
    args: Vec<String>,
    stdin_prompt: Option<String>,
    codex_output_file: Option<PathBuf>,
}

fn build_cli_invocation(
    provider: AiProviderKind,
    model: &str,
    extra_args_raw: &str,
    combined_prompt: &str,
) -> CliInvocation {
    let extra = split_cli_args(extra_args_raw);
    let model_trimmed = model.trim();
    let mut args: Vec<String> = Vec::new();
    let mut stdin_prompt: Option<String> = Some(combined_prompt.to_string());
    let mut codex_output_file: Option<PathBuf> = None;

    match provider {
        AiProviderKind::AgyCli => {
            // `agy` takes `-p=<prompt>` as an explicit flag value and does NOT read stdin;
            // put all options before `-p=<prompt>` and clamp safely below Windows CreateProcessW limit.
            let has_print_timeout = extra
                .iter()
                .any(|a| a == "--print-timeout" || a.starts_with("--print-timeout="));
            let has_effort = extra
                .iter()
                .any(|a| a == "--effort" || a.starts_with("--effort="));
            let has_extra_model = extra.iter().any(|a| {
                a == "--model" || a.starts_with("--model=") || a == "-m" || a.starts_with("-m=")
            });

            args.extend([
                "--output-format".to_string(),
                "text".to_string(),
                "--disable-slash-commands".to_string(),
                "--sandbox".to_string(),
            ]);
            if !has_print_timeout {
                args.push("--print-timeout".to_string());
                args.push("165s".to_string());
            }
            if !model_trimmed.is_empty() {
                args.push("--model".to_string());
                args.push(model_trimmed.to_string());
            } else if !has_effort && !has_extra_model {
                // Only apply fast default `--effort low` when no explicit model is chosen;
                // `agy` model IDs already encode effort and reject `--model ... --effort ...`.
                args.push("--effort".to_string());
                args.push("low".to_string());
            }
            args.extend(extra);
            let agy_prompt = truncate_chars(combined_prompt, MAX_AGY_ARGV_PROMPT_CHARS);
            args.push(format!("-p={agy_prompt}"));
            stdin_prompt = None;
        }
        AiProviderKind::CodexCli => {
            let out_file = make_codex_temp_output_path();
            let has_reasoning_effort = extra.iter().any(|a| a.contains("model_reasoning_effort"));
            args.extend([
                "exec".to_string(),
                "--skip-git-repo-check".to_string(),
                "--ephemeral".to_string(),
                "--sandbox".to_string(),
                "read-only".to_string(),
                "--color".to_string(),
                "never".to_string(),
                "-o".to_string(),
                out_file.to_string_lossy().into_owned(),
            ]);
            if !has_reasoning_effort {
                args.push("-c".to_string());
                args.push("model_reasoning_effort=\"low\"".to_string());
            }
            if !model_trimmed.is_empty() {
                args.push("-m".to_string());
                args.push(model_trimmed.to_string());
            }
            args.extend(extra);
            args.push("-".to_string());
            codex_output_file = Some(out_file);
        }
        AiProviderKind::ClaudeCli => {
            // Keep `--output-format text`, optional `--model`, and extra args BEFORE `-p`
            // so `-p` can never swallow `--output-format` while reading prompt from UTF-8 stdin.
            args.extend(["--output-format".to_string(), "text".to_string()]);
            if !model_trimmed.is_empty() {
                args.push("--model".to_string());
                args.push(model_trimmed.to_string());
            }
            args.extend(extra);
            args.push("-p".to_string());
        }
        AiProviderKind::GeminiCli => {
            // Pipe prompt cleanly over UTF-8 stdin with `--output-format text` (no empty `-p ""`
            // arg that triggers `@google/gemini-cli` exit code 2 or Windows `cmd.exe` quote mangling).
            args.extend(["--output-format".to_string(), "text".to_string()]);
            if !model_trimmed.is_empty() {
                args.push("--model".to_string());
                args.push(model_trimmed.to_string());
            }
            args.extend(extra);
        }
        AiProviderKind::CustomCli => {
            let mut substituted_prompt = false;
            for tok in extra {
                let mut replaced = tok;
                if replaced.contains("{prompt}") {
                    replaced = replaced.replace("{prompt}", combined_prompt);
                    substituted_prompt = true;
                }
                if !model_trimmed.is_empty() && replaced.contains("{model}") {
                    replaced = replaced.replace("{model}", model_trimmed);
                }
                args.push(replaced);
            }
            if substituted_prompt {
                stdin_prompt = None;
            }
        }
        _ => {}
    }

    CliInvocation {
        args,
        stdin_prompt,
        codex_output_file,
    }
}

async fn run_cli_request(req: AiRequest, is_vi: bool) -> Result<AiResponse, String> {
    let provider = req.config.provider;
    let cmd_raw = req.config.effective_cli_command();
    if cmd_raw.trim().is_empty() {
        return Err(if is_vi {
            format!(
                "Chưa nhập lệnh CLI cho {}. Vui lòng nhập đường dẫn hoặc tên lệnh tại Cài đặt -> Trợ lý AI.",
                provider.display_name()
            )
        } else {
            format!(
                "CLI command is empty for {}. Please configure a binary path or command name in Settings -> AI Assistant.",
                provider.display_name()
            )
        });
    }

    let exe_path = resolve_cli_executable(&cmd_raw).ok_or_else(|| {
        if is_vi {
            format!(
                "Không tìm thấy CLI \"{cmd_raw}\" ({}) trong PATH. Hãy cài đặt CLI này hoặc chỉ định đường dẫn đầy đủ tại Cài đặt -> Trợ lý AI.",
                provider.display_name()
            )
        } else {
            format!(
                "CLI executable \"{cmd_raw}\" ({}) was not found on PATH. Install the CLI or set its full executable path in Settings -> AI Assistant.",
                provider.display_name()
            )
        }
    })?;

    let model = req.config.effective_model().trim().to_string();
    let extra_args_raw = req.config.effective_cli_extra_args();
    let (system_prompt, user_prompt) = build_prompts(&req);
    let raw_combined_prompt = format_combined_prompt(&system_prompt, &user_prompt, req.action);
    let combined_prompt = clamp_cli_prompt(&raw_combined_prompt, req.action);
    let api_key_for_scrub = req.api_key.trim().to_string();

    debug!(
        "Running AI CLI request: provider={} exe={} action={}",
        provider.id(),
        exe_path.display(),
        req.action.label()
    );

    let started = Instant::now();
    let invocation = build_cli_invocation(provider, &model, &extra_args_raw, &combined_prompt);
    let provider_name = provider.display_name().to_string();
    let model_label = if !model.is_empty() {
        model
    } else if !provider.default_cli_command().is_empty() {
        format!("{} (default)", provider.default_cli_command())
    } else {
        "CLI default".to_string()
    };

    let output_result = tokio::task::spawn_blocking(move || -> Result<String, String> {
        let _temp_guard = TempFileGuard(invocation.codex_output_file.clone());

        let mut cmd = if cfg!(windows) && is_windows_batch_script(&exe_path) {
            let mut c = Command::new("cmd.exe");
            c.arg("/D").arg("/C").arg(&exe_path).args(&invocation.args);
            c
        } else {
            let mut c = Command::new(&exe_path);
            c.args(&invocation.args);
            c
        };

        cmd.current_dir(cli_sandbox_cwd())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(if invocation.stdin_prompt.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            });

        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn().map_err(|e| {
            let msg = if is_vi {
                format!("Không thể khởi chạy CLI \"{cmd_raw}\": {e}")
            } else {
                format!("Failed to launch CLI \"{cmd_raw}\": {e}")
            };
            scrub_secret(&msg, &api_key_for_scrub)
        })?;

        let stdout_handle = child.stdout.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = pipe.read_to_end(&mut buf);
                buf
            })
        });
        let stderr_handle = child.stderr.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = pipe.read_to_end(&mut buf);
                buf
            })
        });

        if let (Some(mut stdin_pipe), Some(prompt_text)) =
            (child.stdin.take(), invocation.stdin_prompt)
        {
            let _ = stdin_pipe.write_all(prompt_text.as_bytes());
            let _ = stdin_pipe.flush();
            drop(stdin_pipe);
        }

        let deadline = Instant::now() + Duration::from_secs(CLI_TIMEOUT_SECS);
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        kill_child_tree(&mut child);
                        return Err(format_cli_timeout_error(provider, is_vi));
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(e) => {
                    kill_child_tree(&mut child);
                    return Err(scrub_secret(
                        &format!("Failed waiting for {}: {e}", provider.display_name()),
                        &api_key_for_scrub,
                    ));
                }
            }
        };

        let stdout_bytes = stdout_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        let stderr_bytes = stderr_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        let stdout_clean = strip_ansi_codes(&String::from_utf8_lossy(&stdout_bytes))
            .trim()
            .to_string();
        let stderr_clean = strip_ansi_codes(&String::from_utf8_lossy(&stderr_bytes))
            .trim()
            .to_string();

        let codex_file_text = invocation
            .codex_output_file
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| strip_ansi_codes(&s).trim().to_string())
            .filter(|s| !s.is_empty());

        let final_text = codex_file_text.unwrap_or(stdout_clean);

        if !status.success() {
            let code_str = status
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "signal".to_string());
            let detail_raw = if !stderr_clean.is_empty() {
                stderr_clean
            } else {
                final_text
            };
            let detail = truncate_chars(&detail_raw, 360);
            let msg = if detail.is_empty() {
                if is_vi {
                    format!(
                        "{} thoát với mã lỗi {code_str}. Hãy kiểm tra trạng thái đăng nhập CLI trong terminal.",
                        provider.display_name()
                    )
                } else {
                    format!(
                        "{} exited with status {code_str}. Check CLI authentication and configuration in your terminal.",
                        provider.display_name()
                    )
                }
            } else if is_vi {
                format!("{} lỗi (mã {code_str}): {detail}", provider.display_name())
            } else {
                format!("{} failed (exit {code_str}): {detail}", provider.display_name())
            };
            return Err(scrub_secret(&msg, &api_key_for_scrub));
        }

        if final_text.is_empty() {
            return Err(if is_vi {
                format!("{} không trả về nội dung văn bản.", provider.display_name())
            } else {
                format!("{} returned empty output.", provider.display_name())
            });
        }

        Ok(final_text)
    })
    .await
    .map_err(|e| format!("CLI worker task panicked: {e}"))??;

    Ok(AiResponse {
        content: output_result,
        model: model_label,
        provider_name,
        latency_ms: started.elapsed().as_millis() as u64,
    })
}

/// Discover available tools from an MCP Server over Streamable HTTP / SSE (`JSON-RPC 2.0`).
pub async fn list_mcp_tools(base_url: &str, api_key: &str) -> Result<Vec<McpToolInfo>, String> {
    let url = validate_base_url(base_url, AiProviderKind::McpHttp, false)?;
    let key = api_key.trim();
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(AI_CONNECT_TIMEOUT_SECS))
        .timeout(Duration::from_secs(MCP_REQUEST_TIMEOUT_SECS))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client for MCP: {e}"))?;

    let session_id = mcp_initialize(&http, &url, key, false).await?;
    let result = mcp_rpc_call(
        &http,
        &url,
        key,
        session_id.as_deref(),
        2,
        "tools/list",
        json!({}),
        false,
    )
    .await?;

    Ok(parse_mcp_tools_list(&result))
}

async fn run_mcp_request(req: AiRequest, is_vi: bool) -> Result<AiResponse, String> {
    let provider = AiProviderKind::McpHttp;
    let url = validate_base_url(&req.config.effective_base_url(), provider, is_vi)?;
    let api_key = req.api_key.trim().to_string();
    let tool_name = req.config.mcp_tool_name.trim().to_string();
    let started = Instant::now();

    if req.action == AiActionKind::TestConnection && tool_name.is_empty() {
        let tools = list_mcp_tools(&url, &api_key).await?;
        let latency_ms = started.elapsed().as_millis() as u64;
        return Ok(AiResponse {
            content: format!("MCP kết nối thành công · Tìm thấy {} tool", tools.len()),
            model: "MCP".to_string(),
            provider_name: provider.display_name().to_string(),
            latency_ms,
        });
    }

    if tool_name.is_empty() {
        return Err(if is_vi {
            "Chưa chọn MCP Tool. Hãy bấm \"Tải danh sách Tool\" tại Cài đặt -> Trợ lý AI và chọn một tool."
                .to_string()
        } else {
            "No MCP tool is selected. Fetch and select a tool in Settings -> AI Assistant."
                .to_string()
        });
    }

    let (system_prompt, user_prompt) = build_prompts(&req);
    let full_prompt = format_combined_prompt(&system_prompt, &user_prompt, req.action);
    let prompt_arg = req.config.effective_mcp_prompt_arg();

    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(AI_CONNECT_TIMEOUT_SECS))
        .timeout(Duration::from_secs(MCP_REQUEST_TIMEOUT_SECS))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client for MCP: {e}"))?;

    debug!(
        "Running MCP request: url={} tool={} arg={} action={}",
        mask_url_secrets(&url),
        tool_name,
        prompt_arg,
        req.action.label()
    );

    let session_id = mcp_initialize(&http, &url, &api_key, is_vi).await?;

    let mut arguments = Map::new();
    arguments.insert(prompt_arg, Value::String(full_prompt));
    let call_params = json!({
        "name": tool_name,
        "arguments": Value::Object(arguments),
    });

    let result = mcp_rpc_call(
        &http,
        &url,
        &api_key,
        session_id.as_deref(),
        2,
        "tools/call",
        call_params,
        is_vi,
    )
    .await?;

    let content = extract_mcp_tool_call_output(&result, &api_key, is_vi)?;
    let latency_ms = started.elapsed().as_millis() as u64;

    Ok(AiResponse {
        content,
        model: tool_name,
        provider_name: provider.display_name().to_string(),
        latency_ms,
    })
}

async fn mcp_initialize(
    http: &reqwest::Client,
    url: &str,
    api_key: &str,
    is_vi: bool,
) -> Result<Option<String>, String> {
    let init_body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {
                "name": "THK-Chat",
                "version": env!("CARGO_PKG_VERSION")
            }
        }
    });

    let mut builder = http
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .json(&init_body);
    if !api_key.is_empty() {
        builder = builder.header("Authorization", format!("Bearer {api_key}"));
    }

    let resp = builder
        .send()
        .await
        .map_err(|e| map_transport_error(AiProviderKind::McpHttp, url, &e, api_key, is_vi))?;

    let status = resp.status();
    let session_id = resp
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let raw_body = resp
        .text()
        .await
        .map_err(|e| map_transport_error(AiProviderKind::McpHttp, url, &e, api_key, is_vi))?;

    if !status.is_success() {
        return Err(map_http_error(
            AiProviderKind::McpHttp,
            "initialize",
            status.as_u16(),
            &raw_body,
            api_key,
            is_vi,
        ));
    }

    // Validate JSON-RPC initialize reply (checking for JSON-RPC error object if body non-empty).
    if !raw_body.trim().is_empty() {
        let _ = parse_mcp_rpc_envelope(&content_type, &raw_body, 1, api_key)?;
    }

    // Best-effort `notifications/initialized`.
    let notif_body = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized",
        "params": {}
    });
    let mut notif_req = http
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .json(&notif_body);
    if !api_key.is_empty() {
        notif_req = notif_req.header("Authorization", format!("Bearer {api_key}"));
    }
    if let Some(ref sid) = session_id {
        notif_req = notif_req.header("mcp-session-id", sid);
    }
    let _ = notif_req.send().await;

    Ok(session_id)
}

#[allow(clippy::too_many_arguments)]
async fn mcp_rpc_call(
    http: &reqwest::Client,
    url: &str,
    api_key: &str,
    session_id: Option<&str>,
    id: u64,
    method: &str,
    params: Value,
    is_vi: bool,
) -> Result<Value, String> {
    let payload = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params
    });

    let mut builder = http
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .json(&payload);
    if !api_key.is_empty() {
        builder = builder.header("Authorization", format!("Bearer {api_key}"));
    }
    if let Some(sid) = session_id {
        builder = builder.header("mcp-session-id", sid);
    }

    let resp = builder
        .send()
        .await
        .map_err(|e| map_transport_error(AiProviderKind::McpHttp, url, &e, api_key, is_vi))?;
    let status = resp.status();
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let raw_body = resp
        .text()
        .await
        .map_err(|e| map_transport_error(AiProviderKind::McpHttp, url, &e, api_key, is_vi))?;

    if !status.is_success() {
        return Err(map_http_error(
            AiProviderKind::McpHttp,
            method,
            status.as_u16(),
            &raw_body,
            api_key,
            is_vi,
        ));
    }

    parse_mcp_rpc_envelope(&content_type, &raw_body, id, api_key)
}

fn jsonrpc_id_matches(val: &Value, expected_id: u64) -> bool {
    match val.get("id") {
        Some(Value::Number(n)) => n.as_u64() == Some(expected_id),
        Some(Value::String(s)) => s.trim().parse::<u64>().ok() == Some(expected_id),
        _ => false,
    }
}

/// Extract the JSON-RPC `result` from either a direct JSON payload or an SSE `text/event-stream`
/// response matching `expected_id`.
pub(crate) fn parse_mcp_rpc_envelope(
    content_type: &str,
    raw_body: &str,
    expected_id: u64,
    api_key: &str,
) -> Result<Value, String> {
    let trimmed = raw_body.trim();
    if trimmed.is_empty() {
        return Err("MCP server returned an empty response body.".to_string());
    }

    let is_sse = content_type.to_ascii_lowercase().contains("text/event-stream")
        || trimmed.starts_with("event:")
        || trimmed.starts_with("data:")
        || trimmed.starts_with(':');

    let envelope = if is_sse {
        parse_mcp_sse_frame(trimmed, expected_id)?
    } else {
        serde_json::from_str::<Value>(trimmed).map_err(|e| {
            scrub_secret(
                &format!("MCP server returned invalid JSON response: {e}"),
                api_key,
            )
        })?
    };

    if let Some(err_obj) = envelope.get("error").filter(|v| !v.is_null()) {
        let code = err_obj
            .get("code")
            .and_then(Value::as_i64)
            .map(|c| format!(" ({c})"))
            .unwrap_or_default();
        let msg = err_obj
            .get("message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| truncate_chars(&err_obj.to_string(), 220));
        return Err(scrub_secret(&format!("MCP error{code}: {msg}"), api_key));
    }

    Ok(envelope.get("result").cloned().unwrap_or(Value::Null))
}

/// Parse SSE (`text/event-stream`) `data:` frames and return the JSON-RPC object matching
/// `expected_id` (or the last valid JSON-RPC response frame if none carries `id`).
pub(crate) fn parse_mcp_sse_frame(raw_sse: &str, expected_id: u64) -> Result<Value, String> {
    let normalized = raw_sse.replace("\r\n", "\n");
    let mut frames: Vec<Value> = Vec::new();
    let mut data_lines: Vec<&str> = Vec::new();

    let flush_event = |lines: &mut Vec<&str>, out: &mut Vec<Value>| {
        if lines.is_empty() {
            return;
        }
        let payload = lines.join("\n");
        lines.clear();
        let trimmed = payload.trim();
        if trimmed.is_empty() || trimmed == "[DONE]" {
            return;
        }
        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
            out.push(val);
        }
    };

    for line in normalized.split('\n') {
        if line.trim().is_empty() {
            flush_event(&mut data_lines, &mut frames);
            continue;
        }
        if line.starts_with(':') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("data:") {
            let content = rest.strip_prefix(' ').unwrap_or(rest);
            data_lines.push(content);
        }
    }
    flush_event(&mut data_lines, &mut frames);

    if let Some(matched) = frames
        .iter()
        .rev()
        .find(|v| jsonrpc_id_matches(v, expected_id))
    {
        return Ok(matched.clone());
    }
    if let Some(fallback) = frames
        .into_iter()
        .rev()
        .find(|v| v.get("result").is_some() || v.get("error").is_some())
    {
        return Ok(fallback);
    }

    Err(format!(
        "MCP SSE stream did not contain a valid JSON-RPC response for id={expected_id}."
    ))
}

/// Inspect an MCP tool's `inputSchema` JSON object and infer the most suitable prompt argument key.
pub(crate) fn suggest_mcp_prompt_arg(input_schema: Option<&Value>) -> String {
    const PREFERRED: &[&str] = &[
        "prompt", "message", "query", "input", "text", "content", "question",
    ];
    let Some(props) = input_schema
        .and_then(|s| s.get("properties"))
        .and_then(Value::as_object)
    else {
        return "prompt".to_string();
    };

    for &want in PREFERRED {
        if let Some((actual_key, _)) = props
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(want))
        {
            return actual_key.clone();
        }
    }

    if let Some((first_string_key, _)) = props.iter().find(|(_, schema)| {
        schema
            .get("type")
            .and_then(Value::as_str)
            .is_none_or(|t| t.eq_ignore_ascii_case("string"))
    }) {
        return first_string_key.clone();
    }

    "prompt".to_string()
}

fn parse_mcp_tools_list(result: &Value) -> Vec<McpToolInfo> {
    let Some(tools) = result.get("tools").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(tools.len());
    for tool in tools {
        let Some(name) = tool
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let description = tool
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let suggested_prompt_arg = suggest_mcp_prompt_arg(tool.get("inputSchema"));
        out.push(McpToolInfo {
            name: name.to_string(),
            description,
            suggested_prompt_arg,
        });
    }
    out
}

fn extract_mcp_tool_call_output(
    result: &Value,
    api_key: &str,
    is_vi: bool,
) -> Result<String, String> {
    let text_from_content = result
        .get("content")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    item.get("text")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .filter(|s| !s.is_empty());

    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if is_error {
        let detail = text_from_content
            .or_else(|| {
                result
                    .get("structuredContent")
                    .map(|v| truncate_chars(&v.to_string(), 280))
            })
            .unwrap_or_else(|| truncate_chars(&result.to_string(), 280));
        let msg = if is_vi {
            format!("MCP tool báo lỗi: {detail}")
        } else {
            format!("MCP tool returned an error: {detail}")
        };
        return Err(scrub_secret(&msg, api_key));
    }

    if let Some(text) = text_from_content {
        return Ok(text);
    }

    if let Some(structured) = result.get("structuredContent").filter(|v| !v.is_null()) {
        if let Some(s) = structured.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            return Ok(s.to_string());
        }
        return Ok(
            serde_json::to_string_pretty(structured).unwrap_or_else(|_| structured.to_string())
        );
    }

    if !result.is_null() {
        let compact = result.to_string();
        if compact != "{}" && compact != "[]" {
            return Ok(compact);
        }
    }

    Err(if is_vi {
        "MCP tool không trả về nội dung văn bản.".to_string()
    } else {
        "MCP tool returned an empty response.".to_string()
    })
}

/// Execute an AI Assistant request against the configured provider (HTTP API, local AI CLI,
/// or MCP Server over HTTP / Web) with friendly errors and zero secret leakage.
pub async fn run_ai_request(req: AiRequest) -> Result<AiResponse, String> {
    let provider = req.config.provider;
    let is_vi = req.app_language_code.trim().eq_ignore_ascii_case("vi");

    if matches!(
        req.action,
        AiActionKind::ImproveDraft | AiActionKind::TranslateDraft
    ) && req.user_prompt.trim().is_empty()
        && req.reply_target.is_none()
    {
        return Err(if is_vi {
            "Vui lòng nhập nội dung tin nhắn trước khi dùng Trợ lý AI.".to_string()
        } else {
            "Please enter some draft text before invoking AI.".to_string()
        });
    }

    if provider.is_cli() {
        return run_cli_request(req, is_vi).await;
    }
    if provider.is_mcp() {
        return run_mcp_request(req, is_vi).await;
    }
    if provider.is_gemini_web() {
        return run_gemini_web_request(req, is_vi).await;
    }
    if provider == AiProviderKind::Cloudflare && !req.config.cloudflare_endpoint_ready() {
        return Err(if is_vi {
            "Chưa nhập Cloudflare Account ID (hoặc URL Cloudflare AI Gateway) trong Cài đặt → Trợ lý AI."
                .to_string()
        } else {
            "Cloudflare Account ID (or Cloudflare AI Gateway URL) is missing. Please configure it in Settings -> AI Assistant."
                .to_string()
        });
    }

    let base_url = validate_base_url(&req.config.effective_base_url(), provider, is_vi)?;
    let model = req.config.effective_model().trim().to_string();
    if model.is_empty() {
        return Err(if is_vi {
            format!(
                "Chưa cấu hình model cho {}. Vui lòng chọn hoặc nhập model tại Cài đặt -> Trợ lý AI.",
                provider.display_name()
            )
        } else {
            format!(
                "No model is configured for {}. Please choose or enter a model in Settings -> AI Assistant.",
                provider.display_name()
            )
        });
    }

    let api_key = req.api_key.trim().to_string();
    if provider.requires_api_key() && api_key.is_empty() {
        return Err(if is_vi {
            format!(
                "Chưa cấu hình API key cho {}. Vui lòng nhập API key tại Cài đặt -> Trợ lý AI.",
                provider.display_name()
            )
        } else {
            format!(
                "API key is missing for {}. Please configure your API key in Settings -> AI Assistant.",
                provider.display_name()
            )
        });
    }

    let (system_prompt, user_prompt) = build_prompts(&req);
    let temperature = if req.config.temperature.is_finite() {
        req.config.temperature.clamp(0.0, 2.0)
    } else {
        0.4
    };
    let is_test = matches!(req.action, AiActionKind::TestConnection);

    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(AI_CONNECT_TIMEOUT_SECS))
        .timeout(Duration::from_secs(AI_REQUEST_TIMEOUT_SECS))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client for AI request: {e}"))?;

    debug!(
        "Running AI request: provider={} model={} action={}",
        provider.id(),
        model,
        req.action.label()
    );

    let started = Instant::now();

    match provider {
        AiProviderKind::OpenAi
        | AiProviderKind::OpenRouter
        | AiProviderKind::Groq
        | AiProviderKind::Cloudflare
        | AiProviderKind::Ollama
        | AiProviderKind::Custom => {
            let endpoint = build_openai_endpoint(&base_url);
            let max_tokens = if is_test { 64 } else { 1536 };
            let payload = build_openai_payload(
                &model,
                &system_prompt,
                &user_prompt,
                temperature,
                max_tokens,
            );
            let mut builder = http
                .post(&endpoint)
                .header("Content-Type", "application/json")
                .json(&payload);
            if !api_key.is_empty() {
                builder = builder.header("Authorization", format!("Bearer {api_key}"));
            }
            if provider == AiProviderKind::OpenRouter {
                builder = builder
                    .header("HTTP-Referer", OPENROUTER_REFERER)
                    .header("X-Title", OPENROUTER_TITLE);
            }
            let resp = builder
                .send()
                .await
                .map_err(|e| map_transport_error(provider, &base_url, &e, &api_key, is_vi))?;
            let status = resp.status();
            let raw_body = resp
                .text()
                .await
                .map_err(|e| map_transport_error(provider, &base_url, &e, &api_key, is_vi))?;
            if !status.is_success() {
                return Err(map_http_error(
                    provider,
                    &model,
                    status.as_u16(),
                    &raw_body,
                    &api_key,
                    is_vi,
                ));
            }
            let json_val: Value = serde_json::from_str(&raw_body).map_err(|e| {
                scrub_secret(
                    &format!(
                        "{} returned invalid JSON response: {e}",
                        provider.display_name()
                    ),
                    &api_key,
                )
            })?;
            let latency_ms = started.elapsed().as_millis() as u64;
            parse_openai_response(&json_val, &model, provider, latency_ms)
        }
        AiProviderKind::Gemini => {
            let endpoint = build_gemini_endpoint(&base_url, &model)?;
            let max_tokens = if is_test { 64 } else { 1536 };
            let payload =
                build_gemini_payload(&system_prompt, &user_prompt, temperature, max_tokens);
            let resp = http
                .post(&endpoint)
                .header("Content-Type", "application/json")
                .header("x-goog-api-key", &api_key)
                .json(&payload)
                .send()
                .await
                .map_err(|e| map_transport_error(provider, &base_url, &e, &api_key, is_vi))?;
            let status = resp.status();
            let raw_body = resp
                .text()
                .await
                .map_err(|e| map_transport_error(provider, &base_url, &e, &api_key, is_vi))?;
            if !status.is_success() {
                return Err(map_http_error(
                    provider,
                    &model,
                    status.as_u16(),
                    &raw_body,
                    &api_key,
                    is_vi,
                ));
            }
            let json_val: Value = serde_json::from_str(&raw_body).map_err(|e| {
                scrub_secret(
                    &format!("Google Gemini returned invalid JSON response: {e}"),
                    &api_key,
                )
            })?;
            let latency_ms = started.elapsed().as_millis() as u64;
            parse_gemini_response(&json_val, &model, latency_ms)
        }
        AiProviderKind::Anthropic => {
            let endpoint = build_anthropic_endpoint(&base_url);
            let max_tokens = if is_test { 64 } else { 1536 };
            let payload = build_anthropic_payload(
                &model,
                &system_prompt,
                &user_prompt,
                temperature,
                max_tokens,
            );
            let resp = http
                .post(&endpoint)
                .header("Content-Type", "application/json")
                .header("x-api-key", &api_key)
                .header("anthropic-version", ANTHROPIC_API_VERSION)
                .json(&payload)
                .send()
                .await
                .map_err(|e| map_transport_error(provider, &base_url, &e, &api_key, is_vi))?;
            let status = resp.status();
            let raw_body = resp
                .text()
                .await
                .map_err(|e| map_transport_error(provider, &base_url, &e, &api_key, is_vi))?;
            if !status.is_success() {
                return Err(map_http_error(
                    provider,
                    &model,
                    status.as_u16(),
                    &raw_body,
                    &api_key,
                    is_vi,
                ));
            }
            let json_val: Value = serde_json::from_str(&raw_body).map_err(|e| {
                scrub_secret(
                    &format!("Anthropic Claude returned invalid JSON response: {e}"),
                    &api_key,
                )
            })?;
            let latency_ms = started.elapsed().as_millis() as u64;
            parse_anthropic_response(&json_val, &model, latency_ms)
        }
        AiProviderKind::AgyCli
        | AiProviderKind::CodexCli
        | AiProviderKind::ClaudeCli
        | AiProviderKind::GeminiCli
        | AiProviderKind::CustomCli
        | AiProviderKind::GeminiWeb
        | AiProviderKind::McpHttp => unreachable!("CLI, GeminiWeb, and MCP providers handled above"),
    }
}

fn validate_base_url(
    raw: &str,
    provider: AiProviderKind,
    is_vi: bool,
) -> Result<String, String> {
    let raw_trimmed = raw.trim();
    // Preserve query parameters (e.g. `https://host/mcp?key=SECRET`) intact while normalizing
    // trailing slashes on plain path-only URLs.
    let trimmed = if raw_trimmed.contains('?') {
        raw_trimmed
    } else {
        raw_trimmed.trim_end_matches('/')
    };
    if trimmed.is_empty() {
        return Err(if is_vi {
            format!(
                "Chưa cấu hình Base URL cho {}. Vui lòng nhập URL http:// hoặc https:// hợp lệ.",
                provider.display_name()
            )
        } else {
            format!(
                "Base URL is missing for {}. Please configure a valid http:// or https:// endpoint.",
                provider.display_name()
            )
        });
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| {
        if is_vi {
            format!(
                "Base URL không hợp lệ cho {}. Cần định dạng http:// hoặc https://.",
                provider.display_name()
            )
        } else {
            format!(
                "Invalid base URL for {}. Expected an http:// or https:// URL.",
                provider.display_name()
            )
        }
    })?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(if is_vi {
            format!(
                "Chỉ hỗ trợ giao thức http:// hoặc https:// cho {}.",
                provider.display_name()
            )
        } else {
            format!(
                "Unsupported base URL scheme for {}. Only http:// and https:// endpoints are allowed.",
                provider.display_name()
            )
        });
    }
    Ok(trimmed.to_string())
}

fn language_instruction(lang: AiResponseLanguage, app_lang_code: &str) -> &'static str {
    match lang {
        AiResponseLanguage::Vi => "Always write your response clearly in Vietnamese (Tiếng Việt).",
        AiResponseLanguage::En => "Always write your response clearly in English.",
        AiResponseLanguage::Ja => "Always write your response clearly in Japanese (日本語).",
        AiResponseLanguage::Auto => match app_lang_code.trim().to_ascii_lowercase().as_str() {
            "vi" => "Match the language of the conversation; if ambiguous, respond in Vietnamese (Tiếng Việt).",
            "ja" => "Match the language of the conversation; if ambiguous, respond in Japanese (日本語).",
            "en" => "Match the language of the conversation; if ambiguous, respond in English.",
            _ => "Respond in the same language as the conversation or user request.",
        },
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut iter = text.chars();
    let taken: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{taken}...")
    } else {
        taken
    }
}

fn format_single_message(msg: &AiContextMessage) -> String {
    let sender = if msg.sender.trim().is_empty() {
        "Unknown"
    } else {
        msg.sender.trim()
    };
    let body = truncate_chars(msg.body.trim(), MAX_SINGLE_MESSAGE_CHARS);
    if body.is_empty() {
        return String::new();
    }
    if msg.time_label.trim().is_empty() {
        format!("{sender}: {body}")
    } else {
        format!("[{}] {}: {}", msg.time_label.trim(), sender, body)
    }
}

fn format_context_transcript(
    messages: &[AiContextMessage],
    max_messages: usize,
    max_total_chars: usize,
) -> String {
    if messages.is_empty() {
        return String::new();
    }
    let limit = max_messages.clamp(1, 200);
    let start = messages.len().saturating_sub(limit);
    let slice = &messages[start..];

    let mut lines = Vec::with_capacity(slice.len());
    let mut total_chars = 0usize;
    for msg in slice {
        let line = format_single_message(msg);
        if line.is_empty() {
            continue;
        }
        let line_len = line.chars().count();
        if total_chars + line_len > max_total_chars && !lines.is_empty() {
            break;
        }
        total_chars += line_len + 1;
        lines.push(line);
    }
    lines.join("\n")
}

/// Build `(system_prompt, user_prompt)` tailored to `req.action`.
fn build_prompts(req: &AiRequest) -> (String, String) {
    if matches!(req.action, AiActionKind::TestConnection) {
        return (
            "You are a connectivity test endpoint.".to_string(),
            "Reply with only: OK".to_string(),
        );
    }

    let mut system_parts = vec![
        "You are THK-Chat AI Assistant, a concise and practical workplace chat assistant for Chatwork."
            .to_string(),
        language_instruction(req.config.response_language, &req.app_language_code).to_string(),
        "Be accurate, grounded strictly in the provided messages, and avoid fabricating facts."
            .to_string(),
    ];
    let custom_sys = req.config.system_prompt.trim();
    if !custom_sys.is_empty() {
        system_parts.push(custom_sys.to_string());
    }
    let system_prompt = system_parts.join("\n");

    let room_label = if req.room_name.trim().is_empty() {
        "Current Room"
    } else {
        req.room_name.trim()
    };
    let max_context_chars = if req.config.provider.is_cli()
        && matches!(req.action, AiActionKind::SummarizeRoom | AiActionKind::DraftMessage)
    {
        MAX_CLI_PROMPT_CHARS.saturating_sub(1_500)
    } else {
        MAX_TOTAL_CONTEXT_CHARS
    };
    let transcript = format_context_transcript(
        &req.room_context,
        req.config.max_context_messages,
        max_context_chars,
    );
    let tone = if req.tone_hint.trim().is_empty() {
        "professional and clear"
    } else {
        req.tone_hint.trim()
    };
    let instruction = req.user_prompt.trim();

    let user_prompt = match req.action {
        AiActionKind::SummarizeRoom => {
            if transcript.is_empty() {
                format!(
                    "Room: \"{room_label}\"\nNo recent messages were provided. Politely let the user know there are no messages to summarize."
                )
            } else {
                let mut p = format!(
                    "Summarize the recent conversation in Chatwork room \"{room_label}\".\n\
Structure your summary concisely with:\n\
- Key topics discussed\n\
- Decisions made\n\
- Open questions / blockers\n\
- Action items (with owners & deadlines if mentioned)\n\n\
Conversation:\n{transcript}"
                );
                if !instruction.is_empty() {
                    p.push_str("\n\nAdditional focus from user:\n");
                    p.push_str(instruction);
                }
                p
            }
        }
        AiActionKind::DraftMessage => {
            let mut p = format!(
                "Draft a ready-to-send Chatwork message for room \"{room_label}\".\n\
Tone: {tone}.\n\
Return ONLY the final message text ready to paste into Chatwork (no surrounding quotes or meta-commentary)."
            );
            if !instruction.is_empty() {
                p.push_str("\n\nWhat the user wants to say:\n");
                p.push_str(instruction);
            }
            if !transcript.is_empty() {
                p.push_str("\n\nRecent room context:\n");
                p.push_str(&transcript);
            }
            p
        }
        AiActionKind::DraftReply => {
            let mut p = format!(
                "Draft a ready-to-send Chatwork reply in room \"{room_label}\".\n\
Tone: {tone}.\n\
Return ONLY the reply body ready to insert into the composer (no surrounding quotes or explanation)."
            );
            if let Some(ref target) = req.reply_target {
                let formatted = format_single_message(target);
                if !formatted.is_empty() {
                    p.push_str("\n\nMessage being replied to:\n");
                    p.push_str(&formatted);
                }
            }
            if !instruction.is_empty() {
                p.push_str("\n\nUser guidance:\n");
                p.push_str(instruction);
            }
            if !transcript.is_empty() {
                p.push_str("\n\nSurrounding room context:\n");
                p.push_str(&transcript);
            }
            p
        }
        AiActionKind::ImproveDraft => {
            let mut p = format!(
                "Improve and polish the following Chatwork draft for room \"{room_label}\" so it is clear, natural, and well-structured.\n\
Tone: {tone}.\n\
Preserve all Chatwork tags (e.g. [To:...], [rp ...], [info]...[/info]), names, dates, URLs, and key facts.\n\
Return ONLY the improved message text (no explanation preamble).\n\n\
Original draft:\n{instruction}"
            );
            if !transcript.is_empty() {
                p.push_str("\n\nRecent room context (for reference only):\n");
                p.push_str(&transcript);
            }
            p
        }
        AiActionKind::TranslateDraft => {
            let target_lang = req
                .target_language
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("English");
            let source = if !instruction.is_empty() {
                instruction.to_string()
            } else if let Some(ref target) = req.reply_target {
                target.body.trim().to_string()
            } else {
                transcript
            };
            format!(
                "Translate the following Chatwork message naturally into {target_lang}.\n\
Preserve Chatwork tags (e.g. [To:...], [rp ...]), names, numbers, and URLs.\n\
Return ONLY the translated text.\n\n\
Text:\n{source}"
            )
        }
        AiActionKind::TestConnection => "Reply with only: OK".to_string(),
    };

    (system_prompt, user_prompt)
}

fn build_openai_endpoint(base_url: &str) -> String {
    let clean = base_url.trim().trim_end_matches('/');
    if clean.ends_with("/chat/completions") || clean.contains("/ai/run/") {
        clean.to_string()
    } else {
        format!("{clean}/chat/completions")
    }
}

fn is_openai_reasoning_model(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    let tail = lower.rsplit('/').next().unwrap_or(&lower);
    tail.starts_with("o1") || tail.starts_with("o3") || tail.starts_with("o4")
}

fn build_openai_payload(
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    temperature: f32,
    max_tokens: u32,
) -> Value {
    let mut map = Map::new();
    map.insert("model".into(), json!(model));
    map.insert(
        "messages".into(),
        json!([
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_prompt }
        ]),
    );
    if is_openai_reasoning_model(model) {
        map.insert("max_completion_tokens".into(), json!(max_tokens));
    } else {
        map.insert("temperature".into(), json!(temperature));
        map.insert("max_tokens".into(), json!(max_tokens));
    }
    Value::Object(map)
}

fn extract_openai_content(message: &Value) -> Option<String> {
    match message.get("content") {
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        Some(Value::Array(parts)) => {
            let joined = parts
                .iter()
                .filter_map(|p| {
                    p.as_str()
                        .or_else(|| p.get("text").and_then(Value::as_str))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
                .collect::<Vec<_>>()
                .join("\n");
            (!joined.is_empty()).then_some(joined)
        }
        _ => None,
    }
}

fn parse_openai_response(
    raw: &Value,
    requested_model: &str,
    provider: AiProviderKind,
    latency_ms: u64,
) -> Result<AiResponse, String> {
    let content = raw
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|choice| choice.get("message"))
        .and_then(extract_openai_content)
        .or_else(|| {
            // Cloudflare Workers AI native `/ai/run/...` fallback shape: `{ "result": { "response": "..." } }`
            raw.get("result")
                .and_then(|r| r.get("response"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .ok_or_else(|| {
            format!(
                "{} returned an empty response (no assistant text in choices[0].message.content).",
                provider.display_name()
            )
        })?;

    let model = raw
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(requested_model)
        .to_string();

    Ok(AiResponse {
        content,
        model,
        provider_name: provider.display_name().to_string(),
        latency_ms,
    })
}

fn build_gemini_endpoint(base_url: &str, model: &str) -> Result<String, String> {
    let clean_base = base_url.trim().trim_end_matches('/');
    let clean_model = model.trim().trim_start_matches("models/");
    if clean_model.is_empty()
        || clean_model.contains('/')
        || clean_model.contains('?')
        || clean_model.contains('#')
        || clean_model.chars().any(char::is_whitespace)
    {
        return Err(
            "Invalid Google Gemini model name. Expected e.g. \"gemini-2.5-flash\".".to_string(),
        );
    }
    Ok(format!("{clean_base}/models/{clean_model}:generateContent"))
}

fn build_gemini_payload(
    system_prompt: &str,
    user_prompt: &str,
    temperature: f32,
    max_tokens: u32,
) -> Value {
    json!({
        "systemInstruction": {
            "parts": [{ "text": system_prompt }]
        },
        "contents": [
            {
                "role": "user",
                "parts": [{ "text": user_prompt }]
            }
        ],
        "generationConfig": {
            "temperature": temperature,
            "maxOutputTokens": max_tokens
        }
    })
}

fn parse_gemini_response(
    raw: &Value,
    requested_model: &str,
    latency_ms: u64,
) -> Result<AiResponse, String> {
    let first_candidate = raw
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first());

    let text = first_candidate
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("")
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty());

    let content = match text {
        Some(t) => t,
        None => {
            let reason = first_candidate
                .and_then(|c| c.get("finishReason"))
                .and_then(Value::as_str)
                .or_else(|| {
                    raw.get("promptFeedback")
                        .and_then(|pf| pf.get("blockReason"))
                        .and_then(Value::as_str)
                })
                .unwrap_or("empty response");
            return Err(format!(
                "Google Gemini returned no text output (reason: {reason})."
            ));
        }
    };

    let model = raw
        .get("modelVersion")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(requested_model)
        .to_string();

    Ok(AiResponse {
        content,
        model,
        provider_name: AiProviderKind::Gemini.display_name().to_string(),
        latency_ms,
    })
}

fn build_anthropic_endpoint(base_url: &str) -> String {
    let clean = base_url.trim().trim_end_matches('/');
    if clean.ends_with("/messages") {
        clean.to_string()
    } else {
        format!("{clean}/messages")
    }
}

fn build_anthropic_payload(
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    temperature: f32,
    max_tokens: u32,
) -> Value {
    json!({
        "model": model,
        "max_tokens": max_tokens,
        "temperature": temperature.clamp(0.0, 1.0),
        "system": system_prompt,
        "messages": [
            { "role": "user", "content": user_prompt }
        ]
    })
}

fn parse_anthropic_response(
    raw: &Value,
    requested_model: &str,
    latency_ms: u64,
) -> Result<AiResponse, String> {
    let content = raw
        .get("content")
        .and_then(Value::as_array)
        .map(|blocks| {
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "Anthropic Claude returned an empty response (no text content blocks).".to_string()
        })?;

    let model = raw
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(requested_model)
        .to_string();

    Ok(AiResponse {
        content,
        model,
        provider_name: AiProviderKind::Anthropic.display_name().to_string(),
        latency_ms,
    })
}

fn extract_upstream_error_detail(raw_body: &str) -> Option<String> {
    let trimmed = raw_body.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        let msg = val
            .get("error")
            .and_then(|e| {
                e.as_str()
                    .or_else(|| e.get("message").and_then(Value::as_str))
            })
            .or_else(|| {
                val.get("errors")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                    .and_then(|e| e.get("message").and_then(Value::as_str))
            })
            .or_else(|| val.get("message").and_then(Value::as_str))
            .or_else(|| val.get("detail").and_then(Value::as_str));
        if let Some(m) = msg.map(str::trim).filter(|s| !s.is_empty()) {
            return Some(truncate_chars(m, 220));
        }
    }
    if !trimmed.starts_with('<') {
        return Some(truncate_chars(trimmed, 180));
    }
    None
}

/// Mask secret query parameters (`?key=`, `&key=`, `?token=`, `&token=`, `?api_key=`, `&api_key=`)
/// in URLs, log lines, and error strings so credentials NEVER leak into logs or UI messages.
pub fn mask_url_secrets(s: &str) -> String {
    static URL_SECRET_RE: OnceLock<Regex> = OnceLock::new();
    let re = URL_SECRET_RE.get_or_init(|| {
        Regex::new(r#"(?i)([?&](?:key|token|api_key)=)[^&\s"'<>]+"#).unwrap()
    });
    re.replace_all(s, "${1}***").into_owned()
}

fn scrub_secret(text: &str, api_key: &str) -> String {
    let masked_urls = mask_url_secrets(text);
    let key = api_key.trim();
    if key.len() >= 4 {
        masked_urls.replace(key, "[REDACTED]")
    } else {
        masked_urls
    }
}

fn map_http_error(
    provider: AiProviderKind,
    model: &str,
    status: u16,
    raw_body: &str,
    api_key: &str,
    is_vi: bool,
) -> String {
    let name = provider.display_name();
    let detail = extract_upstream_error_detail(raw_body)
        .map(|d| scrub_secret(&d, api_key))
        .filter(|d| !d.is_empty());

    let suffix = detail.map(|d| format!(" ({d})")).unwrap_or_default();

    let msg = match status {
        401 | 403 => {
            if is_vi {
                format!(
                    "API key không hợp lệ hoặc bị từ chối bởi {name} (HTTP {status}). Vui lòng kiểm tra lại tại Cài đặt -> Trợ lý AI.{suffix}"
                )
            } else {
                format!(
                    "Invalid API key or unauthorized request for {name} (HTTP {status}). Please verify your API key in Settings -> AI Assistant.{suffix}"
                )
            }
        }
        404 => {
            if is_vi {
                format!(
                    "Không tìm thấy model \"{model}\" hoặc endpoint trên {name} (HTTP 404). Hãy kiểm tra tên model và Base URL.{suffix}"
                )
            } else {
                format!(
                    "Model \"{model}\" or endpoint was not found on {name} (HTTP 404). Check the model name and base URL.{suffix}"
                )
            }
        }
        429 => {
            if is_vi {
                format!(
                    "Vượt giới hạn tốc độ / hạn mức trên {name} (HTTP 429). Vui lòng thử lại sau hoặc đổi model/provider.{suffix}"
                )
            } else {
                format!(
                    "Rate limit or quota exceeded on {name} (HTTP 429). Please wait a moment or switch model/provider.{suffix}"
                )
            }
        }
        500..=599 => {
            if is_vi {
                format!("Lỗi máy chủ {name} (HTTP {status}). Vui lòng thử lại sau.{suffix}")
            } else {
                format!("{name} server error (HTTP {status}). Please try again shortly.{suffix}")
            }
        }
        _ => {
            if is_vi {
                format!("Yêu cầu tới {name} thất bại (HTTP {status}).{suffix}")
            } else {
                format!("{name} request failed (HTTP {status}).{suffix}")
            }
        }
    };
    scrub_secret(&msg, api_key)
}

fn map_transport_error(
    provider: AiProviderKind,
    base_url: &str,
    err: &reqwest::Error,
    api_key: &str,
    is_vi: bool,
) -> String {
    let raw_msg = if err.is_timeout() {
        if is_vi {
            format!(
                "Yêu cầu tới {} quá thời gian chờ ({}s). Hãy thử model nhanh hơn hoặc giảm số tin nhắn ngữ cảnh.",
                provider.display_name(),
                AI_REQUEST_TIMEOUT_SECS
            )
        } else {
            format!(
                "{} request timed out after {}s. Try a faster model or fewer context messages.",
                provider.display_name(),
                AI_REQUEST_TIMEOUT_SECS
            )
        }
    } else if provider == AiProviderKind::Ollama && err.is_connect() {
        if is_vi {
            format!(
                "Không thể kết nối tới Ollama tại {base_url}. Hãy đảm bảo Ollama đang chạy (`ollama serve`) và đã tải model."
            )
        } else {
            format!(
                "Could not connect to Ollama at {base_url}. Make sure Ollama is running (`ollama serve`) and the model is pulled."
            )
        }
    } else if err.is_connect() {
        if is_vi {
            format!(
                "Không thể kết nối tới {} tại {base_url}. Vui lòng kiểm tra kết nối mạng và Base URL.",
                provider.display_name()
            )
        } else {
            format!(
                "Could not connect to {} at {base_url}. Check your network connection and base URL.",
                provider.display_name()
            )
        }
    } else {
        format!("Network error talking to {}: {err}", provider.display_name())
    };
    scrub_secret(&raw_msg, api_key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    fn sample_request(provider: AiProviderKind, action: AiActionKind) -> AiRequest {
        let mut config = AiConfig::default();
        config.select_provider(provider);
        AiRequest {
            config,
            api_key: "sk-super-secret-test-key-9999".to_string(),
            action,
            user_prompt: "Confirm we will release tomorrow at 10am.".to_string(),
            tone_hint: "professional and concise".to_string(),
            room_name: "Engineering".to_string(),
            room_context: vec![
                AiContextMessage {
                    sender: "An".to_string(),
                    time_label: "09:15".to_string(),
                    body: "Please review PR #42 before 5pm.".to_string(),
                },
                AiContextMessage {
                    sender: "Binh".to_string(),
                    time_label: "09:20".to_string(),
                    body: "Will do, I will also deploy staging tonight.".to_string(),
                },
            ],
            reply_target: Some(AiContextMessage {
                sender: "An".to_string(),
                time_label: "09:15".to_string(),
                body: "Please review PR #42 before 5pm.".to_string(),
            }),
            target_language: Some("Japanese".to_string()),
            app_language_code: "en".to_string(),
        }
    }

    #[test]
    fn openai_request_builder_and_response_parser_cover_standard_and_reasoning_models() {
        assert_eq!(
            build_openai_endpoint("https://api.openai.com/v1"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            build_openai_endpoint("https://api.openai.com/v1/chat/completions/"),
            "https://api.openai.com/v1/chat/completions"
        );

        let payload = build_openai_payload("gpt-4o-mini", "sys", "usr", 0.3, 1536);
        assert_eq!(payload["model"], "gpt-4o-mini");
        assert_eq!(payload["max_tokens"], 1536);
        assert_eq!(payload["messages"][0]["role"], "system");
        assert_eq!(payload["messages"][1]["content"], "usr");
        assert!(payload.get("temperature").is_some());

        let reasoning = build_openai_payload("o3-mini", "sys", "usr", 0.4, 512);
        assert_eq!(reasoning["max_completion_tokens"], 512);
        assert!(reasoning.get("max_tokens").is_none());
        assert!(reasoning.get("temperature").is_none());

        let resp_json = json!({
            "model": "gpt-4o-mini-2024-07-18",
            "choices": [
                {
                    "message": {
                        "role": "assistant",
                        "content": "  Summary bullet 1\nSummary bullet 2  "
                    }
                }
            ]
        });
        let parsed =
            parse_openai_response(&resp_json, "gpt-4o-mini", AiProviderKind::OpenAi, 312)
                .expect("valid OpenAI response");
        assert_eq!(parsed.content, "Summary bullet 1\nSummary bullet 2");
        assert_eq!(parsed.model, "gpt-4o-mini-2024-07-18");
        assert_eq!(parsed.provider_name, "OpenAI");
        assert_eq!(parsed.latency_ms, 312);

        let multipart_json = json!({
            "choices": [
                {
                    "message": {
                        "content": [
                            { "type": "text", "text": "Part A" },
                            { "type": "text", "text": "Part B" }
                        ]
                    }
                }
            ]
        });
        let parsed_mp = parse_openai_response(
            &multipart_json,
            "openai/gpt-4o-mini",
            AiProviderKind::OpenRouter,
            180,
        )
        .expect("multipart OpenAI response");
        assert_eq!(parsed_mp.content, "Part A\nPart B");
        assert_eq!(parsed_mp.model, "openai/gpt-4o-mini");
        assert_eq!(parsed_mp.provider_name, "OpenRouter");
        assert_eq!(parsed_mp.latency_ms, 180);
    }

    #[test]
    fn gemini_request_builder_and_response_parser_keep_keys_out_of_url() {
        let ep = build_gemini_endpoint(
            "https://generativelanguage.googleapis.com/v1beta",
            "gemini-2.5-flash",
        )
        .expect("valid Gemini endpoint");
        assert_eq!(
            ep,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent"
        );
        assert!(
            !ep.contains("key="),
            "API key must never be placed in URL query"
        );

        let stripped = build_gemini_endpoint(
            "https://generativelanguage.googleapis.com/v1beta/",
            "models/gemini-2.5-pro",
        )
        .expect("leading models/ prefix should be normalized");
        assert_eq!(
            stripped,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:generateContent"
        );
        assert!(build_gemini_endpoint(
            "https://generativelanguage.googleapis.com/v1beta",
            "bad/model?key=leak"
        )
        .is_err());

        let payload = build_gemini_payload("system rules", "hello gemini", 0.5, 1536);
        assert_eq!(
            payload["systemInstruction"]["parts"][0]["text"],
            "system rules"
        );
        assert_eq!(payload["contents"][0]["role"], "user");
        assert_eq!(payload["contents"][0]["parts"][0]["text"], "hello gemini");
        assert_eq!(payload["generationConfig"]["maxOutputTokens"], 1536);

        let resp = json!({
            "modelVersion": "gemini-2.5-flash",
            "candidates": [
                {
                    "content": {
                        "parts": [
                            { "text": "Hello " },
                            { "text": "from Gemini!" }
                        ]
                    },
                    "finishReason": "STOP"
                }
            ]
        });
        let parsed =
            parse_gemini_response(&resp, "gemini-2.5-flash", 220).expect("valid Gemini resp");
        assert_eq!(parsed.content, "Hello from Gemini!");
        assert_eq!(parsed.model, "gemini-2.5-flash");
        assert_eq!(parsed.provider_name, "Google Gemini");
        assert_eq!(parsed.latency_ms, 220);

        let safety_blocked = json!({
            "candidates": [
                { "finishReason": "SAFETY" }
            ]
        });
        let err = parse_gemini_response(&safety_blocked, "gemini-2.5-flash", 90).unwrap_err();
        assert!(err.contains("SAFETY"));
    }

    #[test]
    fn anthropic_request_builder_and_response_parser_clamp_temperature_and_parse_blocks() {
        assert_eq!(
            build_anthropic_endpoint("https://api.anthropic.com/v1"),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            build_anthropic_endpoint("https://api.anthropic.com/v1/messages"),
            "https://api.anthropic.com/v1/messages"
        );

        let payload = build_anthropic_payload("claude-sonnet-4-20250514", "sys", "usr", 1.8, 1536);
        assert_eq!(payload["model"], "claude-sonnet-4-20250514");
        assert_eq!(payload["max_tokens"], 1536);
        assert_eq!(payload["temperature"], 1.0);
        assert_eq!(payload["system"], "sys");
        assert_eq!(payload["messages"][0]["role"], "user");
        assert_eq!(payload["messages"][0]["content"], "usr");

        let resp = json!({
            "model": "claude-sonnet-4-20250514",
            "content": [
                { "type": "thinking", "thinking": "internal" },
                { "type": "text", "text": "Action item 1" },
                { "type": "text", "text": "Action item 2" }
            ]
        });
        let parsed = parse_anthropic_response(&resp, "claude-sonnet-4-20250514", 415)
            .expect("valid Claude resp");
        assert_eq!(parsed.content, "Action item 1\nAction item 2");
        assert_eq!(parsed.provider_name, "Anthropic Claude");
        assert_eq!(parsed.latency_ms, 415);
    }

    #[test]
    fn prompt_builder_respects_language_actions_and_context_limits() {
        let mut req = sample_request(AiProviderKind::OpenAi, AiActionKind::SummarizeRoom);
        req.config.response_language = AiResponseLanguage::Vi;
        req.config.system_prompt = "Use concise bullet points.".to_string();
        req.config.max_context_messages = 1;

        let (sys, usr) = build_prompts(&req);
        assert!(sys.contains("Tiếng Việt"));
        assert!(sys.contains("Use concise bullet points."));
        assert!(usr.contains("Engineering"));
        assert!(!usr.contains("PR #42"));
        assert!(usr.contains("deploy staging tonight"));

        let reply_req = sample_request(AiProviderKind::Anthropic, AiActionKind::DraftReply);
        let (_, reply_usr) = build_prompts(&reply_req);
        assert!(reply_usr.contains("Message being replied to:"));
        assert!(reply_usr.contains("PR #42"));

        let improve_req = sample_request(AiProviderKind::Groq, AiActionKind::ImproveDraft);
        let (_, imp_usr) = build_prompts(&improve_req);
        assert!(imp_usr.contains("Original draft:"));
        assert!(imp_usr.contains("release tomorrow at 10am"));

        let translate_req = sample_request(AiProviderKind::Gemini, AiActionKind::TranslateDraft);
        let (_, tr_usr) = build_prompts(&translate_req);
        assert!(tr_usr.contains("Japanese"));
        assert!(tr_usr.contains("release tomorrow at 10am"));

        let test_req = sample_request(AiProviderKind::Ollama, AiActionKind::TestConnection);
        let (_, test_usr) = build_prompts(&test_req);
        assert_eq!(test_usr, "Reply with only: OK");
    }

    #[test]
    fn error_mapping_and_debug_never_leak_api_keys() {
        let secret = "sk-live-secret-123456789";
        let req = sample_request(AiProviderKind::OpenAi, AiActionKind::DraftMessage);
        let dbg = format!("{req:?}");
        assert!(dbg.contains("[REDACTED]"));
        assert!(!dbg.contains("sk-super-secret-test-key-9999"));

        let err_401 = map_http_error(
            AiProviderKind::OpenAi,
            "gpt-4o-mini",
            401,
            &format!(r#"{{"error":{{"message":"Incorrect API key provided: {secret}"}}}}"#),
            secret,
            false,
        );
        assert!(err_401.contains("Invalid API key"));
        assert!(err_401.contains("401"));
        assert!(
            !err_401.contains(secret),
            "API key must be scrubbed from errors"
        );

        let err_404 = map_http_error(
            AiProviderKind::Gemini,
            "gemini-unknown",
            404,
            r#"{"error":{"message":"models/gemini-unknown is not found"}}"#,
            secret,
            false,
        );
        assert!(err_404.contains("gemini-unknown"));
        assert!(err_404.contains("404"));

        let err_429_vi = map_http_error(
            AiProviderKind::Anthropic,
            "claude-sonnet-4-20250514",
            429,
            r#"{"error":{"message":"rate limit exceeded"}}"#,
            secret,
            true,
        );
        assert!(err_429_vi.contains("429"));
        assert!(err_429_vi.contains("Anthropic Claude"));
    }

    #[test]
    fn cli_arg_splitting_ansi_stripping_and_invocations_work_cleanly() {
        assert_eq!(
            split_cli_args(r#"--flag "hello world" 'single quoted' --path C:\Users\Admin\cfg.json"#),
            vec![
                "--flag",
                "hello world",
                "single quoted",
                "--path",
                r"C:\Users\Admin\cfg.json",
            ]
        );
        assert_eq!(
            split_cli_args(r#"--msg "escaped \"quote\" \\ ok" """#),
            vec!["--msg", r#"escaped "quote" \ ok"#, ""]
        );

        let colored = "\x1b[32m✓ Ready\x1b[0m\r\n\x1b[1;34mLine 2\x1b[0m\x1b]0;Title\x07";
        assert_eq!(strip_ansi_codes(colored), "✓ Ready\nLine 2");

        // AgyCli invocation with explicit model: options FIRST, `--print-timeout 165s`,
        // NO `--effort` (conflicts with `--model`), `-p=<prompt>` LAST, `stdin_prompt = None`
        let agy = build_cli_invocation(
            AiProviderKind::AgyCli,
            "gemini-4-carbon-low",
            "--verbose",
            "hello prompt",
        );
        assert_eq!(
            agy.args,
            vec![
                "--output-format",
                "text",
                "--disable-slash-commands",
                "--sandbox",
                "--print-timeout",
                "165s",
                "--model",
                "gemini-4-carbon-low",
                "--verbose",
                "-p=hello prompt",
            ]
        );
        assert!(!agy.args.iter().any(|a| a == "--effort" || a.starts_with("--effort=")));
        assert!(agy.stdin_prompt.is_none());
        assert!(
            !agy.args.windows(2).any(|w| w[0] == "-p" && w[1] == "--output-format"),
            "`-p` must never precede `--output-format`"
        );

        // AgyCli invocation with empty model: adds `--effort low` + `--print-timeout 165s`
        let agy_default = build_cli_invocation(AiProviderKind::AgyCli, "", "", "ping");
        assert_eq!(
            agy_default.args,
            vec![
                "--output-format",
                "text",
                "--disable-slash-commands",
                "--sandbox",
                "--print-timeout",
                "165s",
                "--effort",
                "low",
                "-p=ping",
            ]
        );

        // AgyCli respects user `--effort` and `--print-timeout` overrides without duplicating
        let agy_override = build_cli_invocation(
            AiProviderKind::AgyCli,
            "",
            "--effort medium --print-timeout 120s",
            "ping",
        );
        assert_eq!(
            agy_override.args,
            vec![
                "--output-format",
                "text",
                "--disable-slash-commands",
                "--sandbox",
                "--effort",
                "medium",
                "--print-timeout",
                "120s",
                "-p=ping",
            ]
        );
        // AgyCli skips `--effort low` when user sets `--model` via extra args
        let agy_extra_model = build_cli_invocation(
            AiProviderKind::AgyCli,
            "",
            "--model=gemini-4-carbon-low --print-timeout=90s",
            "ping",
        );
        assert!(!agy_extra_model.args.iter().any(|a| a == "--effort" || a.starts_with("--effort=")));
        assert!(!agy_extra_model.args.iter().any(|a| a == "165s"));

        // Oversized prompt for AgyCli is safely clamped <= 24_000 chars (+ `...`) for CreateProcessW
        let huge_prompt = "a".repeat(30_000);
        let agy_huge = build_cli_invocation(AiProviderKind::AgyCli, "", "", &huge_prompt);
        let p_arg = agy_huge.args.last().unwrap();
        assert!(p_arg.starts_with("-p="));
        assert!(p_arg.chars().count() <= MAX_AGY_ARGV_PROMPT_CHARS + 6);
        assert!(agy_huge.stdin_prompt.is_none());

        // CodexCli invocation with default `-c model_reasoning_effort="low"`, temp output file + `-` stdin marker
        let codex = build_cli_invocation(AiProviderKind::CodexCli, "gpt-5.4-mini", "", "prompt");
        assert_eq!(codex.args[0], "exec");
        assert!(codex.args.contains(&"--skip-git-repo-check".to_string()));
        assert!(codex.args.contains(&"--ephemeral".to_string()));
        assert!(
            codex
                .args
                .windows(2)
                .any(|w| w[0] == "-c" && w[1] == "model_reasoning_effort=\"low\""),
            "CodexCli should default to low reasoning effort"
        );
        assert!(codex.args.contains(&"-m".to_string()));
        assert_eq!(codex.args.last().map(String::as_str), Some("-"));
        assert!(codex.codex_output_file.is_some());
        assert_eq!(codex.stdin_prompt.as_deref(), Some("prompt"));

        // CodexCli respects user `model_reasoning_effort` override without injecting `"low"`
        let codex_override = build_cli_invocation(
            AiProviderKind::CodexCli,
            "gpt-5.4",
            r#"-c model_reasoning_effort="medium""#,
            "prompt",
        );
        assert!(
            !codex_override
                .args
                .iter()
                .any(|a| a == "model_reasoning_effort=\"low\""),
            "CodexCli must not override user's model_reasoning_effort"
        );
        assert!(
            codex_override
                .args
                .iter()
                .any(|a| a.contains("model_reasoning_effort") && a.contains("medium"))
        );
        let codex_override_toml = build_cli_invocation(
            AiProviderKind::CodexCli,
            "gpt-5.4",
            r#"-c 'model_reasoning_effort="high"'"#,
            "prompt",
        );
        assert!(
            !codex_override_toml
                .args
                .iter()
                .any(|a| a == "model_reasoning_effort=\"low\"")
        );
        assert!(
            codex_override_toml
                .args
                .iter()
                .any(|a| a == "model_reasoning_effort=\"high\"")
        );

        // Dedicated empty sandbox working directory exists and lives under `%TEMP%/thk-chat-ai-empty`
        let sandbox = cli_sandbox_cwd();
        assert_eq!(
            sandbox.file_name().and_then(|n| n.to_str()),
            Some("thk-chat-ai-empty")
        );
        assert!(sandbox.is_dir());

        // CLI prompt budget clamping for SummarizeRoom / DraftMessage + actionable AgyCli timeout hint
        assert_eq!(CLI_TIMEOUT_SECS, 180);
        assert_eq!(CLI_MODELS_TIMEOUT_SECS, 30);
        let long_summary_prompt = "x".repeat(20_000);
        let clamped_summary = clamp_cli_prompt(&long_summary_prompt, AiActionKind::SummarizeRoom);
        assert!(clamped_summary.chars().count() <= MAX_CLI_PROMPT_CHARS);
        let clamped_draft = clamp_cli_prompt(&long_summary_prompt, AiActionKind::DraftMessage);
        assert!(clamped_draft.chars().count() <= MAX_CLI_PROMPT_CHARS);
        let agy_timeout_vi = format_cli_timeout_error(AiProviderKind::AgyCli, true);
        assert!(agy_timeout_vi.contains("180s"));
        assert!(agy_timeout_vi.contains("gemini-4-carbon-low"));
        assert!(agy_timeout_vi.contains("agy server start"));
        let agy_timeout_en = format_cli_timeout_error(AiProviderKind::AgyCli, false);
        assert!(agy_timeout_en.contains("180s"));
        assert!(agy_timeout_en.contains("agy server start"));
        let codex_timeout_vi = format_cli_timeout_error(AiProviderKind::CodexCli, true);
        assert!(codex_timeout_vi.contains("180s"));
        assert!(!codex_timeout_vi.contains("agy server start"));

        // ClaudeCli invocation: `--output-format text` + `--model` BEFORE `-p`, piped stdin
        let claude = build_cli_invocation(AiProviderKind::ClaudeCli, "sonnet", "--verbose", "hi");
        assert_eq!(
            claude.args,
            vec!["--output-format", "text", "--model", "sonnet", "--verbose", "-p"]
        );
        assert_eq!(claude.stdin_prompt.as_deref(), Some("hi"));

        // GeminiCli invocation: `--output-format text` with NO empty `""` arg, piped stdin
        let gemini = build_cli_invocation(
            AiProviderKind::GeminiCli,
            "gemini-2.5-flash",
            "--sandbox",
            "hi",
        );
        assert_eq!(
            gemini.args,
            vec!["--output-format", "text", "--model", "gemini-2.5-flash", "--sandbox"]
        );
        assert!(!gemini.args.iter().any(|a| a.is_empty()));
        assert_eq!(gemini.stdin_prompt.as_deref(), Some("hi"));

        // CustomCli with `{prompt}` placeholder switches stdin off
        let custom_arg = build_cli_invocation(
            AiProviderKind::CustomCli,
            "",
            r#"--ask "{prompt}""#,
            "Xin chào Việt Nam",
        );
        assert_eq!(custom_arg.args, vec!["--ask", "Xin chào Việt Nam"]);
        assert!(custom_arg.stdin_prompt.is_none());

        // CustomCli without `{prompt}` keeps stdin piping
        let custom_stdin = build_cli_invocation(AiProviderKind::CustomCli, "", "--raw", "hello");
        assert_eq!(custom_stdin.args, vec!["--raw"]);
        assert_eq!(custom_stdin.stdin_prompt.as_deref(), Some("hello"));
    }

    #[test]
    fn cli_executable_resolution_prefers_exe_cmd_bat_over_ps1_and_detect_never_panics() {
        let dir = std::env::temp_dir().join(format!(
            "thk-chat-cli-detect-test-{}-{}",
            std::process::id(),
            TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");

        #[cfg(windows)]
        {
            // Only `.ps1` present -> MUST return None
            let ps1_only = dir.join("psonly.ps1");
            std::fs::write(&ps1_only, "echo hi").unwrap();
            assert_eq!(
                resolve_cli_executable_in_dirs("psonly", std::slice::from_ref(&dir)),
                None
            );
            assert_eq!(resolve_explicit_cli_path(&ps1_only), None);

            // `.ps1` + `.cmd` present -> MUST choose `.cmd`
            std::fs::write(dir.join("codex.ps1"), "echo ps1").unwrap();
            let codex_cmd = dir.join("codex.cmd");
            std::fs::write(&codex_cmd, "@echo off").unwrap();
            assert_eq!(
                resolve_cli_executable_in_dirs("codex", std::slice::from_ref(&dir)),
                Some(codex_cmd.clone())
            );
            assert_eq!(
                resolve_explicit_cli_path(&dir.join("codex.ps1")),
                Some(codex_cmd)
            );

            // `.bat` + `.cmd` + `.exe` present -> MUST prefer `.exe`
            std::fs::write(dir.join("agy.bat"), "@echo off").unwrap();
            std::fs::write(dir.join("agy.cmd"), "@echo off").unwrap();
            let agy_exe = dir.join("agy.exe");
            std::fs::write(&agy_exe, "MZ").unwrap();
            assert_eq!(
                resolve_cli_executable_in_dirs("agy", std::slice::from_ref(&dir)),
                Some(agy_exe)
            );
        }

        let _ = std::fs::remove_dir_all(&dir);

        // Live environment scan must never panic regardless of installed tools
        let _detected = detect_installed_ai_clis();
    }

    #[test]
    fn mcp_sse_frame_parsing_and_input_schema_prompt_arg_suggestion() {
        let sse = "\
: keepalive comment\n\
event: message\n\
data: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{\"progress\":50}}\n\
\n\
event: message\n\
data: {\"jsonrpc\":\"2.0\",\"id\":2,\n\
data: \"result\":{\"content\":[{\"type\":\"text\",\"text\":\"Hello from SSE\"}]}}\n\
\n";
        let result = parse_mcp_rpc_envelope("text/event-stream", sse, 2, "secret-token")
            .expect("SSE frame should parse");
        let text = extract_mcp_tool_call_output(&result, "secret-token", false)
            .expect("text extraction");
        assert_eq!(text, "Hello from SSE");

        // Error envelope scrubbing
        let err_json = r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32602,"message":"Bad token secret-token"}}"#;
        let err = parse_mcp_rpc_envelope("application/json", err_json, 2, "secret-token")
            .unwrap_err();
        assert!(err.contains("-32602"));
        assert!(!err.contains("secret-token"));
        assert!(err.contains("[REDACTED]"));

        // `inputSchema` prompt arg suggestion priority
        let schema_msg = json!({
            "type": "object",
            "properties": {
                "temperature": { "type": "number" },
                "message": { "type": "string" },
                "text": { "type": "string" }
            }
        });
        assert_eq!(suggest_mcp_prompt_arg(Some(&schema_msg)), "message");

        let schema_prompt = json!({
            "type": "object",
            "properties": {
                "query": { "type": "string" },
                "prompt": { "type": "string" }
            }
        });
        assert_eq!(suggest_mcp_prompt_arg(Some(&schema_prompt)), "prompt");

        let schema_custom = json!({
            "type": "object",
            "properties": {
                "limit": { "type": "integer" },
                "user_request": { "type": "string" }
            }
        });
        assert_eq!(suggest_mcp_prompt_arg(Some(&schema_custom)), "user_request");
        assert_eq!(suggest_mcp_prompt_arg(None), "prompt");
    }

    fn spawn_mock_mcp_server(
        use_sse_for_call: bool,
        expected_auth: &'static str,
        max_requests: usize,
    ) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let addr = listener.local_addr().unwrap();
        let url = format!("http://{addr}/mcp");

        let handle = std::thread::spawn(move || {
            for _ in 0..max_requests {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut reader = BufReader::new(stream.try_clone().unwrap());

                let mut request_line = String::new();
                if reader.read_line(&mut request_line).is_err() {
                    break;
                }
                let mut content_length = 0usize;
                let mut auth_header = String::new();
                let mut session_header = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        let kl = k.trim().to_ascii_lowercase();
                        let val = v.trim().to_string();
                        if kl == "content-length" {
                            content_length = val.parse().unwrap_or(0);
                        } else if kl == "authorization" {
                            auth_header = val;
                        } else if kl == "mcp-session-id" {
                            session_header = val;
                        }
                    }
                }
                let mut body_buf = vec![0u8; content_length];
                let _ = reader.read_exact(&mut body_buf);
                let rpc: Value = serde_json::from_slice(&body_buf).unwrap_or(Value::Null);
                let method = rpc.get("method").and_then(Value::as_str).unwrap_or("");
                let id = rpc.get("id").and_then(Value::as_u64).unwrap_or(0);

                if !expected_auth.is_empty() && auth_header != expected_auth {
                    let body = r#"{"error":{"message":"Unauthorized"}}"#;
                    let resp = format!(
                        "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    continue;
                }

                match method {
                    "initialize" => {
                        let body = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "protocolVersion": MCP_PROTOCOL_VERSION,
                                "capabilities": { "tools": {} },
                                "serverInfo": { "name": "mock-mcp", "version": "1.0.0" }
                            }
                        })
                        .to_string();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nMcp-Session-Id: sess-42\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    "notifications/initialized" => {
                        let resp =
                            "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    "tools/list" => {
                        assert_eq!(session_header, "sess-42");
                        let body = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "tools": [
                                    {
                                        "name": "chat_assistant",
                                        "description": "Summarize or draft Chatwork messages",
                                        "inputSchema": {
                                            "type": "object",
                                            "properties": {
                                                "query": { "type": "string" }
                                            }
                                        }
                                    }
                                ]
                            }
                        })
                        .to_string();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    "tools/call" => {
                        assert_eq!(session_header, "sess-42");
                        let tool = rpc["params"]["name"].as_str().unwrap_or("");
                        let arg_val = rpc["params"]["arguments"]["query"].as_str().unwrap_or("");
                        let rpc_reply = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": [
                                    {
                                        "type": "text",
                                        "text": format!("MCP[{tool}]: received {} chars", arg_val.chars().count())
                                    }
                                ]
                            }
                        })
                        .to_string();
                        if use_sse_for_call {
                            let body = format!(
                                "event: message\ndata: {rpc_reply}\n\n"
                            );
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = stream.write_all(resp.as_bytes());
                        } else {
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                rpc_reply.len(),
                                rpc_reply
                            );
                            let _ = stream.write_all(resp.as_bytes());
                        }
                    }
                    _ => {
                        let resp =
                            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(resp.as_bytes());
                    }
                }
            }
        });

        (url, handle)
    }

    #[tokio::test]
    async fn mcp_http_mock_server_handles_initialize_session_tools_list_and_json_and_sse_calls() {
        // 1. JSON mode: TestConnection (empty tool -> lists tools) + `tools/call`
        let (url_json, h_json) = spawn_mock_mcp_server(false, "Bearer mcp-secret-99", 6);

        let mut test_req = sample_request(AiProviderKind::McpHttp, AiActionKind::TestConnection);
        test_req.config.base_url = url_json.clone();
        test_req.config.mcp_tool_name.clear();
        test_req.api_key = "mcp-secret-99".to_string();

        let test_resp = run_ai_request(test_req)
            .await
            .expect("MCP TestConnection should list tools");
        assert!(test_resp.content.contains("Tìm thấy 1 tool"));
        assert_eq!(test_resp.model, "MCP");
        assert_eq!(test_resp.provider_name, "MCP Server (HTTP / Web)");

        let mut call_req = sample_request(AiProviderKind::McpHttp, AiActionKind::SummarizeRoom);
        call_req.config.base_url = url_json;
        call_req.config.mcp_tool_name = "chat_assistant".to_string();
        call_req.config.mcp_prompt_arg = "query".to_string();
        call_req.api_key = "mcp-secret-99".to_string();

        let call_resp = run_ai_request(call_req)
            .await
            .expect("MCP JSON tools/call should succeed");
        assert!(call_resp.content.starts_with("MCP[chat_assistant]: received "));
        assert_eq!(call_resp.model, "chat_assistant");
        let _ = h_json.join();

        // 2. SSE mode: `list_mcp_tools` + SSE `tools/call`
        let (url_sse, h_sse) = spawn_mock_mcp_server(true, "", 6);
        let tools = list_mcp_tools(&url_sse, "")
            .await
            .expect("list_mcp_tools should parse schema");
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "chat_assistant");
        assert_eq!(tools[0].suggested_prompt_arg, "query");

        let mut sse_req = sample_request(AiProviderKind::McpHttp, AiActionKind::DraftMessage);
        sse_req.config.base_url = url_sse;
        sse_req.config.mcp_tool_name = "chat_assistant".to_string();
        sse_req.config.mcp_prompt_arg = "query".to_string();
        sse_req.api_key.clear();

        let sse_resp = run_ai_request(sse_req)
            .await
            .expect("MCP SSE tools/call should succeed");
        assert!(sse_resp.content.starts_with("MCP[chat_assistant]: received "));
        let _ = h_sse.join();
    }

    #[tokio::test]
    async fn run_ai_request_validates_key_url_model_cli_and_empty_draft_before_network() {
        // Missing API key for cloud provider (Vietnamese guidance)
        let mut no_key = sample_request(AiProviderKind::OpenAi, AiActionKind::SummarizeRoom);
        no_key.api_key.clear();
        no_key.app_language_code = "vi".to_string();
        let err = run_ai_request(no_key).await.unwrap_err();
        assert!(err.contains("API key"));
        assert!(err.contains("Trợ lý AI"));

        // Invalid base URL scheme
        let mut bad_url = sample_request(AiProviderKind::Ollama, AiActionKind::TestConnection);
        bad_url.api_key.clear();
        bad_url.config.base_url = "ftp://localhost:11434".to_string();
        let err = run_ai_request(bad_url).await.unwrap_err();
        assert!(err.contains("http://") || err.contains("https://"));

        // Empty draft for ImproveDraft
        let mut empty_draft = sample_request(AiProviderKind::Ollama, AiActionKind::ImproveDraft);
        empty_draft.api_key.clear();
        empty_draft.user_prompt = "   ".to_string();
        empty_draft.reply_target = None;
        let err = run_ai_request(empty_draft).await.unwrap_err();
        assert!(err.contains("draft"));

        // Missing CustomCli command
        let mut empty_cli = sample_request(AiProviderKind::CustomCli, AiActionKind::TestConnection);
        empty_cli.config.cli_command.clear();
        let err = run_ai_request(empty_cli).await.unwrap_err();
        assert!(err.contains("CLI command is empty"));

        // Nonexistent CLI executable returns friendly not-found guidance
        let mut missing_cli =
            sample_request(AiProviderKind::CustomCli, AiActionKind::TestConnection);
        missing_cli.config.cli_command = "definitely_nonexistent_thk_cli_xyz_999".to_string();
        let err = run_ai_request(missing_cli).await.unwrap_err();
        assert!(err.contains("not found"));
    }

    #[tokio::test]
    async fn cloudflare_workers_ai_validation_url_assembly_and_native_response_fallback() {
        // 1. Missing Cloudflare Account ID must return clear localized error before network
        let mut missing_id = sample_request(AiProviderKind::Cloudflare, AiActionKind::SummarizeRoom);
        missing_id.app_language_code = "vi".to_string();
        missing_id.config.cloudflare_account_id.clear();
        let err_vi = run_ai_request(missing_id).await.unwrap_err();
        assert_eq!(
            err_vi,
            "Chưa nhập Cloudflare Account ID (hoặc URL Cloudflare AI Gateway) trong Cài đặt → Trợ lý AI."
        );

        // 2. OpenAI-compatible URL assembly with Account ID substituted
        let mut cfg = AiConfig::default();
        cfg.select_provider(AiProviderKind::Cloudflare);
        cfg.cloudflare_account_id = "0123456789abcdef0123456789abcdef".to_string();
        assert!(cfg.cloudflare_endpoint_ready());
        assert_eq!(
            build_openai_endpoint(&cfg.effective_base_url()),
            "https://api.cloudflare.com/client/v4/accounts/0123456789abcdef0123456789abcdef/ai/v1/chat/completions"
        );

        // Native `/ai/run/...` URL stays intact (no `/chat/completions` appended)
        assert_eq!(
            build_openai_endpoint(
                "https://api.cloudflare.com/client/v4/accounts/acc123/ai/run/@cf/meta/llama-3.3-70b-instruct-fp8-fast"
            ),
            "https://api.cloudflare.com/client/v4/accounts/acc123/ai/run/@cf/meta/llama-3.3-70b-instruct-fp8-fast"
        );

        // 3. Native Workers AI `{ "result": { "response": "..." } }` fallback parsing
        let native_resp = json!({
            "success": true,
            "result": {
                "response": "  Xin chào từ Cloudflare Workers AI!  "
            }
        });
        let parsed = parse_openai_response(
            &native_resp,
            "@cf/meta/llama-3.3-70b-instruct-fp8-fast",
            AiProviderKind::Cloudflare,
            195,
        )
        .expect("Cloudflare native result.response fallback should parse");
        assert_eq!(parsed.content, "Xin chào từ Cloudflare Workers AI!");
        assert_eq!(parsed.model, "@cf/meta/llama-3.3-70b-instruct-fp8-fast");
        assert_eq!(parsed.provider_name, "Cloudflare Workers AI");
        assert_eq!(parsed.latency_ms, 195);

        // 4. Cloudflare `errors[0].message` error detail extraction
        let cf_err = map_http_error(
            AiProviderKind::Cloudflare,
            "@cf/meta/llama-3.3-70b-instruct-fp8-fast",
            401,
            r#"{"success":false,"errors":[{"code":10000,"message":"Authentication error"}]}"#,
            "cf-secret-token",
            false,
        );
        assert!(cf_err.contains("Cloudflare Workers AI"));
        assert!(cf_err.contains("Authentication error"));
    }

    #[tokio::test]
    async fn mcp_http_preserves_query_key_on_dispatch_and_masks_url_secrets_in_logs_and_errors() {
        assert_eq!(
            mask_url_secrets("https://example.ts.net/mcp?key=supersecret"),
            "https://example.ts.net/mcp?key=***"
        );
        assert_eq!(
            mask_url_secrets("Failed POST https://h.test/mcp?foo=1&token=tok99&api_key=ak77&bar=2"),
            "Failed POST https://h.test/mcp?foo=1&token=***&api_key=***&bar=2"
        );

        let mut req_dbg = sample_request(AiProviderKind::McpHttp, AiActionKind::TestConnection);
        req_dbg.config.base_url = "https://example.ts.net/mcp?key=supersecret".to_string();
        let dbg_str = format!("{req_dbg:?}");
        assert!(dbg_str.contains("?key=***"));
        assert!(!dbg_str.contains("supersecret"));

        // Local server verifying exact `?key=supersecret` query preservation on HTTP POST
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let addr = listener.local_addr().unwrap();
        let url_with_key = format!("http://{addr}/mcp?key=supersecret");

        let server = std::thread::spawn(move || {
            for _ in 0..3 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                if reader.read_line(&mut req_line).is_err() {
                    break;
                }
                assert!(
                    req_line.contains("/mcp?key=supersecret"),
                    "MCP HTTP request must preserve ?key= query param, got: {req_line}"
                );
                let mut content_length = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_length = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
                let mut body_buf = vec![0u8; content_length];
                let _ = reader.read_exact(&mut body_buf);
                let rpc: Value = serde_json::from_slice(&body_buf).unwrap_or(Value::Null);
                let method = rpc.get("method").and_then(Value::as_str).unwrap_or("");
                let id = rpc.get("id").and_then(Value::as_u64).unwrap_or(0);
                let resp = match method {
                    "initialize" => {
                        let b = json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":MCP_PROTOCOL_VERSION,"capabilities":{"tools":{}}}}).to_string();
                        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", b.len(), b)
                    }
                    "notifications/initialized" => {
                        "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                    }
                    _ => {
                        let b = json!({"jsonrpc":"2.0","id":id,"result":{"tools":[{"name":"thk_overview","description":"Overview","inputSchema":{"type":"object","properties":{}}}]}}).to_string();
                        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", b.len(), b)
                    }
                };
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let tools = list_mcp_tools(&url_with_key, "")
            .await
            .expect("list_mcp_tools should preserve ?key=supersecret");
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "thk_overview");
        let _ = server.join();

        // Errors referencing URLs with `?key=` MUST scrub the key before returning to UI
        let err = map_http_error(
            AiProviderKind::McpHttp,
            "tools/list",
            403,
            r#"{"error":{"message":"Rejected https://h.test/mcp?key=supersecret"}}"#,
            "",
            false,
        );
        assert!(err.contains("?key=***"));
        assert!(!err.contains("supersecret"));
    }

    #[test]
    fn gemini_web_sha1_nist_vectors_and_sapisidhash() {
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");

        let expected_hash = sha1_hex(b"1700000000 sap_test_value https://gemini.google.com");
        assert_eq!(
            make_sapisidhash("sap_test_value", 1_700_000_000),
            format!("SAPISIDHASH 1700000000_{expected_hash}")
        );
    }

    #[test]
    fn gemini_web_cookie_parser_supports_all_five_formats_and_domain_scoring() {
        // 1. gemini-cookie-sync-extension JSON object
        let sync_json = r#"{"cookie":"SAPISID=sap1; __Secure-1PSID=psid1; NID=nid1","sapisid":"sap1"}"#;
        let p1 = parse_gemini_web_cookie_input(sync_json).expect("sync json");
        assert_eq!(p1.cookie_count, 3);
        assert!(p1.has_sapisid);
        assert!(p1.has_psid);
        assert_eq!(p1.sapisid.as_deref(), Some("sap1"));
        assert_eq!(
            summarize_saved_gemini_cookie(&p1.to_storage_json()),
            Some((3, true, true))
        );

        // 2. Cookie-Editor / EditThisCookie JSON array with domain filtering & scoring
        let editor_json = r#"[
            {"name":"SAPISID","value":"from_gemini_sub","domain":"gemini.google.com"},
            {"name":"SAPISID","value":"from_dot_google","domain":".google.com"},
            {"name":"__Secure-1PSID","value":"psid_google","domain":".google.com"},
            {"name":"UNRELATED","value":"drop_me","domain":".example.com"}
        ]"#;
        let p2 = parse_gemini_web_cookie_input(editor_json).expect("editor array");
        assert_eq!(p2.cookie_count, 2);
        assert_eq!(p2.sapisid.as_deref(), Some("from_dot_google"));
        assert!(p2.cookie_header.contains("SAPISID=from_dot_google"));
        assert!(!p2.cookie_header.contains("UNRELATED"));

        // 3a. Wrapped `{"cookies": [...]}`
        let wrapped = r#"{"cookies":[{"name":"__Secure-1PAPISID","value":"ap1","domain":"google.com"},{"name":"SID","value":"sid1","domain":".google.com"}]}"#;
        let p3a = parse_gemini_web_cookie_input(wrapped).expect("wrapped cookies");
        assert_eq!(p3a.cookie_count, 2);
        assert_eq!(p3a.sapisid.as_deref(), Some("ap1"));
        assert!(p3a.has_psid);

        // 3b. Flat JSON map
        let flat_map = r#"{"SAPISID":"sap_flat","__Secure-3PSID":"psid3"}"#;
        let p3b = parse_gemini_web_cookie_input(flat_map).expect("flat map");
        assert_eq!(p3b.cookie_count, 2);
        assert!(p3b.has_sapisid && p3b.has_psid);

        // 4. Raw `Cookie:` header string
        let raw_hdr = "Cookie: SAPISID=sap_hdr; __Secure-1PSID=psid_hdr\r\n";
        let p4 = parse_gemini_web_cookie_input(raw_hdr).expect("raw header");
        assert_eq!(p4.cookie_count, 2);
        assert_eq!(p4.sapisid.as_deref(), Some("sap_hdr"));

        // 5. Netscape cookies.txt (including `#HttpOnly_` rows and non-Google domain filtering)
        let netscape = "\
# Netscape HTTP Cookie File\n\
.google.com\tTRUE\t/\tTRUE\t1900000000\tSAPISID\tsap_netscape\n\
#HttpOnly_.google.com\tTRUE\t/\tTRUE\t1900000000\t__Secure-1PSID\tpsid_netscape\n\
.other.org\tTRUE\t/\tTRUE\t1900000000\tSESSION\tignore_me\n";
        let p5 = parse_gemini_web_cookie_input(netscape).expect("netscape cookies.txt");
        assert_eq!(p5.cookie_count, 2);
        assert_eq!(p5.sapisid.as_deref(), Some("sap_netscape"));
        assert!(p5.has_psid);
        assert!(!p5.cookie_header.contains("ignore_me"));

        // Empty / invalid rejected cleanly
        assert!(parse_gemini_web_cookie_input("   ").is_err());
        assert!(parse_gemini_web_cookie_input("not a cookie string").is_err());
        assert_eq!(summarize_saved_gemini_cookie(""), None);
    }

    #[test]
    fn gemini_web_model_think_resolution_payload_and_response_parser() {
        assert_eq!(resolve_gemini_web_model("gemini-3.7-flash"), (1, 4, "gemini-3.7-flash".into()));
        assert_eq!(resolve_gemini_web_model("gemini-3.6-flash"), (1, 4, "gemini-3.6-flash".into()));
        assert_eq!(resolve_gemini_web_model("gemini-3.5-flash-thinking"), (2, 0, "gemini-3.5-flash-thinking".into()));
        assert_eq!(resolve_gemini_web_model("gemini-3.1-pro"), (3, 4, "gemini-3.1-pro".into()));
        assert_eq!(resolve_gemini_web_model("gemini-auto"), (4, 4, "gemini-auto".into()));
        assert_eq!(resolve_gemini_web_model("gemini-3.5-flash-thinking-lite"), (5, 0, "gemini-3.5-flash-thinking-lite".into()));
        assert_eq!(resolve_gemini_web_model("gemini-flash-lite"), (6, 4, "gemini-flash-lite".into()));
        assert_eq!(resolve_gemini_web_model("gemini-3.1-pro@think=2"), (3, 2, "gemini-3.1-pro@think=2".into()));
        assert_eq!(resolve_gemini_web_model("gemini-3.6-flash@think=9"), (1, 4, "gemini-3.6-flash@think=9".into()));

        // Verify 80-element inner payload structure
        let f_req = build_gemini_web_stream_payload("Hello Gemini", 3, 2, true).unwrap();
        let outer: Value = serde_json::from_str(&f_req).unwrap();
        let inner: Value = serde_json::from_str(outer[1].as_str().unwrap()).unwrap();
        let arr = inner.as_array().unwrap();
        assert_eq!(arr.len(), 80);
        assert_eq!(arr[0][0], "Hello Gemini");
        assert_eq!(arr[17], json!([[2]]));
        assert_eq!(arr[41], json!([1]));
        assert_eq!(arr[45], json!(1));
        assert_eq!(arr[79], json!(3));

        // StreamGenerate chunk parsing + code_reference/code_stdout stripping
        let inner_chunk_1 = json!([null, null, null, null, [["rc_1", ["Xin chào"]]]]).to_string();
        let inner_chunk_2 = json!([
            null,
            null,
            null,
            null,
            [[
                "rc_1",
                ["Xin chào đội ngũ!\n```pythoncode_reference&code_event_index=0\nprint(1)\n```\n```code_stdout&code_event_index=1\n1\n```\nTóm tắt xong."]
            ]]
        ])
        .to_string();
        let raw_stream = format!(
            ")]}}'\n\n123\n{}\n456\n{}\n",
            json!([["wrb.fr", null, inner_chunk_1]]),
            json!([["wrb.fr", null, inner_chunk_2]]),
        );
        let extracted = extract_gemini_web_response_text(&raw_stream).expect("extract text");
        assert_eq!(extracted, "Xin chào đội ngũ!\n\nTóm tắt xong.");

        // BardErrorInfo [1052] detection
        let bard_err_raw = r#")]}'

102
[["wrb.fr",null,null,null,null,[8,null,[["type.googleapis.com/assistant.lamda.BardErrorInfo",[1052]]]]]]
"#;
        assert_eq!(
            extract_gemini_web_response_text(bard_err_raw),
            Err(GeminiWebParseError::BardError(1052))
        );
        let err_msg = format_gemini_web_bard_error(1052, true);
        assert!(err_msg.contains("1052"));
        assert!(err_msg.contains("/u/1"));

        // Cookie secret scrubbing
        let parsed = parse_gemini_web_cookie_input("SAPISID=supersecret_sap; __Secure-1PSID=supersecret_psid").unwrap();
        let scrubbed = scrub_gemini_web_secrets("Failed with supersecret_sap and supersecret_psid", Some(&parsed));
        assert!(!scrubbed.contains("supersecret_sap"));
        assert!(!scrubbed.contains("supersecret_psid"));

        // Dynamic routing for brand-new live model names
        assert_eq!(resolve_gemini_web_model("gemini-3.8-flash"), (1, 4, "gemini-3.8-flash".into()));
        assert_eq!(resolve_gemini_web_model("gemini-4-argon"), (1, 4, "gemini-4-argon".into()));
        assert_eq!(resolve_gemini_web_model("gemini-4.0-pro@think=1"), (3, 1, "gemini-4.0-pro@think=1".into()));
    }

    #[test]
    fn dynamic_model_discovery_parsers_and_cfb2h_extraction_work_cleanly() {
        // 1. Live `cfb2h` build label preferred over legacy fallback
        let live_html = r#"
            <script>window.WIZ_global_data = {"SNlM0e":"AbCdEf:12345","cfb2h":"boq_gemini-web-uiserver_20261217.03_p0"};</script>
            <div>boq_assistant-bard-web-server_20250101.01_p0</div>
            <span>"gemini-3.8-flash" "gemini-3.6-flash" "gemini-3.1-pro" "gemini-3.5-flash-thinking"</span>
            <span>"gemini-2.5-flash-image" "gemini-2.5-tts" "gemini-3.0-panel" "gemini-3.0-bg" "gemini-3.0-text" "gemini-3.0-uiserver" "gemini-3.0-signed-out" "gemini-3.0-advanced" "gemini-3.0-lesson" "gemini-3.0-banner" "gemini-3.0-priority" "gemini-3.0-promo" "gemini-3.0-for-mac"</span>
        "#;
        let (bl, snlm0e) = extract_gemini_web_bootstrap_tokens(live_html);
        assert_eq!(bl, "boq_gemini-web-uiserver_20261217.03_p0");
        assert_eq!(snlm0e.as_deref(), Some("AbCdEf:12345"));

        let legacy_html = r#"boq_assistant-bard-web-server_20260716.08_p0"#;
        let (legacy_bl, legacy_sn) = extract_gemini_web_bootstrap_tokens(legacy_html);
        assert_eq!(legacy_bl, "boq_assistant-bard-web-server_20260716.08_p0");
        assert_eq!(legacy_sn, None);

        // 2. Gemini Web HTML model extractor filters UI/CSS/media tokens and sorts newest-first
        let web_models = extract_gemini_web_models_from_html(live_html);
        assert_eq!(
            web_models,
            vec![
                "gemini-3.8-flash",
                "gemini-3.6-flash",
                "gemini-3.5-flash-thinking",
                "gemini-3.1-pro",
                "gemini-auto",
            ]
        );

        // 3. `agy models` parser (`<id>\t<display_name>` with ANSI stripping)
        let agy_out = "\
MODEL\tDISPLAY NAME\n\
-----\t------------\n\
\x1b[32mgemini-2.5-pro\x1b[0m\tGemini 2.5 Pro\n\
claude-sonnet-4-20250514\tClaude Sonnet 4\n\
gemini-2.5-pro\tDuplicate ignored\n";
        assert_eq!(
            parse_agy_models_output(agy_out),
            vec!["gemini-2.5-pro", "claude-sonnet-4-20250514"]
        );

        // 4. OpenAI / Anthropic `data[*].id` & Ollama `/api/tags` `models[*].name`
        assert_eq!(
            parse_openai_like_models_json(&json!({
                "data": [{"id": "gpt-4.1-mini"}, {"id": "o4-mini"}, {"id": "gpt-4.1-mini"}]
            })),
            vec!["gpt-4.1-mini", "o4-mini"]
        );
        assert_eq!(
            parse_openai_like_models_json(&json!({
                "models": [{"name": "qwen2.5:7b"}, {"name": "llama3.2:latest"}]
            })),
            vec!["qwen2.5:7b", "llama3.2:latest"]
        );

        // 5. Google Gemini API `/models` filtering strictly to `generateContent`
        assert_eq!(
            parse_gemini_api_models_json(&json!({
                "models": [
                    { "name": "models/gemini-2.5-flash", "supportedGenerationMethods": ["generateContent", "countTokens"] },
                    { "name": "models/text-embedding-004", "supportedGenerationMethods": ["embedContent"] },
                    { "name": "models/gemini-2.5-pro", "supportedGenerationMethods": ["generateContent"] }
                ]
            })),
            vec!["gemini-2.5-flash", "gemini-2.5-pro"]
        );

        // 6. Cloudflare Workers AI `/ai/models/search` `result[*].name`
        assert_eq!(
            parse_cloudflare_models_json(&json!({
                "success": true,
                "result": [
                    { "name": "@cf/meta/llama-3.3-70b-instruct-fp8-fast" },
                    { "name": "@cf/qwen/qwen2.5-coder-32b-instruct" }
                ]
            })),
            vec![
                "@cf/meta/llama-3.3-70b-instruct-fp8-fast",
                "@cf/qwen/qwen2.5-coder-32b-instruct"
            ]
        );
    }
}
