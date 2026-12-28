//! Chatwork Internal Web Protocol HTTP client (`reqwest` + `rustls` + cookie jar).
//!
//! Manages cookie seeding from encrypted `SessionBundle`, browser-compatible headers,
//! automatic `_t` CSRF access token refresh from the Chatwork base HTML page,
//! session expiration detection, and retry-once recovery on stale tokens.

pub mod ai;
pub mod ai_search;
pub mod categories;
pub mod files;
pub mod gateway;
pub mod mcp_server;
pub mod models;
pub(crate) mod openapi;
pub mod profile;
pub mod rooms;
pub mod search;
pub mod sync;
pub mod tasks;

use crate::app::USER_AGENT;
use crate::session::{normalize_base_url, normalize_gateway_language, SessionBundle, StoredCookie};
use regex::Regex;
use reqwest::cookie::{CookieStore, Jar};
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, ORIGIN, REFERER};
use serde_json::{Map, Value};
use std::fmt;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;
use tracing::{debug, info, warn};

/// Chatwork internal web gateway protocol version (`_v`).
pub const PROTOCOL_VERSION: &str = "1.80a";
/// Chatwork internal app version (`_av`).
pub const APP_PROTOCOL_VERSION: &str = "5";

/// Errors returned by `ChatworkClient` and gateway endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// Cookies are expired or server redirected to `/login.php`. UI must prompt `--auth-login`.
    SessionExpired(String),
    /// `_t` CSRF access token was rejected even after refresh attempt.
    TokenInvalid(String),
    /// Non-success HTTP status code.
    HttpStatus { status: u16, body: String },
    /// Transport / TLS / timeout error.
    Network(String),
    /// HTTP 429 Too Many Requests.
    RateLimited { retry_after_secs: u64 },
    /// Response JSON was malformed or did not match expected structure.
    Parse(String),
    /// Gateway JSON returned `status.success == false`.
    GatewayError { code: String, message: String },
    /// File exceeded configured safety size guard.
    FileTooLarge { size: u64, limit: u64 },
    /// Caller supplied invalid parameters.
    InvalidInput(String),
    /// Local filesystem I/O error (e.g. during upload or download streaming).
    Io(String),
}

impl ApiError {
    pub fn is_session_expired(&self) -> bool {
        matches!(self, Self::SessionExpired(_))
    }

    #[allow(dead_code)]
    pub fn is_token_invalid(&self) -> bool {
        matches!(self, Self::TokenInvalid(_))
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SessionExpired(msg) => write!(f, "Phiên đăng nhập đã hết hạn: {msg}"),
            Self::TokenInvalid(msg) => write!(f, "Token xác thực không hợp lệ: {msg}"),
            Self::HttpStatus { status, body } => {
                if body.is_empty() {
                    write!(f, "Lỗi HTTP {status}")
                } else {
                    write!(f, "Lỗi HTTP {status}: {body}")
                }
            }
            Self::Network(msg) => write!(f, "Lỗi kết nối mạng: {msg}"),
            Self::RateLimited { retry_after_secs } => {
                write!(f, "Quá giới hạn yêu cầu, thử lại sau {retry_after_secs}s")
            }
            Self::Parse(msg) => write!(f, "Lỗi phân tích dữ liệu từ Chatwork: {msg}"),
            Self::GatewayError { code, message } => {
                if code.is_empty() {
                    write!(f, "Lỗi Chatwork: {message}")
                } else {
                    write!(f, "Lỗi Chatwork ({code}): {message}")
                }
            }
            Self::FileTooLarge { size, limit } => {
                write!(f, "File quá lớn ({size} bytes vượt giới hạn {limit} bytes)")
            }
            Self::InvalidInput(msg) => write!(f, "Tham số không hợp lệ: {msg}"),
            Self::Io(msg) => write!(f, "Lỗi đọc/ghi file: {msg}"),
        }
    }
}

impl std::error::Error for ApiError {}

impl From<reqwest::Error> for ApiError {
    fn from(err: reqwest::Error) -> Self {
        Self::Network(err.to_string())
    }
}

impl From<std::io::Error> for ApiError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

struct ClientInner {
    http: reqwest::Client,
    jar: Arc<Jar>,
    base_url: String,
    my_id: u64,
    language: RwLock<String>,
    access_token: RwLock<String>,
    cookies_snapshot: RwLock<Vec<StoredCookie>>,
    refresh_lock: tokio::sync::Mutex<()>,
}

/// Async Chatwork Internal Web Protocol client (cheaply cloneable via `Arc`).
#[derive(Clone)]
pub struct ChatworkClient {
    inner: Arc<ClientInner>,
}

impl fmt::Debug for ChatworkClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChatworkClient")
            .field("base_url", &self.inner.base_url)
            .field("my_id", &self.inner.my_id)
            .field("language", &self.language())
            .finish_non_exhaustive()
    }
}

