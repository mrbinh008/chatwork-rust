//! 4-provider fallback translation engine (100% parity with `src/injected.js` lines 2744-2868).
//!
//! Provider chain:
//! 1. Google GTX API (`translate.googleapis.com/translate_a/single`)
//! 2. Google Client5 API (`clients5.google.com/translate_a/t`)
//! 3. Google Web API (`translate.googleapis.com/translate_a/t`)
//! 4. MyMemory API (`api.mymemory.translated.net/get`)
//!
//! Includes bounded in-memory caching, Vietnamese text detection skip,
//! detailed per-provider error reporting, and bounded-concurrency batch translation.

use crate::domain::i18n::Language;
use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;

pub const MAX_QUERY_CHARS: usize = 4_000;
pub const DEFAULT_CACHE_CAPACITY: usize = 2_048;
pub const DEFAULT_BATCH_CONCURRENCY: usize = 4;

/// Default provider endpoint URLs matching `src/injected.js`.
pub const GOOGLE_GTX_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";
pub const GOOGLE_CLIENT5_ENDPOINT: &str = "https://clients5.google.com/translate_a/t";
pub const GOOGLE_WEB_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/t";
pub const MYMEMORY_ENDPOINT: &str = "https://api.mymemory.translated.net/get";

/// Identifier for one of the 4 built-in fallback providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderKind {
    GoogleGtx,
    GoogleClient5,
    GoogleWeb,
    MyMemory,
}

impl ProviderKind {
    pub const ALL: [ProviderKind; 4] = [
        ProviderKind::GoogleGtx,
        ProviderKind::GoogleClient5,
        ProviderKind::GoogleWeb,
        ProviderKind::MyMemory,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::GoogleGtx => "google-gtx",
            Self::GoogleClient5 => "google-client5",
            Self::GoogleWeb => "google-web-api",
            Self::MyMemory => "mymemory",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::GoogleGtx => "Google GTX API",
            Self::GoogleClient5 => "Google Client5 API",
            Self::GoogleWeb => "Google Web API",
            Self::MyMemory => "MyMemory API",
        }
    }

    pub fn default_endpoint(self) -> &'static str {
        match self {
            Self::GoogleGtx => GOOGLE_GTX_ENDPOINT,
            Self::GoogleClient5 => GOOGLE_CLIENT5_ENDPOINT,
            Self::GoogleWeb => GOOGLE_WEB_ENDPOINT,
            Self::MyMemory => MYMEMORY_ENDPOINT,
        }
    }
}

/// Configurable provider endpoint entry (also enables offline unit testing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderEndpoint {
    pub kind: ProviderKind,
    pub base_url: String,
}

impl ProviderEndpoint {
    pub fn default_chain() -> Vec<Self> {
        ProviderKind::ALL
            .into_iter()
            .map(|kind| Self {
                kind,
                base_url: kind.default_endpoint().to_string(),
            })
            .collect()
    }
}

/// Successful translation result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslationResult {
    pub original: String,
    pub translated: String,
    pub detected_lang: String,
    pub provider: String,
    /// True when the input was already Vietnamese (or matched `target_lang`) and skipped.
    pub skipped_same_language: bool,
    /// True when served from the in-memory cache.
    pub from_cache: bool,
}

/// Single provider failure captured during fallback traversal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderError {
    pub provider_id: String,
    pub provider_name: String,
    pub message: String,
}

impl ProviderError {
    pub fn formatted_line(&self) -> String {
        format!("{}: {}", self.provider_name, self.message)
    }
}

/// Translation error returned when input is empty or all 4 providers fail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TranslationError {
    EmptyInput,
    AllProvidersFailed { errors: Vec<ProviderError> },
}

impl TranslationError {
    pub fn provider_errors(&self) -> &[ProviderError] {
        match self {
            Self::EmptyInput => &[],
            Self::AllProvidersFailed { errors } => errors,
        }
    }

