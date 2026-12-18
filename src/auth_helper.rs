//! Ephemeral `--auth-login` subprocess WebView host & async parent-process spawner.
//!
//! Runs a short-lived `tao` + `wry` login window restricted to Chatwork/KDDI/SSO hosts.
//! As soon as the user finishes logging in (including Google SSO / SAML / 2FA), the injected
//! observer detects `window.CW.application` (`myId` + `accessToken`) or HTML `ACCESS_TOKEN`/`MYID`,
//! Rust extracts ALL cookies (including `HttpOnly` & `Secure`) via `webview.cookies_for_url()`,
//! writes `THK_AUTH_RESULT:<base64>` to stdout, and exits immediately so the OS reclaims 100%
//! of WebView2 / WKWebView RAM.

use crate::app::{CHATWORK_URL, USER_AGENT};
use crate::mini_app_helper::{
    ensure_webview2_env_for, extract_https_host, handle_webview_failure, host_matches,
    is_external_openable_scheme, load_tao_icon_for_variant, present_tao_window,
};
use crate::session::{normalize_base_url, SessionBundle, StoredCookie};
use base64::Engine as _;
use serde::Deserialize;
use std::collections::HashSet;
use std::fmt;
use std::io::Write;
use std::process::Stdio;
use tao::{
    dpi::LogicalSize,
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use tracing::{error, info, warn};
use wry::WebViewBuilder;

pub const AUTH_RESULT_PREFIX: &str = "THK_AUTH_RESULT:";
pub const AUTH_ERROR_PREFIX: &str = "THK_AUTH_ERROR:";

/// Errors returned when spawning or parsing the ephemeral `--auth-login` helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    Cancelled,
    InvalidHost(String),
    ProcessFailed(String),
    MalformedOutput(String),
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => write!(f, "Đăng nhập đã bị hủy."),
            Self::InvalidHost(h) => write!(f, "Host Chatwork không hợp lệ: {h}"),
            Self::ProcessFailed(msg) => write!(f, "Lỗi tiến trình đăng nhập: {msg}"),
            Self::MalformedOutput(msg) => write!(f, "Không đọc được phiên đăng nhập: {msg}"),
        }
    }
}

impl std::error::Error for AuthError {}

#[derive(Debug, Deserialize)]
struct AuthReadyIpc {
    #[serde(rename = "type")]
    kind: String,
    my_id: u64,
    access_token: String,
    #[serde(default)]
    language: String,
    base_url: String,
}

#[derive(Debug)]
enum AuthEvent {
    Captured(AuthReadyIpc),
}

/// Allowed initial Chatwork/KDDI host check (`chatwork.com`, `kcw.kddi.ne.jp`, `kcw.kddi.com`).
pub fn is_allowed_chatwork_host(url: &str) -> bool {
    let Some(host) = extract_https_host(url) else {
        return false;
    };
    ["chatwork.com", "kcw.kddi.ne.jp", "kcw.kddi.com"]
        .iter()
        .any(|d| host_matches(&host, d))
}

/// Strict check for an authenticated Chatwork app page allowed to emit `AuthReady` IPC
/// and trigger cookie extraction (blocks SSO pages, `accounts.*`, and `/login` paths).
pub fn is_trusted_auth_sender_url(url: &str) -> bool {
    let Some(host) = extract_https_host(url) else {
        return false;
    };
    if host.starts_with("accounts.") {
        return false;
    }
    if !["chatwork.com", "kcw.kddi.ne.jp", "kcw.kddi.com"]
        .iter()
        .any(|d| host_matches(&host, d))
    {
        return false;
    }
    let Ok(parsed) = url::Url::parse(url.trim()) else {
        return false;
    };
    let path_lower = parsed.path().to_ascii_lowercase();
    !(path_lower.contains("/login")
        || path_lower.contains("/logout")
        || path_lower.contains("/packages/oauth"))
}

