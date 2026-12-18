//! Ephemeral `--mini-app` subprocess host & shared WebView/TAO helpers for THK Quick Leave.
//!
//! Spawning Quick Leave (`https://attendance.thk-hd-hn.vn/`) in an on-demand child process
//! keeps the main Iced Native UI process 100% WebView-free during normal chatting and lets
//! the OS reclaim all WebView2 / WKWebView memory immediately when the popup is closed.

use crate::app::{ATTENDANCE_MINI_APP_HOST, ATTENDANCE_MINI_APP_TITLE};
use std::process::Stdio;
use tao::{
    dpi::{LogicalPosition, LogicalSize},
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::{Icon, Window, WindowBuilder},
};
use tracing::{error, info, warn};
use wry::WebViewBuilder;

// ── Strict URL & Host Policies (ported 1:1 from legacy main.rs) ──────────────

/// Parse and validate an `https://` URL's host, rejecting userinfo, backslashes,
/// control/whitespace characters, malformed ports, and dot-spoofed hosts.
pub fn extract_https_host(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.len() < 8 || !trimmed[..8].eq_ignore_ascii_case("https://") {
        return None;
    }
    let rest = &trimmed[8..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('\\')
        || authority.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let host = match authority.split_once(':') {
        Some((h, port)) => {
            if port.is_empty() || !port.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            h
        }
        None => authority,
    };
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

pub fn host_matches(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// Entry URL policy: ONLY exact `https://attendance.thk-hd-hn.vn/...` is permitted.
pub fn is_allowed_mini_app_url(url: &str) -> bool {
    extract_https_host(url).is_some_and(|host| host == ATTENDANCE_MINI_APP_HOST)
}

/// In-popup navigation policy: THK attendance domain + SSO OAuth providers over HTTPS.
pub fn is_allowed_mini_app_navigation(url: &str) -> bool {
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
    if host_matches(&host, "thk-hd-hn.vn") {
        return true;
    }
    [
        "auth0.com",
        "google.com",
        "gstatic.com",
        "googleapis.com",
        "accounts.youtube.com",
        "apple.com",
        "appleid.apple.com",
        "microsoft.com",
        "microsoftonline.com",
        "live.com",
    ]
    .iter()
    .any(|domain| host_matches(&host, domain))
}

pub fn is_external_openable_scheme(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:")
        || lower.starts_with("tel:")
}

pub fn is_message_link(url: &str) -> bool {
    let lower = url.to_lowercase();
    (lower.contains("chatwork.com")
        || lower.contains("kcw.kddi.ne.jp")
        || lower.contains("kcw.kddi.com"))
        && (lower.contains("#!rid") || lower.contains("#_rid"))
}

/// Compute centered 540×780 popup bounds clamped safely inside the active monitor.
pub fn compute_mini_app_bounds(
    main_pos: (i32, i32),
    main_size: (u32, u32),
    monitor_pos: (i32, i32),
    monitor_size: (u32, u32),
) -> (i32, i32, u32, u32) {
    let max_w = monitor_size
        .0
        .saturating_sub(40)
        .max(380)
        .min(monitor_size.0.max(380));
    let max_h = monitor_size
        .1
        .saturating_sub(80)
        .max(540)
        .min(monitor_size.1.max(540));
    let width = 540u32.min(max_w);
    let height = 780u32.min(max_h);
    let ideal_x = main_pos.0 + ((main_size.0 as i32 - width as i32) / 2);
    let ideal_y = main_pos.1 + ((main_size.1 as i32 - height as i32) / 2);
    let min_x = monitor_pos.0;
    let min_y = monitor_pos.1;
    let max_x = monitor_pos.0 + (monitor_size.0 as i32 - width as i32).max(0);
    let max_y = monitor_pos.1 + (monitor_size.1 as i32 - height as i32).max(0);
    (
        ideal_x.clamp(min_x, max_x),
        ideal_y.clamp(min_y, max_y),
        width,
        height,
    )
}

// ── Shared Icon, Window & WebView2 Environment Helpers ───────────────────────

pub fn normalize_icon_variant(variant: &str) -> &'static str {
    match variant.trim().to_ascii_lowercase().as_str() {
        "thk-signature" | "signature" => "thk-signature",
        "dog" | "dog-original" | "mascot" => "dog",
        _ => "original",
    }
}

pub fn load_tao_icon_for_variant(variant: &str) -> Option<Icon> {
    let rgba = match normalize_icon_variant(variant) {
        "thk-signature" => include_bytes!("../assets/thk_signature_32.rgba").as_slice(),
        "dog" => include_bytes!("../assets/thk_dog_32.rgba").as_slice(),
        _ => include_bytes!("../assets/thk_32.rgba").as_slice(),
    };
    Icon::from_rgba(rgba.to_vec(), 32, 32).ok()
}

pub fn load_tray_icon_rgba_for_variant(variant: &str) -> (Vec<u8>, u32, u32) {
    let rgba = match normalize_icon_variant(variant) {
        "thk-signature" => include_bytes!("../assets/thk_signature_16.rgba").as_slice(),
        "dog" => include_bytes!("../assets/thk_dog_16.rgba").as_slice(),
        _ => include_bytes!("../assets/thk_16.rgba").as_slice(),
    };
    (rgba.to_vec(), 16, 16)
}

#[cfg_attr(target_os = "macos", allow(unexpected_cfgs))]
pub fn present_tao_window(window: &Window) {
    window.set_visible(true);
    window.set_minimized(false);
    #[cfg(windows)]
    unsafe {
        use tao::platform::windows::WindowExtWindows;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
        };
        let hwnd = window.hwnd() as _;
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        } else {
            ShowWindow(hwnd, SW_SHOW);
        }
        SetForegroundWindow(hwnd);
    }
    #[cfg(target_os = "macos")]
    unsafe {
        use objc::runtime::{Class, Object, YES};
        use objc::{msg_send, sel, sel_impl};
        if let Some(cls) = Class::get("NSApplication") {
            let app: *mut Object = msg_send![cls, sharedApplication];
            if !app.is_null() {
                let nil: *mut Object = std::ptr::null_mut();
                let _: () = msg_send![app, unhide: nil];
                let _: () = msg_send![app, activateIgnoringOtherApps: YES];
            }
        }
    }
    window.set_focus();
}