    pub fn provider_error_lines(&self) -> Vec<String> {
        self.provider_errors()
            .iter()
            .map(ProviderError::formatted_line)
            .collect()
    }
}

impl std::fmt::Display for TranslationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "Không có nội dung để dịch."),
            Self::AllProvidersFailed { errors } => {
                writeln!(f, "Tất cả API dịch đều thất bại:")?;
                for (i, err) in errors.iter().enumerate() {
                    if i > 0 {
                        writeln!(f)?;
                    }
                    write!(f, "• {}", err.formatted_line())?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for TranslationError {}

#[derive(Debug, Default)]
struct TranslationCache {
    map: HashMap<(String, String), TranslationResult>,
    order: VecDeque<(String, String)>,
    capacity: usize,
}

impl TranslationCache {
    fn new(capacity: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    fn get(&self, target_lang: &str, text: &str) -> Option<TranslationResult> {
        let key = (target_lang.to_ascii_lowercase(), text.to_string());
        self.map.get(&key).cloned().map(|mut res| {
            res.from_cache = true;
            res
        })
    }

    fn insert(&mut self, target_lang: &str, text: &str, mut value: TranslationResult) {
        let key = (target_lang.to_ascii_lowercase(), text.to_string());
        value.from_cache = false;
        if !self.map.contains_key(&key) {
            while self.order.len() >= self.capacity {
                if let Some(evicted) = self.order.pop_front() {
                    self.map.remove(&evicted);
                }
            }
            self.order.push_back(key.clone());
        }
        self.map.insert(key, value);
    }

    fn invalidate(&mut self, target_lang: &str, text: &str) {
        let key = (target_lang.to_ascii_lowercase(), text.to_string());
        self.map.remove(&key);
        self.order.retain(|k| k != &key);
    }

    fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }

    fn len(&self) -> usize {
        self.map.len()
    }
}

#[derive(Debug)]
struct TranslatorInner {
    client: reqwest::Client,
    providers: Vec<ProviderEndpoint>,
    cache: RwLock<TranslationCache>,
}

/// Thread-safe, cheaply cloneable 4-provider translation engine with in-memory cache.
#[derive(Debug, Clone)]
pub struct Translator {
    inner: Arc<TranslatorInner>,
}

impl Default for Translator {
    fn default() -> Self {
        Self::new()
    }
}

impl Translator {
    /// Create a translator with default HTTP settings and the 4 production providers.
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .connect_timeout(Duration::from_secs(6))
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self::with_client_and_providers(
            client,
            ProviderEndpoint::default_chain(),
            DEFAULT_CACHE_CAPACITY,
        )
    }

    /// Create a translator with a custom `reqwest::Client`, provider chain, and cache capacity.
    pub fn with_client_and_providers(
        client: reqwest::Client,
        providers: Vec<ProviderEndpoint>,
        cache_capacity: usize,
    ) -> Self {
        Self {
            inner: Arc::new(TranslatorInner {
                client,
                providers,
                cache: RwLock::new(TranslationCache::new(cache_capacity)),
            }),
        }
    }

    /// Synchronously look up a cached translation (useful for instant UI rendering).
    pub fn get_cached(&self, text: &str, target_lang: &str) -> Option<TranslationResult> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return None;
        }
        let query = truncate_chars(trimmed, MAX_QUERY_CHARS);
        self.inner
            .cache
            .read()
            .ok()
            .and_then(|c| c.get(target_lang, query))
    }

    /// Remove a cached entry so a retry forces a fresh provider request.
    pub fn invalidate(&self, text: &str, target_lang: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let query = truncate_chars(trimmed, MAX_QUERY_CHARS);
        if let Ok(mut cache) = self.inner.cache.write() {
            cache.invalidate(target_lang, query);
        }
    }

    /// Clear all cached translations.
    pub fn clear_cache(&self) {
        if let Ok(mut cache) = self.inner.cache.write() {
            cache.clear();
        }
    }

    /// Number of entries currently stored in memory.
    pub fn cache_len(&self) -> usize {
        self.inner.cache.read().map(|c| c.len()).unwrap_or(0)
    }

    /// Translate `text` to `target_lang` (e.g. `"vi"`), checking the cache first and
    /// falling back sequentially across all 4 providers.
    pub async fn translate(
        &self,
        text: &str,
        target_lang: &str,
    ) -> Result<TranslationResult, TranslationError> {
        self.translate_with_options(text, target_lang, false).await
    }

    /// Translate `text` to Vietnamese (`"vi"`).
    ///
    /// When `skip_if_vietnamese` is `true` (used by full-page timeline translation),
    /// text detected locally as Vietnamese is returned immediately with
    /// `skipped_same_language = true` without making a network request.
    pub async fn translate_to_vi(
        &self,
        text: &str,
        skip_if_vietnamese: bool,
    ) -> Result<TranslationResult, TranslationError> {
        self.translate_with_options(text, "vi", skip_if_vietnamese)
            .await
    }

    /// Translate `text` to `target_lang` with optional local Vietnamese skip.
    pub async fn translate_with_options(
        &self,
        text: &str,
        target_lang: &str,
        skip_if_vietnamese: bool,
    ) -> Result<TranslationResult, TranslationError> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(TranslationError::EmptyInput);
        }
        let query = truncate_chars(trimmed, MAX_QUERY_CHARS);
        let target = if target_lang.trim().is_empty() {
            "vi"
        } else {
            target_lang.trim()
        };

        if skip_if_vietnamese && target.eq_ignore_ascii_case("vi") && is_likely_vietnamese(query) {
            return Ok(TranslationResult {
                original: trimmed.to_string(),
                translated: trimmed.to_string(),
                detected_lang: "vi".to_string(),
                provider: "local-skip".to_string(),
                skipped_same_language: true,
                from_cache: false,
            });
        }

        if let Some(cached) = self.get_cached(query, target) {
            return Ok(cached);
        }

        let mut provider_errors = Vec::with_capacity(self.inner.providers.len());

        for endpoint in &self.inner.providers {
            match self.call_provider(endpoint, query, target).await {
                Ok((translated, detected)) => {
                    let same_lang = detected.eq_ignore_ascii_case(target);
                    let result = TranslationResult {
                        original: trimmed.to_string(),
                        translated,
                        detected_lang: detected,
                        provider: endpoint.kind.name().to_string(),
                        skipped_same_language: same_lang,
                        from_cache: false,
                    };
                    if let Ok(mut cache) = self.inner.cache.write() {
                        cache.insert(target, query, result.clone());
                    }
                    return Ok(result);
                }
                Err(msg) => {
                    provider_errors.push(ProviderError {
                        provider_id: endpoint.kind.id().to_string(),
                        provider_name: endpoint.kind.name().to_string(),
                        message: msg,
                    });
                }
            }
        }

        Err(TranslationError::AllProvidersFailed {
            errors: provider_errors,
        })
    }

    /// Translate multiple `(id, text)` items to Vietnamese concurrently (up to `concurrency`,
    /// defaulting to 4 like `src/injected.js`), skipping Vietnamese messages automatically.
    pub async fn translate_batch_to_vi(
        &self,
        items: Vec<(String, String)>,
        concurrency: usize,
    ) -> Vec<(String, Result<TranslationResult, TranslationError>)> {
        let limit = concurrency.max(1);
        let this = self.clone();
        stream::iter(items)
            .map(move |(id, text)| {
                let translator = this.clone();
                async move {
                    let res = translator.translate_to_vi(&text, true).await;
                    (id, res)
                }
            })
            .buffer_unordered(limit)
            .collect()
            .await
    }

    async fn call_provider(
        &self,
        endpoint: &ProviderEndpoint,
        query: &str,
        target_lang: &str,
    ) -> Result<(String, String), String> {
        let url = build_provider_url(endpoint, query, target_lang)?;
        let resp = self
            .inner
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("Lỗi mạng: {e}"))?;

        let status = resp.status();
        if !status.is_success() {
            let reason = status.canonical_reason().unwrap_or("Lỗi mạng");
            return Err(format!("HTTP {} ({reason})", status.as_u16()));
        }

        let data: Value = resp
            .json()
            .await
            .map_err(|_| "Dữ liệu dịch không hợp lệ".to_string())?;

        match endpoint.kind {
            ProviderKind::GoogleGtx => parse_google_gtx_json(&data),
            ProviderKind::GoogleClient5 | ProviderKind::GoogleWeb => parse_google_t_json(&data),
            ProviderKind::MyMemory => parse_mymemory_json(&data),
        }
    }
}