/// Strict navigation whitelist for the login WebView: Chatwork, KDDI, and standard SSO/2FA IdPs.
pub fn is_allowed_auth_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("about:")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
        || lower.starts_with("javascript:")
    {
        return true;
    }
    let Some(host) = extract_https_host(url) else {
        return false;
    };
    const ALLOWED_DOMAINS: &[&str] = &[
        "chatwork.com",
        "kcw.kddi.ne.jp",
        "kcw.kddi.com",
        "auth0.com",
        "google.com",
        "gstatic.com",
        "googleapis.com",
        "googleusercontent.com",
        "accounts.youtube.com",
        "apple.com",
        "appleid.apple.com",
        "microsoft.com",
        "microsoftonline.com",
        "live.com",
        "msauth.net",
        "msftauth.net",
        "okta.com",
        "oktacdn.com",
        "onelogin.com",
        "duo.com",
        "duosecurity.com",
        "pingidentity.com",
        "login.yahoo.co.jp",
        "twitter.com",
        "x.com",
        "linkedin.com",
    ];
    ALLOWED_DOMAINS.iter().any(|d| host_matches(&host, d))
}

/// Injected observer script: polls every 250ms until Chatwork finishes logging in and
/// exposes `myId` + `accessToken` either in `window.CW.application` or in page scripts.
const AUTH_OBSERVER_JS: &str = r#"(function() {
    'use strict';
    if (window.__thkAuthObserverInstalled) return;
    window.__thkAuthObserverInstalled = true;
    let lastSentAt = 0;

    function unwrap(val) {
        for (let i = 0; val && typeof val === 'object' && i < 6; i++) {
            const next = val.getValue?.() ?? val.value ?? val.userId ?? val.identity ?? val.id;
            if (next === undefined || next === val) break;
            val = next;
        }
        return val;
    }

    function isChatworkAppHost() {
        const host = (location.hostname || '').toLowerCase();
        if (host.startsWith('accounts.')) return false;
        return host === 'chatwork.com' || host.endsWith('.chatwork.com')
            || host === 'kcw.kddi.ne.jp' || host.endsWith('.kcw.kddi.ne.jp')
            || host === 'kcw.kddi.com' || host.endsWith('.kcw.kddi.com');
    }

    function isLoginPath() {
        const path = (location.pathname || '').toLowerCase();
        return path.includes('/login') || path.includes('/logout') || path.includes('/packages/oauth');
    }

    function extractFromScripts() {
        let token = '', myId = '';
        if (typeof window.ACCESS_TOKEN === 'string' && window.ACCESS_TOKEN.length >= 8) {
            token = window.ACCESS_TOKEN;
        }
        if (window.MYID && /^\d+$/.test(String(window.MYID))) {
            myId = String(window.MYID);
        }
        if (token && myId) return { token, myId };
        const scripts = document.querySelectorAll('script');
        for (const s of scripts) {
            const text = s.textContent || '';
            if (!text || text.length > 250000) continue;
            if (!token) {
                const m = text.match(/ACCESS_TOKEN\s*=\s*['"]([^'"\s;<>]{8,256})['"]/);
                if (m && m[1].length >= 8) token = m[1];
            }
            if (!myId) {
                const m2 = text.match(/\b(?:MYID|myid)\s*=\s*['"]?(\d+)['"]?/);
                if (m2) myId = m2[1];
            }
            if (token && myId) break;
        }
        return { token, myId };
    }

    function checkLoggedIn() {
        if (Date.now() - lastSentAt < 1000) return;
        if (!isChatworkAppHost() || isLoginPath()) return;

        let myId = '';
        let token = '';
        let language = 'en';

        try {
            const app = window.CW?.application;
            if (app) {
                const rawId = unwrap(app.myId);
                if (rawId !== undefined && rawId !== null && /^\d+$/.test(String(rawId))) {
                    myId = String(rawId);
                }
                const apiCandidates = [
                    app.domainAPIServiceContext?.taskAPIService?.apiClient?.accessToken,
                    app.domainAPIServiceContext?.roomAPIService?.apiClient?.accessToken,
                    app.domainAPIServiceContext?.messageAPIService?.apiClient?.accessToken,
                    app.applicationAPIServiceContext?.categoryAPIService?.apiClient?.accessToken,
                    app.apiClient?.accessToken,
                    app.accessToken
                ];
                if (app.domainAPIServiceContext && typeof app.domainAPIServiceContext === 'object') {
                    for (const svc of Object.values(app.domainAPIServiceContext)) {
                        if (svc?.apiClient?.accessToken) apiCandidates.push(svc.apiClient.accessToken);
                    }
                }
                for (const c of apiCandidates) {
                    const u = unwrap(c);
                    if (typeof u === 'string' && u.trim().length >= 8) {
                        token = u.trim();
                        break;
                    }
                }
                const lang = unwrap(app.languageCode) || document.documentElement?.lang || 'en';
                if (typeof lang === 'string' && lang.trim()) language = lang.trim();
            }
        } catch (_) {}

        if (!myId || !token) {
            const fallback = extractFromScripts();
            if (!myId && fallback.myId) myId = fallback.myId;
            if (!token && fallback.token) token = fallback.token;
        }

        const numericId = parseInt(myId, 10);
        if (numericId > 0 && token && token.length >= 8) {
            lastSentAt = Date.now();
            try {
                if (window.ipc && window.ipc.postMessage) {
                    window.ipc.postMessage(JSON.stringify({
                        type: 'AuthReady',
                        my_id: numericId,
                        access_token: token,
                        language: language || 'en',
                        base_url: location.origin
                    }));
                }
            } catch (e) {
                lastSentAt = 0;
            }
        }
    }

    setInterval(checkLoggedIn, 250);
    if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', checkLoggedIn);
    } else {
        checkLoggedIn();
    }
    window.addEventListener('load', checkLoggedIn);
})();"#;