/// Configure WebView2 user-data folder and auto-detect EdgeWebView2 runtime on Windows.
pub fn ensure_webview2_env_for(subdir: &str) {
    #[cfg(windows)]
    {
        if std::env::var("WEBVIEW2_USER_DATA_FOLDER").is_err() {
            let base = dirs::data_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
            let user_data_dir = base.join("Chatwork").join(subdir);
            let _ = std::fs::create_dir_all(&user_data_dir);
            std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", user_data_dir);
        }

        if std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGS").is_err() {
            std::env::set_var(
                "WEBVIEW2_ADDITIONAL_BROWSER_ARGS",
                "--disable-features=CalculateNativeWinOcclusion,msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-background-timer-throttling --disable-backgrounding-occluded-windows --disable-renderer-backgrounding",
            );
        }

        if std::env::var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER").is_ok() {
            return;
        }

        let program_files_x86 =
            std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());
        let program_files =
            std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
        let local_app_data = std::env::var("LOCALAPPDATA").unwrap_or_default();

        let mut candidate_bases = vec![
            format!(r"{}\Microsoft\EdgeWebView\Application", program_files_x86),
            format!(r"{}\Microsoft\EdgeWebView\Application", program_files),
            format!(r"{}\Microsoft\Edge\Application", program_files_x86),
            format!(r"{}\Microsoft\Edge\Application", program_files),
        ];
        if !local_app_data.is_empty() {
            candidate_bases.push(format!(r"{}\Microsoft\EdgeWebView\Application", local_app_data));
        }

        for base in candidate_bases {
            let path = std::path::Path::new(&base);
            if !path.exists() {
                continue;
            }
            if let Ok(entries) = std::fs::read_dir(path) {
                let mut versions: Vec<std::path::PathBuf> = entries
                    .filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_dir()
                            && (p.join("msedgewebview2.exe").exists()
                                || p.join("msedge.exe").exists())
                    })
                    .collect();
                versions.sort_by(|a, b| b.cmp(a));
                if let Some(newest) = versions.first() {
                    info!("Auto-detected WebView2 runtime at: {:?}", newest);
                    std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", newest);
                    return;
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = subdir;
    }
}