fn build_provider_url(
    endpoint: &ProviderEndpoint,
    query: &str,
    target_lang: &str,
) -> Result<reqwest::Url, String> {
    match endpoint.kind {
        ProviderKind::GoogleGtx => reqwest::Url::parse_with_params(
            &endpoint.base_url,
            &[
                ("client", "gtx"),
                ("sl", "auto"),
                ("tl", target_lang),
                ("dt", "t"),
                ("q", query),
            ],
        ),
        ProviderKind::GoogleClient5 | ProviderKind::GoogleWeb => reqwest::Url::parse_with_params(
            &endpoint.base_url,
            &[
                ("client", "dict-chrome-ex"),
                ("sl", "auto"),
                ("tl", target_lang),
                ("q", query),
            ],
        ),
        ProviderKind::MyMemory => {
            let langpair = format!("autodetect|{target_lang}");
            reqwest::Url::parse_with_params(
                &endpoint.base_url,
                &[("q", query), ("langpair", langpair.as_str())],
            )
        }
    }
    .map_err(|e| format!("URL không hợp lệ: {e}"))
}

/// Parse Google GTX JSON (`translate_a/single`) matching `src/injected.js` lines 2772-2777.
pub fn parse_google_gtx_json(data: &Value) -> Result<(String, String), String> {
    let segments = data
        .get(0)
        .and_then(Value::as_array)
        .ok_or_else(|| "Dữ liệu dịch không hợp lệ".to_string())?;

    let mut translated = String::new();
    for seg in segments {
        if let Some(piece) = seg.get(0).and_then(Value::as_str) {
            translated.push_str(piece);
        }
    }
    if translated.is_empty() {
        return Err("Kết quả dịch trống".to_string());
    }
    let detected = data
        .get(2)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("auto")
        .to_string();
    Ok((translated, detected))
}