/// Parse `--auth-login [--host URL]` from process argv.
pub fn parse_auth_args(args: &[String]) -> Option<Option<String>> {
    let mut found = false;
    let mut host: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--auth-login" {
            found = true;
        } else if arg == "--host" {
            if let Some(next) = args.get(i + 1) {
                host = Some(next.clone());
                i += 2;
                continue;
            }
        } else if let Some(val) = arg.strip_prefix("--host=") {
            host = Some(val.to_string());
        }
        i += 1;
    }

    if found { Some(host) } else { None }
}

/// Entrypoint invoked by `src/main.rs` when launched with `--auth-login`.
pub fn run_auth_from_args(args: &[String]) -> i32 {
    let host = parse_auth_args(args).flatten();
    run_auth_window(host.as_deref())
}

/// Open the ephemeral login WebView, wait for authenticated session capture, print
/// `THK_AUTH_RESULT:<base64>` to stdout, and exit immediately.
pub fn run_auth_window(host_override: Option<&str>) -> i32 {
    let target_base = normalize_base_url(host_override.unwrap_or(CHATWORK_URL));
    if !is_allowed_chatwork_host(&target_base) {
        emit_auth_error(&format!("invalid_host:{target_base}"));
        return 1;
    }

    ensure_webview2_env_for("WebView2AuthData");

    let event_loop = EventLoopBuilder::<AuthEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = match WindowBuilder::new()
        .with_title("THK-Chat — Đăng nhập Chatwork")
        .with_inner_size(LogicalSize::new(1040u32, 760u32))
        .with_min_inner_size(LogicalSize::new(480u32, 560u32))
        .with_window_icon(load_tao_icon_for_variant("original"))
        .build(&event_loop)
    {
        Ok(win) => win,
        Err(err) => {
            error!("Failed to create auth login window: {:?}", err);
            emit_auth_error(&format!("window_error:{err:?}"));
            return 1;
        }
    };

    let ipc_proxy = proxy.clone();
    let webview = match WebViewBuilder::new()
        .with_url(&target_base)
        .with_user_agent(USER_AGENT)
        .with_background_color((255, 255, 255, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_initialization_script(AUTH_OBSERVER_JS)
        .with_ipc_handler(move |req: wry::http::Request<String>| {
            let sender_url = req.uri().to_string();
            if !is_trusted_auth_sender_url(&sender_url) {
                warn!("Rejected auth IPC from untrusted sender URI: {}", sender_url);
                return;
            }
            if let Ok(msg) = serde_json::from_str::<AuthReadyIpc>(req.body()) {
                if msg.kind == "AuthReady"
                    && msg.my_id > 0
                    && msg.access_token.trim().len() >= 8
                    && is_trusted_auth_sender_url(&msg.base_url)
                    && normalize_base_url(&sender_url) == normalize_base_url(&msg.base_url)
                {
                    let _ = ipc_proxy.send_event(AuthEvent::Captured(msg));
                }
            }
        })
        .with_navigation_handler(|nav_url: String| {
            if is_allowed_auth_url(&nav_url) {
                return true;
            }
            if is_external_openable_scheme(&nav_url) {
                info!("Auth window opening external URL in browser: {}", nav_url);
                let _ = open::that(&nav_url);
            }
            false
        })
        .with_new_window_req_handler(|new_url: String, _features| {
            if new_url.trim().eq_ignore_ascii_case("about:blank") || is_allowed_auth_url(&new_url) {
                return wry::NewWindowResponse::Allow;
            }
            if is_external_openable_scheme(&new_url) {
                let _ = open::that(&new_url);
            }
            wry::NewWindowResponse::Deny
        })
        .build(&window)
    {
        Ok(wv) => wv,
        Err(err) => {
            error!("Failed to create auth login WebView: {:?}", err);
            handle_webview_failure(&err);
            emit_auth_error(&format!("webview_error:{err:?}"));
            return 1;
        }
    };

    let mut webview_opt = Some(webview);
    let mut completed = false;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                present_tao_window(&window);
            }
            Event::UserEvent(AuthEvent::Captured(payload)) => {
                if completed {
                    return;
                }
                let Some(wv) = webview_opt.as_ref() else {
                    return;
                };
                let current_url = match wv.url() {
                    Ok(url) => url,
                    Err(err) => {
                        warn!("Could not verify current auth WebView URL: {:?}", err);
                        return;
                    }
                };
                if !is_trusted_auth_sender_url(&current_url) {
                    warn!(
                        "Rejected AuthReady capture because WebView URL is not an authenticated Chatwork host: {}",
                        current_url
                    );
                    return;
                }
                let origin = normalize_base_url(&current_url);
                if origin != normalize_base_url(&payload.base_url) {
                    warn!(
                        "Rejected AuthReady capture due to origin mismatch: webview='{}' payload='{}'",
                        origin, payload.base_url
                    );
                    return;
                }
                let cookies = capture_webview_cookies(wv, &origin);
                if cookies.is_empty() {
                    warn!("AuthReady fired before cookies became readable; retrying on next tick");
                    return;
                }
                completed = true;
                let bundle = SessionBundle::new(
                    origin,
                    payload.my_id,
                    payload.access_token,
                    payload.language,
                    cookies,
                );
                match encode_auth_result(&bundle) {
                    Ok(line) => {
                        let mut stdout = std::io::stdout().lock();
                        let _ = writeln!(stdout, "{line}");
                        let _ = stdout.flush();
                        // Release WebView2 cleanly before immediate process exit.
                        drop(webview_opt.take());
                        *control_flow = ControlFlow::ExitWithCode(0);
                    }
                    Err(err) => {
                        emit_auth_error(&format!("encode_error:{err}"));
                        drop(webview_opt.take());
                        *control_flow = ControlFlow::ExitWithCode(1);
                    }
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                drop(webview_opt.take());
                if !completed {
                    emit_auth_error("cancelled");
                    *control_flow = ControlFlow::ExitWithCode(1);
                } else {
                    *control_flow = ControlFlow::ExitWithCode(0);
                }
            }
            _ => {}
        }
    });
}