pub fn handle_webview_failure(err: &wry::Error) {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;

        let title: Vec<u16> = OsStr::new("Chatwork - Lỗi khởi tạo WebView2")
            .encode_wide()
            .chain(Some(0))
            .collect();
        let msg: Vec<u16> = OsStr::new(&format!(
            "Không thể khởi tạo Microsoft Edge WebView2 Runtime:\n\n{:?}\n\nỨng dụng THK-Chat cần WebView2 Runtime cho cửa sổ đăng nhập / Quick Leave.\nBạn có muốn mở trang tải WebView2 chính thức của Microsoft không?",
            err
        ))
        .encode_wide()
        .chain(Some(0))
        .collect();

        unsafe {
            let res = windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                std::ptr::null_mut(),
                msg.as_ptr(),
                title.as_ptr(),
                windows_sys::Win32::UI::WindowsAndMessaging::MB_YESNO
                    | windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
            );
            if res == windows_sys::Win32::UI::WindowsAndMessaging::IDYES {
                let _ = open::that("https://go.microsoft.com/fwlink/p/?LinkId=2124703");
            }
        }
    }
    #[cfg(not(windows))]
    {
        error!("WebView initialization failure: {:?}", err);
    }
}

// ── CLI Argument Parsing & Subprocess Runner / Spawner ───────────────────────

/// Parse `--mini-app <url> [--title <t>] [--icon <v>]` from process argv.
pub fn parse_mini_app_args(args: &[String]) -> Option<(String, Option<String>, Option<String>)> {
    let mut url: Option<String> = None;
    let mut title: Option<String> = None;
    let mut icon: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--mini-app" {
            if let Some(next) = args.get(i + 1) {
                if !next.starts_with("--") {
                    url = Some(next.clone());
                    i += 2;
                    continue;
                }
            }
            url = Some(crate::app::ATTENDANCE_MINI_APP_URL.to_string());
            i += 1;
            continue;
        } else if let Some(val) = arg.strip_prefix("--mini-app=") {
            url = Some(val.to_string());
        } else if arg == "--title" {
            if let Some(next) = args.get(i + 1) {
                title = Some(next.clone());
                i += 2;
                continue;
            }
        } else if let Some(val) = arg.strip_prefix("--title=") {
            title = Some(val.to_string());
        } else if arg == "--icon" {
            if let Some(next) = args.get(i + 1) {
                icon = Some(next.clone());
                i += 2;
                continue;
            }
        } else if let Some(val) = arg.strip_prefix("--icon=") {
            icon = Some(val.to_string());
        }
        i += 1;
    }

    url.map(|u| (u, title, icon))
}

/// Entrypoint invoked by `src/main.rs` when launched with `--mini-app`.
pub fn run_mini_app_from_args(args: &[String]) -> i32 {
    let Some((url, title, icon)) = parse_mini_app_args(args) else {
        eprintln!("Missing URL for --mini-app");
        return 1;
    };
    run_mini_app_window(&url, title.as_deref(), icon.as_deref())
}