/// Parse Google Client5 / Web JSON (`translate_a/t`) matching `src/injected.js` lines 2788-2819.
pub fn parse_google_t_json(data: &Value) -> Result<(String, String), String> {
    let arr = data
        .as_array()
        .ok_or_else(|| "Dữ liệu dịch không hợp lệ".to_string())?;

    let mut translated = String::new();
    let mut detected = "auto".to_string();

    if let Some(first) = arr.first() {
        if let Some(first_arr) = first.as_array() {
            for item in arr {
                if let Some(inner) = item.as_array() {
                    if let Some(s) = inner.first().and_then(Value::as_str) {
                        translated.push_str(s);
                    }
                } else if let Some(s) = item.as_str() {
                    translated.push_str(s);
                }
            }
            if let Some(lang) = first_arr
                .get(1)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                detected = lang.to_string();
            }
        } else if first.is_string() {
            for item in arr {
                if let Some(s) = item.as_str() {
                    translated.push_str(s);
                }
            }
        }
    }

    if translated.is_empty() {
        return Err("Kết quả dịch trống".to_string());
    }
    Ok((translated, detected))
}

/// Parse MyMemory API JSON matching `src/injected.js` lines 2829-2836.
pub fn parse_mymemory_json(data: &Value) -> Result<(String, String), String> {
    let status_ok = match data.get("responseStatus") {
        Some(Value::Number(n)) => n.as_u64() == Some(200),
        Some(Value::String(s)) => s.trim() == "200",
        _ => false,
    };
    if !status_ok {
        let detail = data
            .get("responseDetails")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| {
                let code = data
                    .get("responseStatus")
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "unknown".to_string());
                format!("Lỗi phản hồi {code}")
            });
        return Err(detail);
    }

    let raw = data
        .get("responseData")
        .and_then(|rd| rd.get("translatedText"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Kết quả dịch trống".to_string())?;

    let decoded = decode_html_entities(raw);
    if decoded.is_empty() {
        return Err("Kết quả dịch trống".to_string());
    }
    Ok((decoded, "auto".to_string()))
}

/// Decode common HTML entities returned by MyMemory (1:1 parity with `src/injected.js` lines 2754-2762,
/// plus hex numeric references `&#x...;`).
pub fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp..];
        if let Some(semi) = after.find(';') {
            let entity = &after[1..semi];
            let decoded_char = if let Some(num) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                u32::from_str_radix(num, 16).ok().and_then(char::from_u32)
            } else if let Some(num) = entity.strip_prefix('#') {
                num.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                match entity {
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "amp" => Some('&'),
                    "nbsp" => Some(' '),
                    _ => None,
                }
            };

            if let Some(ch) = decoded_char {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &rest[amp + 1..];
    }

    out.push_str(rest);
    out
}