fn capture_webview_cookies(webview: &wry::WebView, origin: &str) -> Vec<StoredCookie> {
    let mut collected: Vec<wry::cookie::Cookie<'static>> = Vec::new();
    let probe_url = format!("{}/", origin.trim_end_matches('/'));
    if let Ok(for_url) = webview.cookies_for_url(&probe_url) {
        collected.extend(for_url);
    }
    if let Ok(all) = webview.cookies() {
        for cookie in all {
            if let Some(domain) = cookie.domain() {
                let clean = domain.trim_start_matches('.').to_ascii_lowercase();
                if host_matches(&clean, "chatwork.com")
                    || host_matches(&clean, "kcw.kddi.ne.jp")
                    || host_matches(&clean, "kcw.kddi.com")
                {
                    collected.push(cookie);
                }
            }
        }
    }

    let mut seen: HashSet<(String, String, String)> = HashSet::new();
    let mut out = Vec::new();
    for c in collected {
        let name = c.name().to_string();
        if name.trim().is_empty() {
            continue;
        }
        let domain = c.domain().map(str::to_string);
        let path = c.path().map(str::to_string);
        let key = (
            name.clone(),
            domain.clone().unwrap_or_default(),
            path.clone().unwrap_or_else(|| "/".to_string()),
        );
        if !seen.insert(key) {
            continue;
        }
        out.push(StoredCookie {
            name,
            value: c.value().to_string(),
            domain,
            path,
            secure: c.secure().unwrap_or(false),
            http_only: c.http_only().unwrap_or(false),
            expires: c.expires_datetime().map(|dt| dt.unix_timestamp()),
        });
    }
    out
}