/// Open the standalone ephemeral THK Quick Leave WebView popup window.
pub fn run_mini_app_window(url: &str, title: Option<&str>, icon_variant: Option<&str>) -> i32 {
    let target_url = url.trim();
    if !is_allowed_mini_app_url(target_url) {
        warn!("Rejected unauthorized mini app URL: {}", url);
        return 1;
    }

    // Isolate mini-app WebView2 profile so Quick Leave cookies persist independently.
    ensure_webview2_env_for("WebView2MiniApp");

    let popup_title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(ATTENDANCE_MINI_APP_TITLE);
    let icon_key = normalize_icon_variant(icon_variant.unwrap_or("original"));

    let event_loop = EventLoop::new();

    let (mon_pos, mon_size) = event_loop
        .primary_monitor()
        .map(|m| {
            let scale = m.scale_factor();
            let p: LogicalPosition<i32> = m.position().to_logical(scale);
            let s: LogicalSize<u32> = m.size().to_logical(scale);
            ((p.x, p.y), (s.width, s.height))
        })
        .unwrap_or(((0, 0), (1440, 900)));

    let (x, y, width, height) = compute_mini_app_bounds(mon_pos, mon_size, mon_pos, mon_size);

    let window = match WindowBuilder::new()
        .with_title(popup_title)
        .with_inner_size(LogicalSize::new(width, height))
        .with_min_inner_size(LogicalSize::new(380u32, 540u32))
        .with_position(LogicalPosition::new(x, y))
        .with_window_icon(load_tao_icon_for_variant(icon_key))
        .build(&event_loop)
    {
        Ok(win) => win,
        Err(e) => {
            error!("Failed to create mini app popup window: {:?}", e);
            return 1;
        }
    };

    let webview = match WebViewBuilder::new()
        .with_url(target_url)
        .with_background_color((248, 250, 252, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_navigation_handler(|nav_url: String| {
            if is_allowed_mini_app_navigation(&nav_url) {
                return true;
            }
            if is_external_openable_scheme(&nav_url) {
                info!("Mini app opening external link in default browser: {}", nav_url);
                let _ = open::that(&nav_url);
            }
            false
        })
        .with_new_window_req_handler(|new_url: String, _features| {
            if new_url.trim().eq_ignore_ascii_case("about:blank")
                || is_allowed_mini_app_navigation(&new_url)
            {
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
            error!("Failed to create mini app WebView: {:?}", err);
            handle_webview_failure(&err);
            let _ = open::that(target_url);
            return 1;
        }
    };

    let mut webview_opt = Some(webview);
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                present_tao_window(&window);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                // Drop WebView before HWND destruction so WebView2 detaches cleanly.
                drop(webview_opt.take());
                *control_flow = ControlFlow::ExitWithCode(0);
            }
            _ => {}
        }
    });
}