/// Heuristic detector for Vietnamese text so full-page translation skips already-Vietnamese
/// messages without wasting API quota.
///
/// Returns `false` whenever Japanese/Chinese/Korean scripts appear (so mixed messages like
/// `"Anh kiểm tra giúp phần 仕様書 nhé"` still get translated).
pub fn is_likely_vietnamese(text: &str) -> bool {
    let nfc: String = text.nfc().collect();
    let mut has_cjk_or_kana = false;
    let mut unique_vi_count = 0usize;
    let mut latin_letters = 0usize;

    for ch in nfc.chars() {
        if is_cjk_or_kana_or_hangul(ch) {
            has_cjk_or_kana = true;
            break;
        }
        if ch.is_alphabetic() {
            latin_letters += 1;
            if is_uniquely_vietnamese_char(ch) {
                unique_vi_count += 1;
            }
        }
    }

    if has_cjk_or_kana || latin_letters == 0 {
        return false;
    }

    unique_vi_count >= 1
}

fn is_cjk_or_kana_or_hangul(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3040..=0x309F // Hiragana
            | 0x30A0..=0x30FF // Katakana
            | 0x31F0..=0x31FF // Katakana Phonetic Extensions
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0x3400..=0x4DBF // CJK Extension A
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xFF66..=0xFF9F // Halfwidth Katakana
    )
}