fn emit_auth_error(reason: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{AUTH_ERROR_PREFIX}{reason}");
    let _ = stdout.flush();
}

/// Encode a `SessionBundle` into the tagged stdout line `THK_AUTH_RESULT:<base64>`.
pub fn encode_auth_result(bundle: &SessionBundle) -> Result<String, String> {
    let json = serde_json::to_vec(bundle).map_err(|e| e.to_string())?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(json);
    Ok(format!("{AUTH_RESULT_PREFIX}{b64}"))
}

/// Parse stdout emitted by `--auth-login` into a `SessionBundle`.
pub fn parse_auth_output(stdout: &str) -> Result<SessionBundle, AuthError> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(encoded) = trimmed.strip_prefix(AUTH_RESULT_PREFIX) {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded.trim())
                .map_err(|e| AuthError::MalformedOutput(format!("invalid base64: {e}")))?;
            let bundle: SessionBundle = serde_json::from_slice(&bytes)
                .map_err(|e| AuthError::MalformedOutput(format!("invalid session JSON: {e}")))?;
            if !bundle.is_valid() {
                return Err(AuthError::MalformedOutput(
                    "captured session is missing token, my_id, or cookies".into(),
                ));
            }
            return Ok(bundle);
        }
    }
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(reason) = trimmed.strip_prefix(AUTH_ERROR_PREFIX) {
            if reason == "cancelled" {
                return Err(AuthError::Cancelled);
            }
            return Err(AuthError::ProcessFailed(reason.to_string()));
        }
    }
    Err(AuthError::Cancelled)
}