/// Parent-process helper: spawn an independent `--mini-app` child process.
pub fn spawn_mini_app(
    url: &str,
    title: Option<&str>,
    icon_variant: Option<&str>,
) -> Result<(), String> {
    let target_url = url.trim();
    if !is_allowed_mini_app_url(target_url) {
        return Err(format!("Rejected unauthorized mini app URL: {url}"));
    }

    let exe = std::env::current_exe()
        .map_err(|e| format!("Failed to locate current executable: {e}"))?;

    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--mini-app").arg(target_url);
    if let Some(t) = title.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg("--title").arg(t);
    }
    if let Some(v) = icon_variant.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg("--icon").arg(normalize_icon_variant(v));
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW prevents a stray console flash in debug builds while still showing GUI windows.
        cmd.creation_flags(0x0800_0000);
    }

    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to launch mini app process: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mini_app_entry_url_allows_only_exact_attendance_https_host() {
        assert!(is_allowed_mini_app_url("https://attendance.thk-hd-hn.vn/"));
        assert!(is_allowed_mini_app_url(
            "https://attendance.thk-hd-hn.vn/requests?tab=leave"
        ));
        assert!(is_allowed_mini_app_url("HTTPS://ATTENDANCE.THK-HD-HN.VN/"));
        assert!(!is_allowed_mini_app_url("http://attendance.thk-hd-hn.vn/"));
        assert!(!is_allowed_mini_app_url(
            "https://attendance.thk-hd-hn.vn.evil.test/"
        ));
        assert!(!is_allowed_mini_app_url(
            "https://attendance.thk-hd-hn.vn@evil.test/"
        ));
        assert!(!is_allowed_mini_app_url(
            "https://evil.test/?https://attendance.thk-hd-hn.vn/"
        ));
        assert!(!is_allowed_mini_app_url(
            "https://sub.attendance.thk-hd-hn.vn/"
        ));
        assert!(!is_allowed_mini_app_url("javascript:alert(1)"));
        assert!(!is_allowed_mini_app_url("file:///attendance.thk-hd-hn.vn"));
        assert!(!is_allowed_mini_app_url(""));
    }

    #[test]
    fn mini_app_navigation_allows_thk_and_sso_but_rejects_foreign_hosts() {
        assert!(is_allowed_mini_app_navigation(
            "https://attendance.thk-hd-hn.vn/auth/google/callback"
        ));
        assert!(is_allowed_mini_app_navigation(
            "https://api.thk-hd-hn.vn/v1/auth"
        ));
        assert!(is_allowed_mini_app_navigation(
            "https://accounts.google.com/o/oauth2/v2/auth"
        ));
        assert!(is_allowed_mini_app_navigation(
            "https://accounts.youtube.com/accounts/SetSID"
        ));
        assert!(is_allowed_mini_app_navigation("about:blank"));
        assert!(!is_allowed_mini_app_navigation(
            "https://google.com.evil.test/"
        ));
        assert!(!is_allowed_mini_app_navigation("https://evil.test/"));
        assert!(!is_allowed_mini_app_navigation(
            "http://attendance.thk-hd-hn.vn/"
        ));
    }

    #[test]
    fn mini_app_bounds_center_over_main_window_and_clamp_to_small_screens() {
        assert_eq!(
            compute_mini_app_bounds((100, 50), (1200, 800), (0, 0), (1920, 1080)),
            (430, 60, 540, 780)
        );
        // Small 1366x768 laptop screen clamps height cleanly inside monitor.
        let (x, y, w, h) = compute_mini_app_bounds((0, 0), (1366, 768), (0, 0), (1366, 768));
        assert_eq!(w, 540);
        assert_eq!(h, 688);
        assert!(x >= 0 && y >= 0 && x + w as i32 <= 1366 && y + h as i32 <= 768);
    }

    #[test]
    fn ipc_message_deserializes_open_mini_app() {
        let parsed: crate::app::IpcMessage = serde_json::from_str(
            r#"{"type":"OpenMiniApp","payload":{"url":"https://attendance.thk-hd-hn.vn/","title":"THK Quick Leave"}}"#,
        )
        .expect("OpenMiniApp IPC should parse");
        match parsed {
            crate::app::IpcMessage::OpenMiniApp { url, title } => {
                assert_eq!(url, "https://attendance.thk-hd-hn.vn/");
                assert_eq!(title.as_deref(), Some("THK Quick Leave"));
            }
            other => panic!("Unexpected IPC variant: {:?}", other),
        }
    }

    #[test]
    fn parse_mini_app_args_extracts_url_title_and_icon() {
        let args = vec![
            "chatwork.exe".into(),
            "--mini-app".into(),
            "https://attendance.thk-hd-hn.vn/".into(),
            "--title".into(),
            "THK Quick Leave".into(),
            "--icon".into(),
            "dog".into(),
        ];
        assert_eq!(
            parse_mini_app_args(&args),
            Some((
                "https://attendance.thk-hd-hn.vn/".into(),
                Some("THK Quick Leave".into()),
                Some("dog".into()),
            ))
        );
        assert!(spawn_mini_app("https://evil.example/", None, None).is_err());
    }
}