/// Characters distinctive to the Vietnamese alphabet (đ, ă, ơ, ư, and vowels with
/// hook-above / dot-below / stacked tone marks).
fn is_uniquely_vietnamese_char(ch: char) -> bool {
    matches!(
        ch,
        'ă' | 'Ă'
            | 'đ'
            | 'Đ'
            | 'ơ'
            | 'Ơ'
            | 'ư'
            | 'Ư'
            | 'ạ'
            | 'Ạ'
            | 'ả'
            | 'Ả'
            | 'ấ'
            | 'Ấ'
            | 'ầ'
            | 'Ầ'
            | 'ẩ'
            | 'Ẩ'
            | 'ẫ'
            | 'Ẫ'
            | 'ậ'
            | 'Ậ'
            | 'ắ'
            | 'Ắ'
            | 'ằ'
            | 'Ằ'
            | 'ẳ'
            | 'Ẳ'
            | 'ẵ'
            | 'Ẵ'
            | 'ặ'
            | 'Ặ'
            | 'ẹ'
            | 'Ẹ'
            | 'ẻ'
            | 'Ẻ'
            | 'ẽ'
            | 'Ẽ'
            | 'ế'
            | 'Ế'
            | 'ề'
            | 'Ề'
            | 'ể'
            | 'Ể'
            | 'ễ'
            | 'Ễ'
            | 'ệ'
            | 'Ệ'
            | 'ỉ'
            | 'Ỉ'
            | 'ị'
            | 'Ị'
            | 'ọ'
            | 'Ọ'
            | 'ỏ'
            | 'Ỏ'
            | 'ố'
            | 'Ố'
            | 'ồ'
            | 'Ồ'
            | 'ổ'
            | 'Ổ'
            | 'ỗ'
            | 'Ỗ'
            | 'ộ'
            | 'Ộ'
            | 'ớ'
            | 'Ớ'
            | 'ờ'
            | 'Ờ'
            | 'ở'
            | 'Ở'
            | 'ỡ'
            | 'Ỡ'
            | 'ợ'
            | 'Ợ'
            | 'ụ'
            | 'Ụ'
            | 'ủ'
            | 'Ủ'
            | 'ứ'
            | 'Ứ'
            | 'ừ'
            | 'Ừ'
            | 'ử'
            | 'Ử'
            | 'ữ'
            | 'Ữ'
            | 'ự'
            | 'Ự'
            | 'ỳ'
            | 'Ỳ'
            | 'ỵ'
            | 'Ỵ'
            | 'ỷ'
            | 'Ỷ'
            | 'ỹ'
            | 'Ỹ'
    )
}

/// Human-readable display label for a detected source language code
/// (1:1 parity with `langNames` in `src/injected.js` lines 2979 & 3289, localized to Vi/En/Ja).
pub fn detected_language_label(code: &str, ui_lang: Language) -> String {
    let norm = code.trim().to_ascii_lowercase();
    let base = norm.split('-').next().unwrap_or(norm.as_str());
    match ui_lang {
        Language::Vi => match base {
            "ja" => "Tiếng Nhật".into(),
            "en" => "Tiếng Anh".into(),
            "zh" => "Tiếng Trung".into(),
            "ko" => "Tiếng Hàn".into(),
            "fr" => "Tiếng Pháp".into(),
            "de" => "Tiếng Đức".into(),
            "ru" => "Tiếng Nga".into(),
            "es" => "Tiếng Tây Ban Nha".into(),
            "th" => "Tiếng Thái".into(),
            "vi" => "Tiếng Việt".into(),
            "" | "auto" => "Tự động".into(),
            _ => code.to_uppercase(),
        },
        Language::En => match base {
            "ja" => "Japanese".into(),
            "en" => "English".into(),
            "zh" => "Chinese".into(),
            "ko" => "Korean".into(),
            "fr" => "French".into(),
            "de" => "German".into(),
            "ru" => "Russian".into(),
            "es" => "Spanish".into(),
            "th" => "Thai".into(),
            "vi" => "Vietnamese".into(),
            "" | "auto" => "Auto".into(),
            _ => code.to_uppercase(),
        },
        Language::Ja => match base {
            "ja" => "日本語".into(),
            "en" => "英語".into(),
            "zh" => "中国語".into(),
            "ko" => "韓国語".into(),
            "fr" => "フランス語".into(),
            "de" => "ドイツ語".into(),
            "ru" => "ロシア語".into(),
            "es" => "スペイン語".into(),
            "th" => "タイ語".into(),
            "vi" => "ベトナム語".into(),
            "" | "auto" => "自動検出".into(),
            _ => code.to_uppercase(),
        },
    }
}