/// Async parent-process helper invoked by the Iced Native UI to authenticate via
/// ephemeral `--auth-login` subprocess and return the captured `SessionBundle`.
pub async fn spawn_auth_helper(base_url: Option<String>) -> Result<SessionBundle, AuthError> {
    let normalized_host = match base_url {
        Some(raw) if !raw.trim().is_empty() => {
            let norm = normalize_base_url(&raw);
            if !is_allowed_chatwork_host(&norm) {
                return Err(AuthError::InvalidHost(raw));
            }
            Some(norm)
        }
        _ => None,
    };

    tokio::task::spawn_blocking(move || {
        let exe = std::env::current_exe()
            .map_err(|e| AuthError::ProcessFailed(format!("current_exe failed: {e}")))?;
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--auth-login");
        if let Some(host) = normalized_host {
            cmd.arg("--host").arg(host);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }

        let output = cmd
            .output()
            .map_err(|e| AuthError::ProcessFailed(format!("spawn failed: {e}")))?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        match parse_auth_output(&stdout) {
            Ok(bundle) => Ok(bundle),
            Err(err) => {
                if matches!(err, AuthError::Cancelled) {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    if !output.status.success() && !stderr.trim().is_empty() {
                        warn!("Auth helper exited with stderr: {}", stderr.trim());
                    }
                }
                Err(err)
            }
        }
    })
    .await
    .map_err(|e| AuthError::ProcessFailed(format!("join error: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_url_whitelist_allows_chatwork_kddi_and_sso_but_blocks_spoofed_hosts() {
        assert!(is_allowed_chatwork_host("https://www.chatwork.com/"));
        assert!(is_allowed_chatwork_host("https://kcw.kddi.ne.jp/"));
        assert!(!is_allowed_chatwork_host("https://chatwork.com.evil.test/"));
        assert!(!is_allowed_chatwork_host("http://www.chatwork.com/"));

        assert!(is_allowed_auth_url("https://accounts.google.com/signin"));
        assert!(is_allowed_auth_url("https://login.microsoftonline.com/common/oauth2"));
        assert!(is_allowed_auth_url("https://appleid.apple.com/auth/authorize"));
        assert!(is_allowed_auth_url("about:blank"));
        assert!(!is_allowed_auth_url("https://evil.example/phish"));
        assert!(!is_allowed_auth_url("https://google.com.evil.example/"));
        assert!(!is_allowed_auth_url("http://www.chatwork.com/login.php"));

        assert!(is_trusted_auth_sender_url("https://www.chatwork.com/"));
        assert!(is_trusted_auth_sender_url("https://www.chatwork.com/#!rid12345"));
        assert!(is_trusted_auth_sender_url("https://kcw.kddi.ne.jp/"));
        assert!(!is_trusted_auth_sender_url("https://accounts.chatwork.com/login"));
        assert!(!is_trusted_auth_sender_url("https://www.chatwork.com/login.php"));
        assert!(!is_trusted_auth_sender_url("https://accounts.google.com/o/oauth2/v2/auth"));
        assert!(!is_trusted_auth_sender_url("https://chatwork.com.evil.test/"));
    }

    #[test]
    fn encode_and_parse_auth_result_roundtrip() {
        let bundle = SessionBundle::new(
            "https://www.chatwork.com",
            55501,
            "tok_1234567890abcdef",
            "ja",
            vec![StoredCookie {
                name: "cwssid".into(),
                value: "secret_sid".into(),
                domain: Some(".chatwork.com".into()),
                path: Some("/".into()),
                secure: true,
                http_only: true,
                expires: None,
            }],
        );
        let line = encode_auth_result(&bundle).unwrap();
        let noisy_stdout = format!("some debug log\n{line}\nbye\n");
        let parsed = parse_auth_output(&noisy_stdout).expect("should parse auth output");
        assert_eq!(parsed, bundle);

        assert_eq!(
            parse_auth_output("THK_AUTH_ERROR:cancelled\n"),
            Err(AuthError::Cancelled)
        );
        assert!(matches!(
            parse_auth_output("THK_AUTH_RESULT:not-valid-base64!!!"),
            Err(AuthError::MalformedOutput(_))
        ));
    }

    #[test]
    fn parse_auth_args_detects_flag_and_host() {
        let args = vec![
            "chatwork.exe".into(),
            "--auth-login".into(),
            "--host".into(),
            "https://kcw.kddi.ne.jp".into(),
        ];
        assert_eq!(
            parse_auth_args(&args),
            Some(Some("https://kcw.kddi.ne.jp".into()))
        );
        assert_eq!(parse_auth_args(&["chatwork.exe".into()]), None);
    }
}