impl ChatworkClient {
    /// Construct a `ChatworkClient` seeded with all cookies and token from a `SessionBundle`.
    pub fn from_session(bundle: &SessionBundle) -> Result<Self, ApiError> {
        let base_url = normalize_base_url(&bundle.base_url);
        let parsed_base = url::Url::parse(&base_url)
            .map_err(|e| ApiError::InvalidInput(format!("invalid base_url '{base_url}': {e}")))?;

        let jar = Arc::new(Jar::default());
        let base_host = parsed_base
            .host_str()
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let mut seeded_names: Vec<String> = Vec::new();
        for cookie in &bundle.cookies {
            let cname = cookie.name.trim();
            if cname.is_empty() {
                continue;
            }
            let target = cookie.target_url(&base_url);
            jar.add_cookie_str(&cookie.to_set_cookie_header(), &target);
            // Also seed under the primary origin if host-scoped or matching base_host.
            let matches_base = match cookie.domain.as_deref().map(str::trim) {
                None | Some("") => true,
                Some(dom) => {
                    let clean = dom.trim_start_matches('.').to_ascii_lowercase();
                    !base_host.is_empty()
                        && (base_host == clean || base_host.ends_with(&format!(".{clean}")))
                }
            };
            if matches_base {
                let present = jar
                    .cookies(&parsed_base)
                    .and_then(|hv| hv.to_str().ok().map(|s| s.contains(&format!("{cname}="))))
                    .unwrap_or(false);
                if !present {
                    // Fallback: seed as host-only cookie on base_url if strict Domain/Path
                    // rules dropped a cookie returned by WebView2/WKWebView.
                    jar.add_cookie_str(&cookie.to_host_only_cookie_header(), &parsed_base);
                }
            }
            seeded_names.push(cname.to_string());
        }
        info!(
            "ChatworkClient initialized for {} (my_id={}, cookies={} [{}])",
            base_url,
            bundle.my_id,
            seeded_names.len(),
            seeded_names.join(", ")
        );

        let mut default_headers = HeaderMap::new();
        if let Ok(origin) = HeaderValue::from_str(&base_url) {
            default_headers.insert(ORIGIN, origin);
        }
        if let Ok(referer) = HeaderValue::from_str(&format!("{base_url}/")) {
            default_headers.insert(REFERER, referer);
        }
        default_headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/json, text/javascript, */*; q=0.01"),
        );
        default_headers.insert(
            "X-Requested-With",
            HeaderValue::from_static("XMLHttpRequest"),
        );

        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .cookie_provider(jar.clone())
            .default_headers(default_headers)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(45))
            .build()
            .map_err(|e| ApiError::Network(format!("failed to build HTTP client: {e}")))?;

        let lang = normalize_gateway_language(&bundle.language).to_string();

        Ok(Self {
            inner: Arc::new(ClientInner {
                http,
                jar,
                base_url,
                my_id: bundle.my_id,
                language: RwLock::new(lang),
                access_token: RwLock::new(bundle.access_token.clone()),
                cookies_snapshot: RwLock::new(bundle.cookies.clone()),
                refresh_lock: tokio::sync::Mutex::new(()),
            }),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.inner.base_url
    }

    pub fn my_id(&self) -> u64 {
        self.inner.my_id
    }

    pub fn language(&self) -> String {
        self.inner
            .language
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "en".to_string())
    }

    /// Language code strictly normalized for Chatwork's PHP gateway (`ja`, `zh-tw`, or `en`).
    pub fn gateway_language(&self) -> &'static str {
        let current = self.language();
        normalize_gateway_language(&current)
    }

    #[allow(dead_code)]
    pub fn set_language(&self, lang: impl Into<String>) {
        let normalized = normalize_gateway_language(&lang.into()).to_string();
        if let Ok(mut guard) = self.inner.language.write() {
            *guard = normalized;
        }
    }

    pub fn access_token(&self) -> String {
        self.inner
            .access_token
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_access_token(&self, token: impl Into<String>) {
        if let Ok(mut guard) = self.inner.access_token.write() {
            *guard = token.into();
        }
    }

    pub fn http_client(&self) -> &reqwest::Client {
        &self.inner.http
    }

    /// Build a `Cookie` header string for an arbitrary Chatwork URL (e.g. WebSocket handshake).
    pub fn cookie_header_for(&self, url: &url::Url) -> Option<String> {
        self.inner
            .jar
            .cookies(url)
            .and_then(|hv| hv.to_str().ok().map(str::to_string))
    }

    /// Snapshot the current session bundle (with any refreshed `_t` access token).
    pub fn export_session(&self) -> SessionBundle {
        let cookies = self
            .inner
            .cookies_snapshot
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        SessionBundle::new(
            self.inner.base_url.clone(),
            self.inner.my_id,
            self.access_token(),
            self.language(),
            cookies,
        )
    }

    /// Build a gateway URL. Accepts either `"load_chat.php"` (mapped to `/gateway/load_chat.php`)
    /// or an absolute path like `"/gateway.php"` or `"/gateway/init_load.php"`.
    pub fn gateway_url(
        &self,
        endpoint: &str,
        extra_query: &[(&str, String)],
    ) -> Result<url::Url, ApiError> {
        let path = if endpoint.starts_with('/') {
            endpoint.to_string()
        } else {
            format!("/gateway/{endpoint}")
        };
        let full = format!("{}{}", self.inner.base_url, path);
        let mut url = url::Url::parse(&full)
            .map_err(|e| ApiError::InvalidInput(format!("invalid gateway URL '{full}': {e}")))?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("myid", &self.inner.my_id.to_string());
            pairs.append_pair("_v", PROTOCOL_VERSION);
            pairs.append_pair("_av", APP_PROTOCOL_VERSION);
            pairs.append_pair("ln", self.gateway_language());
            for (k, v) in extra_query {
                pairs.append_pair(k, v);
            }
        }
        Ok(url)
    }

    /// Build a minimal gateway URL carrying only `myid` + `extra_query` (matching `src/files.js`).
    pub fn minimal_gateway_url(
        &self,
        endpoint: &str,
        extra_query: &[(&str, String)],
    ) -> Result<url::Url, ApiError> {
        let path = if endpoint.starts_with('/') {
            endpoint.to_string()
        } else {
            format!("/gateway/{endpoint}")
        };
        let full = format!("{}{}", self.inner.base_url, path);
        let mut url = url::Url::parse(&full)
            .map_err(|e| ApiError::InvalidInput(format!("invalid gateway URL '{full}': {e}")))?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("myid", &self.inner.my_id.to_string());
            for (k, v) in extra_query {
                pairs.append_pair(k, v);
            }
        }
        Ok(url)
    }

    /// Fetch the Chatwork home HTML and extract a fresh `_t` CSRF access token.
    /// Returns `ApiError::SessionExpired` if redirected to login or if token cannot be found.
    pub async fn refresh_access_token(&self) -> Result<String, ApiError> {
        let _guard = self.inner.refresh_lock.lock().await;
        let home_url = format!("{}/", self.inner.base_url);
        debug!("Refreshing Chatwork access token from {}", home_url);

        let resp = self
            .inner
            .http
            .get(&home_url)
            .header(
                ACCEPT,
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            )
            .send()
            .await?;

        self.check_http_status(&resp)?;
        let html = resp.text().await?;

        if html_looks_like_login_page(&html) {
            return Err(ApiError::SessionExpired(
                "Chatwork returned login page while refreshing token".into(),
            ));
        }

        let Some(new_token) = extract_token_from_html(&html) else {
            return Err(ApiError::SessionExpired(
                "could not locate ACCESS_TOKEN in Chatwork home HTML".into(),
            ));
        };

        self.set_access_token(new_token.clone());
        // Best-effort persist updated token back to encrypted session file.
        let updated = self.export_session();
        if let Err(err) = crate::session::save_session(&updated) {
            warn!("Could not persist refreshed access token: {}", err);
        } else {
            info!("Refreshed Chatwork _t access token successfully");
        }
        Ok(new_token)
    }

    /// Inspect HTTP response status and final redirect URL for session expiry / rate limits.
    pub fn check_http_status(&self, resp: &reqwest::Response) -> Result<(), ApiError> {
        let status = resp.status();
        let final_url = resp.url();
        let path_lower = final_url.path().to_ascii_lowercase();
        let host_lower = final_url
            .host_str()
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();

        if path_lower.contains("/login.php")
            || path_lower.contains("/logout.php")
            || path_lower.starts_with("/login")
            || host_lower.starts_with("accounts.")
            || host_lower.contains("auth0.com")
        {
            return Err(ApiError::SessionExpired(format!(
                "redirected to login URL: {}",
                final_url.as_str()
            )));
        }

        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(ApiError::SessionExpired(format!("HTTP {}", status.as_u16())));
        }

        if status.as_u16() == 429 {
            let retry_after_secs = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(5);
            return Err(ApiError::RateLimited { retry_after_secs });
        }

        if !status.is_success() {
            return Err(ApiError::HttpStatus {
                status: status.as_u16(),
                body: String::new(),
            });
        }
        Ok(())
    }

    /// POST to a Chatwork `/gateway/<endpoint>` endpoint with JSON-encoded `pdata` form field.
    /// Automatically injects `_t`, `_v`, `_av`, `ln` and transparently refreshes `_t` once if stale.
    pub async fn post_gateway(
        &self,
        endpoint: &str,
        extra_query: &[(&str, String)],
        pdata: Value,
    ) -> Result<Value, ApiError> {
        self.post_gateway_with_headers(endpoint, extra_query, pdata, &[])
            .await
    }

    /// POST to a Chatwork `/gateway/<endpoint>` endpoint with JSON-encoded `pdata` and extra
    /// per-request HTTP headers (e.g. `x-cw-task-edit-multi-enabled: true`), retrying once on stale `_t`.
    pub async fn post_gateway_with_headers(
        &self,
        endpoint: &str,
        extra_query: &[(&str, String)],
        pdata: Value,
        extra_headers: &[(&str, &str)],
    ) -> Result<Value, ApiError> {
        match self
            .post_gateway_once_with_headers(endpoint, extra_query, &pdata, extra_headers)
            .await
        {
            Ok(val) => Ok(val),
            Err(ApiError::TokenInvalid(_)) => {
                info!(
                    "Gateway token invalid on '{}', refreshing _t and retrying once",
                    endpoint
                );
                self.refresh_access_token().await?;
                self.post_gateway_once_with_headers(endpoint, extra_query, &pdata, extra_headers)
                    .await
            }
            Err(err) => Err(err),
        }
    }

    /// POST to `/gateway.php?cmd=<cmd>` with JSON-encoded `pdata` form field.
    #[allow(dead_code)]
    pub async fn post_gateway_cmd(
        &self,
        cmd: &str,
        extra_query: &[(&str, String)],
        pdata: Value,
    ) -> Result<Value, ApiError> {
        let mut query = Vec::with_capacity(extra_query.len() + 1);
        query.push(("cmd", cmd.to_string()));
        query.extend_from_slice(extra_query);
        self.post_gateway("/gateway.php", &query, pdata).await
    }

    /// GET a Chatwork `/gateway/<endpoint>` JSON endpoint with automatic `_t` retry.
    #[allow(dead_code)]
    pub async fn get_gateway(
        &self,
        endpoint: &str,
        extra_query: &[(&str, String)],
    ) -> Result<Value, ApiError> {
        match self.get_gateway_once(endpoint, extra_query).await {
            Ok(val) => Ok(val),
            Err(ApiError::TokenInvalid(_)) => {
                info!("Gateway token invalid on GET '{}', refreshing _t and retrying once", endpoint);
                self.refresh_access_token().await?;
                self.get_gateway_once(endpoint, extra_query).await
            }
            Err(err) => Err(err),
        }
    }

    /// POST multipart form data (used for file uploads) with automatic `_t` refresh + retry.
    pub async fn post_multipart_gateway(
        &self,
        endpoint: &str,
        extra_query: &[(&str, String)],
        pdata: Value,
        build_extra_parts: impl Fn() -> reqwest::multipart::Form,
    ) -> Result<Value, ApiError> {
        match self
            .post_multipart_once(endpoint, extra_query, &pdata, &build_extra_parts)
            .await
        {
            Ok(val) => Ok(val),
            Err(ApiError::TokenInvalid(_)) => {
                self.refresh_access_token().await?;
                self.post_multipart_once(endpoint, extra_query, &pdata, &build_extra_parts)
                    .await
            }
            Err(err) => Err(err),
        }
    }

    /// POST to a Chatwork `/gateway/<endpoint>` using `multipart/form-data` with a `pdata` field
    /// (matching browser `FormData` calls like `src/files.js`). Automatically retries once on stale `_t`.
    pub async fn post_gateway_formdata(
        &self,
        endpoint: &str,
        extra_query: &[(&str, String)],
        pdata: Value,
        minimal_query: bool,
    ) -> Result<Value, ApiError> {
        match self
            .post_gateway_formdata_once(endpoint, extra_query, &pdata, minimal_query)
            .await
        {
            Ok(val) => Ok(val),
            Err(ApiError::TokenInvalid(_)) => {
                info!(
                    "Gateway token invalid on multipart '{}', refreshing _t and retrying once",
                    endpoint
                );
                self.refresh_access_token().await?;
                self.post_gateway_formdata_once(endpoint, extra_query, &pdata, minimal_query)
                    .await
            }
            Err(err) => Err(err),
        }
    }

    /// POST `multipart/form-data` fields directly (Chatwork Web `GatewayClient.postWithFormData`),
    /// without a `pdata` JSON wrapper. Appends each `(key, value)` plus `("_t", access_token)`
    /// as multipart text fields to `gateway_url(endpoint, extra_query)`, with automatic single
    /// `_t` refresh retry on `TokenInvalid`.
    pub async fn post_gateway_multipart_fields(
        &self,
        endpoint: &str,
        extra_query: &[(&str, String)],
        fields: &[(String, String)],
    ) -> Result<Value, ApiError> {
        match self
            .post_gateway_multipart_fields_once(endpoint, extra_query, fields)
            .await
        {
            Ok(val) => Ok(val),
            Err(ApiError::TokenInvalid(_)) => {
                info!(
                    "Gateway token invalid on multipart fields '{}', refreshing _t and retrying once",
                    endpoint
                );
                self.refresh_access_token().await?;
                self.post_gateway_multipart_fields_once(endpoint, extra_query, fields)
                    .await
            }
            Err(err) => Err(err),
        }
    }

    /// POST to a Chatwork legacy `CW.fileUpload` endpoint (`edit_profile_avatar_image.php`,
    /// `edit_profile_cover_image.php`):
    /// `POST /gateway/{endpoint}?_f=1&myid={my_id}&_v=1.80a&_av=5&_t={token}` with raw
    /// `multipart/form-data` (no `pdata` wrapper), HTML-entity-unescaped JSON parsing,
    /// `result.header_error` checking, and automatic single `_t` refresh retry on `TokenInvalid`.
    #[allow(dead_code)]
    pub(crate) async fn post_gateway_legacy_file_upload(
        &self,
        endpoint: &str,
        build_form: impl Fn() -> Result<reqwest::multipart::Form, ApiError>,
    ) -> Result<Value, ApiError> {
        match self
            .post_gateway_legacy_file_upload_once(endpoint, &build_form)
            .await
        {
            Ok(val) => Ok(val),
            Err(ApiError::TokenInvalid(_)) => {
                info!(
                    "Gateway token invalid on fileUpload '{}', refreshing _t and retrying once",
                    endpoint
                );
                self.refresh_access_token().await?;
                self.post_gateway_legacy_file_upload_once(endpoint, &build_form)
                    .await
            }
            Err(err) => Err(err),
        }
    }

    #[allow(dead_code)]
    async fn post_gateway_legacy_file_upload_once(
        &self,
        endpoint: &str,
        build_form: &impl Fn() -> Result<reqwest::multipart::Form, ApiError>,
    ) -> Result<Value, ApiError> {
        let path = if endpoint.starts_with('/') {
            endpoint.to_string()
        } else {
            format!("/gateway/{endpoint}")
        };
        let full = format!("{}{}", self.inner.base_url, path);
        let mut url = url::Url::parse(&full)
            .map_err(|e| ApiError::InvalidInput(format!("invalid gateway URL '{full}': {e}")))?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("_f", "1");
            pairs.append_pair("myid", &self.inner.my_id.to_string());
            pairs.append_pair("_v", PROTOCOL_VERSION);
            pairs.append_pair("_av", APP_PROTOCOL_VERSION);
            pairs.append_pair("_t", &self.access_token());
        }

        let form = build_form()?;
        let resp = self.inner.http.post(url).multipart(form).send().await?;
        let status = resp.status();
        if let Err(err) = self.check_http_status(&resp) {
            if matches!(err, ApiError::HttpStatus { .. }) {
                let body_snippet = resp
                    .text()
                    .await
                    .unwrap_or_default()
                    .chars()
                    .take(300)
                    .collect::<String>();
                return Err(ApiError::HttpStatus {
                    status: status.as_u16(),
                    body: body_snippet,
                });
            }
            return Err(err);
        }

        let raw_text = resp.text().await?;
        let trimmed = raw_text.trim();
        if trimmed.is_empty() {
            return Err(ApiError::Parse(format!(
                "empty response body from gateway upload '{endpoint}'"
            )));
        }
        if trimmed.starts_with('<') && html_looks_like_login_page(trimmed) {
            return Err(ApiError::SessionExpired(format!(
                "gateway upload '{endpoint}' returned HTML login page"
            )));
        }

        let decoded = profile::unescape_legacy_upload_response(trimmed);
        let json: Value = serde_json::from_str(&decoded).map_err(|e| {
            let preview: String = decoded.chars().take(240).collect();
            warn!(
                "Failed to parse Chatwork fileUpload JSON from '{}': {} | preview={:?}",
                endpoint, e, preview
            );
            ApiError::Parse(format!("invalid JSON from '{endpoint}': {e}"))
        })?;

        check_gateway_status_for(endpoint, &json)?;
        if let Some(header_err) = json
            .get("result")
            .and_then(|r| r.get("header_error"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Err(ApiError::GatewayError {
                code: header_err.to_string(),
                message: format!("[{endpoint}] upload failed: {header_err}"),
            });
        }
        Ok(json)
    }

    fn build_pdata_json(&self, pdata: &Value, include_version_fields: bool) -> Result<String, ApiError> {
        let mut map = match pdata {
            Value::Object(existing) => existing.clone(),
            Value::Null => Map::new(),
            other => {
                return Err(ApiError::InvalidInput(format!(
                    "pdata must be a JSON object or null, got {other}"
                )));
            }
        };
        map.insert("_t".to_string(), Value::String(self.access_token()));
        if include_version_fields {
            map.entry("_v".to_string())
                .or_insert_with(|| Value::String(PROTOCOL_VERSION.to_string()));
            map.entry("_av".to_string())
                .or_insert_with(|| Value::String(APP_PROTOCOL_VERSION.to_string()));
            map.entry("ln".to_string())
                .or_insert_with(|| Value::String(self.gateway_language().to_string()));
        }
        serde_json::to_string(&Value::Object(map))
            .map_err(|e| ApiError::Parse(format!("failed to encode pdata: {e}")))
    }

    async fn post_gateway_once_with_headers(
        &self,
        endpoint: &str,
        extra_query: &[(&str, String)],
        pdata: &Value,
        extra_headers: &[(&str, &str)],
    ) -> Result<Value, ApiError> {
        let url = self.gateway_url(endpoint, extra_query)?;
        let encoded_pdata = self.build_pdata_json(pdata, false)?;

        let mut req = self
            .inner
            .http
            .post(url)
            .form(&[("pdata", encoded_pdata)]);
        for &(name, val) in extra_headers {
            req = req.header(name, val);
        }
        let resp = req.send().await?;

        self.handle_gateway_response(endpoint, resp).await
    }

    async fn post_gateway_formdata_once(
        &self,
        endpoint: &str,
        extra_query: &[(&str, String)],
        pdata: &Value,
        minimal_query: bool,
    ) -> Result<Value, ApiError> {
        let url = if minimal_query {
            self.minimal_gateway_url(endpoint, extra_query)?
        } else {
            self.gateway_url(endpoint, extra_query)?
        };
        let encoded_pdata = self.build_pdata_json(pdata, minimal_query)?;
        let form = reqwest::multipart::Form::new().text("pdata", encoded_pdata);

        let resp = self.inner.http.post(url).multipart(form).send().await?;
        self.handle_gateway_response(endpoint, resp).await
    }

    async fn post_gateway_multipart_fields_once(
        &self,
        endpoint: &str,
        extra_query: &[(&str, String)],
        fields: &[(String, String)],
    ) -> Result<Value, ApiError> {
        let url = self.gateway_url(endpoint, extra_query)?;
        let token = self.access_token();
        let mut form = reqwest::multipart::Form::new();
        for (k, v) in prepare_multipart_fields(fields, &token) {
            form = form.text(k, v);
        }

        let resp = self.inner.http.post(url).multipart(form).send().await?;
        self.handle_gateway_response(endpoint, resp).await
    }

    #[allow(dead_code)]
    async fn get_gateway_once(
        &self,
        endpoint: &str,
        extra_query: &[(&str, String)],
    ) -> Result<Value, ApiError> {
        let mut query = Vec::with_capacity(extra_query.len() + 1);
        query.extend_from_slice(extra_query);
        query.push(("_t", self.access_token()));
        let url = self.gateway_url(endpoint, &query)?;

        let resp = self.inner.http.get(url).send().await?;
        self.handle_gateway_response(endpoint, resp).await
    }

    async fn post_multipart_once(
        &self,
        endpoint: &str,
        extra_query: &[(&str, String)],
        pdata: &Value,
        build_extra_parts: &impl Fn() -> reqwest::multipart::Form,
    ) -> Result<Value, ApiError> {
        let url = self.gateway_url(endpoint, extra_query)?;
        let encoded_pdata = self.build_pdata_json(pdata, false)?;
        let form = build_extra_parts().text("pdata", encoded_pdata);

        let resp = self.inner.http.post(url).multipart(form).send().await?;
        self.handle_gateway_response(endpoint, resp).await
    }

    async fn handle_gateway_response(
        &self,
        endpoint: &str,
        resp: reqwest::Response,
    ) -> Result<Value, ApiError> {
        let status = resp.status();
        if let Err(err) = self.check_http_status(&resp) {
            if matches!(err, ApiError::HttpStatus { .. }) {
                let body_snippet = resp
                    .text()
                    .await
                    .unwrap_or_default()
                    .chars()
                    .take(300)
                    .collect::<String>();
                return Err(ApiError::HttpStatus {
                    status: status.as_u16(),
                    body: body_snippet,
                });
            }
            return Err(err);
        }

        let raw_text = resp.text().await?;
        let trimmed = raw_text.trim_start();
        if trimmed.is_empty() {
            return Err(ApiError::Parse(format!(
                "empty response body from gateway endpoint '{endpoint}'"
            )));
        }
        if trimmed.starts_with('<') && html_looks_like_login_page(trimmed) {
            return Err(ApiError::SessionExpired(format!(
                "gateway '{endpoint}' returned HTML login page"
            )));
        }

        let json: Value = serde_json::from_str(trimmed).map_err(|e| {
            let preview: String = trimmed.chars().take(240).collect();
            warn!(
                "Failed to parse Chatwork JSON from '{}': {} | preview={:?}",
                endpoint, e, preview
            );
            ApiError::Parse(format!("invalid JSON from '{endpoint}': {e}"))
        })?;

        check_gateway_status_for(endpoint, &json)?;
        Ok(json)
    }
}

/// Inspect Chatwork's `{ "status": { "success": bool, "message": ..., "code": ... } }` envelope
/// with endpoint & raw status diagnostics.
pub fn check_gateway_status_for(endpoint: &str, json: &Value) -> Result<(), ApiError> {
    let Some(status) = json.get("status").and_then(Value::as_object) else {
        return Ok(());
    };
    let success = status
        .get("success")
        .and_then(models::value_to_bool)
        .unwrap_or(true);
    if success {
        return Ok(());
    }

    let code = models::pick_str(status, &["code", "error_code", "err"]);
    let mut message = models::pick_str(
        status,
        &["message", "msg", "error", "error_message", "reason", "detail"],
    );
    if message.is_empty() {
        if let Some(errs) = status.get("errors").and_then(Value::as_array) {
            let joined: Vec<String> = errs
                .iter()
                .map(models::value_to_string)
                .filter(|s| !s.is_empty())
                .collect();
            if !joined.is_empty() {
                message = joined.join("; ");
            }
        }
    }
    let raw_status_snippet: String = serde_json::to_string(status)
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect();
    let combined = format!("{code} {message} {raw_status_snippet}").to_ascii_lowercase();

    debug!(
        "Chatwork gateway rejected '{}': status={}",
        endpoint, raw_status_snippet
    );

    if combined.contains("no login")
        || combined.contains("not_logged_in")
        || combined.contains("login")
        || combined.contains("session")
        || combined.contains("unauthorized")
        || combined.contains("auth_error")
        || combined.contains("expired")
    {
        return Err(ApiError::SessionExpired(if message.is_empty() {
            format!("[{endpoint}] {raw_status_snippet}")
        } else {
            format!("[{endpoint}] {message}")
        }));
    }
    if looks_like_token_error(&combined) {
        return Err(ApiError::TokenInvalid(if message.is_empty() {
            format!("[{endpoint}] {raw_status_snippet}")
        } else {
            format!("[{endpoint}] {message}")
        }));
    }

    let detail = if message.is_empty() {
        format!("[{endpoint}] {raw_status_snippet}")
    } else {
        format!("[{endpoint}] {message}")
    };

    Err(ApiError::GatewayError {
        code,
        message: detail,
    })
}

fn looks_like_token_error(combined_lower: &str) -> bool {
    if combined_lower.contains("token") || combined_lower.contains("csrf") {
        return true;
    }
    // Only match standalone `_t` parameter references, never snake_case identifiers like
    // `no_task`, `invalid_task_id`, `bad_type`, or `my_task`.
    if combined_lower.contains("\"_t\"")
        || combined_lower.contains("'_t'")
        || combined_lower.contains("invalid _t")
        || combined_lower.contains("missing _t")
    {
        return true;
    }
    combined_lower
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| word == "_t")
}

fn html_looks_like_login_page(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.contains("login.php")
        || lower.contains("name=\"email\"")
        || lower.contains("id=\"login_email\"")
        || lower.contains("cw-login")
}

/// Extract Chatwork `_t` CSRF `ACCESS_TOKEN` from logged-in Chatwork HTML.
pub fn extract_token_from_html(html: &str) -> Option<String> {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    let regexes = PATTERNS.get_or_init(|| {
        vec![
            Regex::new(r#"(?:var|let|const)?\s*ACCESS_TOKEN\s*=\s*['"]([^'"\s;<>]{8,256})['"]"#).unwrap(),
            Regex::new(r#"["']access_?[tT]oken["']\s*:\s*["']([^'"\s;<>]{8,256})["']"#).unwrap(),
            Regex::new(r#"name\s*=\s*["']_t["'][^>]*value\s*=\s*["']([^'"\s;<>]{8,256})["']"#).unwrap(),
        ]
    });
    for re in regexes {
        if let Some(cap) = re.captures(html) {
            if let Some(m) = cap.get(1) {
                let token = m.as_str().trim();
                if token.len() >= 8 {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
}

fn prepare_multipart_fields(
    fields: &[(String, String)],
    access_token: &str,
) -> Vec<(String, String)> {
    let mut out = Vec::with_capacity(fields.len() + 1);
    let mut has_token = false;
    for (k, v) in fields {
        if k == "_t" {
            has_token = true;
            out.push(("_t".to_string(), access_token.to_string()));
        } else {
            out.push((k.clone(), v.clone()));
        }
    }
    if !has_token {
        out.push(("_t".to_string(), access_token.to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extract_token_and_my_id_from_chatwork_html() {
        let html = r#"
            <script>
                var ACCESS_TOKEN = 'ab12cd34ef56gh78';
                var MYID = '424242';
            </script>
        "#;
        assert_eq!(
            extract_token_from_html(html).as_deref(),
            Some("ab12cd34ef56gh78")
        );

        let json_html = r#"window.__STATE__ = {"accessToken":"tok_9988776655","myId":9001};"#;
        assert_eq!(
            extract_token_from_html(json_html).as_deref(),
            Some("tok_9988776655")
        );
    }

    #[test]
    fn check_gateway_status_classifies_token_and_session_errors() {
        assert!(check_gateway_status_for("gateway", &json!({"status": {"success": true}})).is_ok());

        let token_err = check_gateway_status_for(
            "gateway",
            &json!({
                "status": { "success": false, "code": "INVALID_TOKEN", "message": "Invalid _t token" }
            }),
        );
        assert!(matches!(token_err, Err(ApiError::TokenInvalid(_))));

        let session_err = check_gateway_status_for(
            "gateway",
            &json!({
                "status": { "success": false, "message": "Session expired, please login" }
            }),
        );
        assert!(matches!(session_err, Err(ApiError::SessionExpired(_))));

        let generic_err = check_gateway_status_for(
            "gateway",
            &json!({
                "status": { "success": false, "code": "ROOM_NOT_FOUND", "message": "Room missing" }
            }),
        );
        assert!(matches!(generic_err, Err(ApiError::GatewayError { .. })));

        // Snake_case codes/messages containing `_t` (e.g. `NO_TASK`, `INVALID_TASK_ID`, `BAD_TYPE`)
        // must classify as GatewayError so endpoint fallbacks execute instead of triggering TokenInvalid.
        for (code, msg) in [
            ("NO_TASK", "Task not found"),
            ("INVALID_TASK_ID", "bad_type for my_task"),
            ("UNKNOWN_CMD", "load_my_task failed"),
        ] {
            let err = check_gateway_status_for(
                "gateway",
                &json!({
                    "status": { "success": false, "code": code, "message": msg }
                }),
            );
            assert!(
                matches!(err, Err(ApiError::GatewayError { .. })),
                "expected GatewayError for ({code}, {msg}), got {err:?}"
            );
        }

        let standalone_t_err = check_gateway_status_for(
            "gateway",
            &json!({
                "status": { "success": false, "message": "Missing _t parameter" }
            }),
        );
        assert!(matches!(standalone_t_err, Err(ApiError::TokenInvalid(_))));
    }

    #[test]
    fn client_builds_from_session_and_seeds_cookie_header() {
        let bundle = SessionBundle::new(
            "https://www.chatwork.com",
            777,
            "tok_abcdef123456",
            "vi",
            vec![
                StoredCookie {
                    name: "cwssid".into(),
                    value: "session_cookie_1".into(),
                    domain: Some(".chatwork.com".into()),
                    path: Some("/".into()),
                    secure: true,
                    http_only: true,
                    expires: None,
                },
                StoredCookie {
                    name: "__Host-cwauth".into(),
                    value: "host_cookie_2".into(),
                    domain: Some("www.chatwork.com".into()),
                    path: Some("/".into()),
                    secure: true,
                    http_only: true,
                    expires: None,
                },
            ],
        );
        let client = ChatworkClient::from_session(&bundle).expect("client should initialize");
        assert_eq!(client.my_id(), 777);
        assert_eq!(client.base_url(), "https://www.chatwork.com");
        // Chatwork PHP gateway does not accept `ln=vi`; must normalize to `en`.
        assert_eq!(client.gateway_language(), "en");

        let url = client
            .gateway_url("load_chat.php", &[("room_id", "123".into())])
            .unwrap();
        assert!(url.as_str().contains("myid=777"));
        assert!(url.as_str().contains("_v=1.80a"));
        assert!(url.as_str().contains("_av=5"));
        assert!(url.as_str().contains("ln=en"));
        assert!(url.as_str().contains("room_id=123"));

        let cookie_hdr = client.cookie_header_for(&url).unwrap_or_default();
        assert!(cookie_hdr.contains("cwssid=session_cookie_1"));
        assert!(cookie_hdr.contains("__Host-cwauth=host_cookie_2"));
    }

    #[test]
    fn prepare_multipart_fields_appends_and_refreshes_csrf_token_without_pdata() {
        let raw = vec![
            ("name".to_string(), "Core Team".to_string()),
            ("icon_type".to_string(), "preset".to_string()),
            ("role[1001]".to_string(), "admin".to_string()),
        ];
        let prepared = prepare_multipart_fields(&raw, "fresh_tok_123");
        assert!(prepared.iter().all(|(k, _)| k != "pdata"));
        assert_eq!(
            prepared,
            vec![
                ("name".to_string(), "Core Team".to_string()),
                ("icon_type".to_string(), "preset".to_string()),
                ("role[1001]".to_string(), "admin".to_string()),
                ("_t".to_string(), "fresh_tok_123".to_string()),
            ]
        );

        let with_stale = vec![
            ("rid".to_string(), "5001".to_string()),
            ("_t".to_string(), "stale_tok".to_string()),
        ];
        let refreshed = prepare_multipart_fields(&with_stale, "new_tok_999");
        assert_eq!(
            refreshed,
            vec![
                ("rid".to_string(), "5001".to_string()),
                ("_t".to_string(), "new_tok_999".to_string()),
            ]
        );
    }
}