fn truncate_chars(input: &str, max_chars: usize) -> &str {
    match input.char_indices().nth(max_chars) {
        Some((idx, _)) => &input[..idx],
        None => input,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_http_server(
        responses: Vec<(u16, String)>,
    ) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();

        let handle = tokio::spawn(async move {
            let mut idx = 0usize;
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                hits_clone.fetch_add(1, Ordering::SeqCst);
                let (code, body) = responses
                    .get(idx)
                    .or_else(|| responses.last())
                    .cloned()
                    .unwrap_or((500, "{}".to_string()));
                idx += 1;
                let reason = match code {
                    200 => "OK",
                    429 => "Too Many Requests",
                    _ => "Internal Server Error",
                };
                let resp = format!(
                    "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });

        (format!("http://{addr}"), hits, handle)
    }

    #[test]
    fn parses_all_four_provider_payload_formats() {
        // 1. Google GTX
        let gtx: Value = serde_json::json!([
            [["Xin chào ", "Hello ", null, null, 1], ["thế giới", "world", null, null, 1]],
            null,
            "en"
        ]);
        let (tr, lang) = parse_google_gtx_json(&gtx).unwrap();
        assert_eq!(tr, "Xin chào thế giới");
        assert_eq!(lang, "en");

        // 2. Google Client5 / Web nested array form
        let c5: Value = serde_json::json!([["Chào buổi sáng", "ja"]]);
        let (tr, lang) = parse_google_t_json(&c5).unwrap();
        assert_eq!(tr, "Chào buổi sáng");
        assert_eq!(lang, "ja");

        // 3. Google Client5 / Web string array form
        let web: Value = serde_json::json!(["Xin chào", " mọi người"]);
        let (tr, lang) = parse_google_t_json(&web).unwrap();
        assert_eq!(tr, "Xin chào mọi người");
        assert_eq!(lang, "auto");

        // 4. MyMemory with HTML entities
        let mm: Value = serde_json::json!({
            "responseStatus": 200,
            "responseData": {
                "translatedText": "Kiểm tra &quot;A &amp; B&quot; &#39;ok&#39; &#65;"
            }
        });
        let (tr, lang) = parse_mymemory_json(&mm).unwrap();
        assert_eq!(tr, "Kiểm tra \"A & B\" 'ok' A");
        assert_eq!(lang, "auto");
    }

    #[test]
    fn detects_vietnamese_and_does_not_skip_cjk_or_english() {
        assert!(is_likely_vietnamese("Xin chào mọi người, hôm nay họp nhé"));
        assert!(is_likely_vietnamese("Đang kiểm tra bản dựng mới"));
        assert!(is_likely_vietnamese("Cảm ơn anh nhiều"));
        // Decomposed NFD Vietnamese should still be detected
        let nfd: String = "Tiếng Việt".nfd().collect();
        assert!(is_likely_vietnamese(&nfd));

        assert!(!is_likely_vietnamese("Hello everyone, let's review the PR"));
        assert!(!is_likely_vietnamese("お疲れ様です。確認お願いします。"));
        assert!(!is_likely_vietnamese("Bonjour, comment ça va?"));
        // Mixed Vietnamese + Japanese must NOT skip so Japanese part gets translated
        assert!(!is_likely_vietnamese("Anh xem giúp tài liệu 仕様書 nhé"));
    }

    #[tokio::test]
    async fn falls_back_across_providers_and_caches_result() {
        let (base1, hits1, h1) = spawn_mock_http_server(vec![(429, "{}".into())]).await;
        let (base2, hits2, h2) = spawn_mock_http_server(vec![(200, "{}".into())]).await; // invalid shape
        let (base3, hits3, h3) = spawn_mock_http_server(vec![(
            200,
            r#"[["Chào bạn","ja"]]"#.into(),
        )])
        .await;
        let (base4, hits4, h4) = spawn_mock_http_server(vec![(200, "{}".into())]).await;

        let providers = vec![
            ProviderEndpoint {
                kind: ProviderKind::GoogleGtx,
                base_url: format!("{base1}/gtx"),
            },
            ProviderEndpoint {
                kind: ProviderKind::GoogleClient5,
                base_url: format!("{base2}/c5"),
            },
            ProviderEndpoint {
                kind: ProviderKind::GoogleWeb,
                base_url: format!("{base3}/web"),
            },
            ProviderEndpoint {
                kind: ProviderKind::MyMemory,
                base_url: format!("{base4}/mm"),
            },
        ];

        let translator = Translator::with_client_and_providers(reqwest::Client::new(), providers, 32);

        let res = translator.translate_to_vi("こんにちは", true).await.unwrap();
        assert_eq!(res.translated, "Chào bạn");
        assert_eq!(res.detected_lang, "ja");
        assert_eq!(res.provider, "Google Web API");
        assert!(!res.from_cache);
        assert_eq!(hits1.load(Ordering::SeqCst), 1);
        assert_eq!(hits2.load(Ordering::SeqCst), 1);
        assert_eq!(hits3.load(Ordering::SeqCst), 1);
        assert_eq!(hits4.load(Ordering::SeqCst), 0);

        // Second call must hit in-memory cache without touching network
        let cached = translator.translate_to_vi("こんにちは", true).await.unwrap();
        assert!(cached.from_cache);
        assert_eq!(cached.translated, "Chào bạn");
        assert_eq!(hits3.load(Ordering::SeqCst), 1);

        // Vietnamese text skips network completely when skip_if_vietnamese = true
        let skipped = translator
            .translate_to_vi("Đã cập nhật xong rồi nhé", true)
            .await
            .unwrap();
        assert!(skipped.skipped_same_language);
        assert_eq!(skipped.detected_lang, "vi");
        assert_eq!(hits1.load(Ordering::SeqCst), 1);

        h1.abort();
        h2.abort();
        h3.abort();
        h4.abort();
    }

    #[tokio::test]
    async fn collects_detailed_errors_when_all_four_providers_fail() {
        let (base1, _, h1) = spawn_mock_http_server(vec![(503, "{}".into())]).await;
        let (base2, _, h2) = spawn_mock_http_server(vec![(429, "{}".into())]).await;
        let (base3, _, h3) = spawn_mock_http_server(vec![(200, "[]".into())]).await;
        let (base4, _, h4) = spawn_mock_http_server(vec![(
            200,
            r#"{"responseStatus":403,"responseDetails":"Quota exceeded"}"#.into(),
        )])
        .await;

        let providers = vec![
            ProviderEndpoint {
                kind: ProviderKind::GoogleGtx,
                base_url: format!("{base1}/gtx"),
            },
            ProviderEndpoint {
                kind: ProviderKind::GoogleClient5,
                base_url: format!("{base2}/c5"),
            },
            ProviderEndpoint {
                kind: ProviderKind::GoogleWeb,
                base_url: format!("{base3}/web"),
            },
            ProviderEndpoint {
                kind: ProviderKind::MyMemory,
                base_url: format!("{base4}/mm"),
            },
        ];

        let translator = Translator::with_client_and_providers(reqwest::Client::new(), providers, 16);
        let err = translator.translate("Hello world", "vi").await.unwrap_err();
        let errors = err.provider_errors();
        assert_eq!(errors.len(), 4);
        assert_eq!(errors[0].provider_name, "Google GTX API");
        assert!(errors[0].message.contains("503"));
        assert_eq!(errors[1].provider_name, "Google Client5 API");
        assert!(errors[1].message.contains("429"));
        assert_eq!(errors[2].provider_name, "Google Web API");
        assert_eq!(errors[3].provider_name, "MyMemory API");
        assert!(errors[3].message.contains("Quota exceeded"));
        assert!(err.to_string().contains("Tất cả API dịch đều thất bại"));

        h1.abort();
        h2.abort();
        h3.abort();
        h4.abort();
    }
}
