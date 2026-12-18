// src/notification.rs - Desktop notifications (Windows Toast WinRT + macOS UserNotifications/notify-rust)
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tao::event_loop::EventLoopProxy;
use tracing::info;
#[cfg(windows)]
use tracing::warn;

use crate::app::{HostEvent, HostEventSender};
use crate::UserEvent;

pub type NotificationCallback = Arc<dyn Fn(Option<String>, Option<String>, bool) + Send + Sync>;

const EMBEDDED_ICON_ORIGINAL_PNG: &[u8] = include_bytes!("../assets/thk.png");
const EMBEDDED_ICON_SIGNATURE_PNG: &[u8] = include_bytes!("../assets/thk_signature.png");
const EMBEDDED_ICON_DOG_PNG: &[u8] = include_bytes!("../assets/thk_dog.png");

const MAX_LOCAL_AVATAR_BYTES: u64 = 5 * 1024 * 1024;

static AUMID_REGISTERED: AtomicBool = AtomicBool::new(false);

fn candidate_assets_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(mut exe_dir) = std::env::current_exe() {
        exe_dir.pop();
        dirs.push(exe_dir.join("assets"));
        // Inside macOS .app bundle: Contents/MacOS/chatwork -> Contents/Resources[/assets]
        if let Some(contents_dir) = exe_dir.parent() {
            let resources = contents_dir.join("Resources");
            dirs.push(resources.join("assets"));
            dirs.push(resources);
        }
    }
    dirs
}

fn canonical_variant_key(variant: &str) -> &'static str {
    let lower = variant.trim().to_ascii_lowercase();
    if lower.contains("sig") {
        "thk_signature"
    } else if lower.contains("dog") || lower == "mascot" {
        "thk_dog"
    } else {
        "thk"
    }
}

fn embedded_png_for_variant(variant: &str) -> &'static [u8] {
    match canonical_variant_key(variant) {
        "thk_signature" => EMBEDDED_ICON_SIGNATURE_PNG,
        "thk_dog" => EMBEDDED_ICON_DOG_PNG,
        _ => EMBEDDED_ICON_ORIGINAL_PNG,
    }
}

/// Strip Windows verbatim path prefixes (`\\?\` and `\\?\UNC\`) so Registry `IconUri`
/// and WinRT Toast XML `file:///` URIs always receive normal absolute paths.
fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(normal) = text.strip_prefix(r"\\?\") {
        PathBuf::from(normal)
    } else {
        path.to_path_buf()
    }
}

/// Ensure the embedded app icon PNG exists on disk inside the app cache directory
/// (covers dev builds / portable launches where `assets/` is not adjacent to the binary).
fn ensure_materialized_app_icon_png(variant: &str) -> Option<PathBuf> {
    let base = dirs::cache_dir()
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("THK-Chat").join("app-icons");
    std::fs::create_dir_all(&dir).ok()?;
    let key = canonical_variant_key(variant);
    let bytes = embedded_png_for_variant(variant);
    let path = dir.join(format!("{key}.png"));
    let needs_write = std::fs::metadata(&path)
        .map(|m| m.len() != bytes.len() as u64)
        .unwrap_or(true);
    if needs_write {
        std::fs::write(&path, bytes).ok()?;
    }
    Some(strip_verbatim_prefix(&path))
}

fn get_icon_paths_for_variant(variant: &str) -> (PathBuf, PathBuf) {
    let key = canonical_variant_key(variant);
    let ico_name = format!("{key}.ico");
    let png_name = format!("{key}.png");

    for dir in candidate_assets_dirs() {
        let ico = strip_verbatim_prefix(&dir.join(&ico_name));
        let png = strip_verbatim_prefix(&dir.join(&png_name));
        if png.is_file() || ico.is_file() {
            return (ico, png);
        }
    }

    if let Some(materialized_png) = ensure_materialized_app_icon_png(variant) {
        return (materialized_png.clone(), materialized_png);
    }

    let mut fallback = std::env::current_exe().unwrap_or_default();
    fallback.pop();
    let assets = strip_verbatim_prefix(&fallback.join("assets"));
    (assets.join(ico_name), assets.join(png_name))
}

#[cfg(windows)]
pub fn get_icon_string_for_variant(variant: &str) -> String {
    let (ico, png) = get_icon_paths_for_variant(variant);
    if png.is_file() {
        png.to_string_lossy().to_string()
    } else if ico.is_file() {
        ico.to_string_lossy().to_string()
    } else {
        let (fallback_ico, fallback_png) = get_icon_paths_for_variant("original");
        if fallback_png.is_file() {
            fallback_png.to_string_lossy().to_string()
        } else if fallback_ico.is_file() {
            fallback_ico.to_string_lossy().to_string()
        } else {
            strip_verbatim_prefix(&std::env::current_exe().unwrap_or_default())
                .to_string_lossy()
                .to_string()
        }
    }
}

#[cfg(windows)]
pub fn update_app_icon_registry(variant: &str) {
    unsafe {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::Registry::*;

        let subkey: Vec<u16> = OsStr::new("Software\\Classes\\AppUserModelId\\THK")
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_WRITE,
            &mut hkey,
        ) == 0
            && !hkey.is_null()
        {
            let icon_str = get_icon_string_for_variant(variant);
            let icon_uri: Vec<u16> = OsStr::new(&icon_str)
                .encode_wide()
                .chain(Some(0))
                .collect();
            let icon_key: Vec<u16> = OsStr::new("IconUri").encode_wide().chain(Some(0)).collect();
            let _ = RegSetValueExW(
                hkey,
                icon_key.as_ptr(),
                0,
                REG_SZ,
                icon_uri.as_ptr() as *const u8,
                (icon_uri.len() * 2) as u32,
            );
            let _ = RegCloseKey(hkey);
            info!(
                "Updated Windows notification registry IconUri for variant '{}' -> {}",
                variant, icon_str
            );
        } else {
            register_app_user_model_id_for_variant(variant);
        }
    }
}

/// Register AppUserModelID (Windows) or bundle identifier (macOS) for desktop notifications.
pub fn register_app_user_model_id_for_variant(variant: &str) {
    #[cfg(windows)]
    unsafe {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::Registry::*;

        // 1. Explicitly associate current process with "THK" AUMID
        let app_id_wide: Vec<u16> = OsStr::new("THK").encode_wide().chain(Some(0)).collect();
        let hr = windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(
            app_id_wide.as_ptr(),
        );
        if hr != 0 {
            warn!(
                "SetCurrentProcessExplicitAppUserModelID('THK') returned HRESULT {:#x}",
                hr
            );
        }

        // 2. Ensure HKCU\Software\Classes\AppUserModelId\THK exists with DisplayName, IconUri,
        //    IconBackgroundColor, and ShowInSettings.
        let subkey: Vec<u16> = OsStr::new("Software\\Classes\\AppUserModelId\\THK")
            .encode_wide()
            .chain(Some(0))
            .collect();

        let mut hkey: HKEY = std::ptr::null_mut();
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            std::ptr::null_mut(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null_mut(),
            &mut hkey,
            std::ptr::null_mut(),
        );

        if status == 0 && !hkey.is_null() {
            let display_name: Vec<u16> = OsStr::new(crate::app::APP_NAME)
                .encode_wide()
                .chain(Some(0))
                .collect();
            let name_key: Vec<u16> = OsStr::new("DisplayName")
                .encode_wide()
                .chain(Some(0))
                .collect();
            let _ = RegSetValueExW(
                hkey,
                name_key.as_ptr(),
                0,
                REG_SZ,
                display_name.as_ptr() as *const u8,
                (display_name.len() * 2) as u32,
            );

            // IconUri (always a real PNG/ICO file on disk)
            let icon_str = get_icon_string_for_variant(variant);
            let icon_uri: Vec<u16> = OsStr::new(&icon_str)
                .encode_wide()
                .chain(Some(0))
                .collect();
            let icon_key: Vec<u16> = OsStr::new("IconUri").encode_wide().chain(Some(0)).collect();
            let _ = RegSetValueExW(
                hkey,
                icon_key.as_ptr(),
                0,
                REG_SZ,
                icon_uri.as_ptr() as *const u8,
                (icon_uri.len() * 2) as u32,
            );

            // IconBackgroundColor = "0" (matches installer.nsi)
            let bg_key: Vec<u16> = OsStr::new("IconBackgroundColor")
                .encode_wide()
                .chain(Some(0))
                .collect();
            let bg_val: Vec<u16> = OsStr::new("0").encode_wide().chain(Some(0)).collect();
            let _ = RegSetValueExW(
                hkey,
                bg_key.as_ptr(),
                0,
                REG_SZ,
                bg_val.as_ptr() as *const u8,
                (bg_val.len() * 2) as u32,
            );

            let show_key: Vec<u16> = OsStr::new("ShowInSettings")
                .encode_wide()
                .chain(Some(0))
                .collect();
            let show_val: u32 = 1;
            let _ = RegSetValueExW(
                hkey,
                show_key.as_ptr(),
                0,
                REG_DWORD,
                &show_val as *const u32 as *const u8,
                4,
            );

            let _ = RegCloseKey(hkey);
            AUMID_REGISTERED.store(true, Ordering::Release);
            info!(
                "Registered Windows AUMID 'THK' (DisplayName='{}', IconUri='{}')",
                crate::app::APP_NAME,
                icon_str
            );
        } else {
            warn!(
                "Failed to create HKCU\\Software\\Classes\\AppUserModelId\\THK (status={})",
                status
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = variant;
        if !AUMID_REGISTERED.swap(true, Ordering::AcqRel) {
            info!(
                "macOS notifications configured to use native UserNotifications.framework (bundle '{}')",
                "com.thk.chat"
            );
        }
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = variant;
        AUMID_REGISTERED.store(true, Ordering::Release);
    }
}

/// Remove characters forbidden by XML 1.0 (e.g., NUL and ASCII control chars other than
/// `\t`, `\n`, `\r`) so WinRT `XmlDocument::SetInnerText` never rejects a notification.
fn sanitize_toast_text(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|&ch| {
            !matches!(ch, '\u{FFFE}' | '\u{FFFF}')
                && (ch >= '\u{20}' || matches!(ch, '\t' | '\n' | '\r'))
        })
        .take(max_chars)
        .collect()
}

/// Show a desktop notification wired to the Native Iced UI `HostEvent` channel.
///
/// Spawns a lightweight background thread for avatar preparation and toast dispatch so
/// it never blocks the Iced UI thread. `icon` may be:
/// - a local image file path (including `MediaCache` `.bin`/`.webp`/`.png`/`.jpg` files),
/// - a trusted Chatwork `https://` avatar URL, or
/// - `None` (falls back cleanly to the active app icon variant).
///
/// Clicking the notification emits `HostEvent::ShowWindow` followed by
/// `HostEvent::NavigateTarget(target)` (when `target` is non-empty).
pub fn show_notification_host(
    title: &str,
    body: &str,
    sender: HostEventSender,
    unread_count: u32,
    id: Option<String>,
    target: Option<String>,
    icon: Option<&str>,
    app_icon: Option<&str>,
) {
    #[cfg(target_os = "macos")]
    init_macos_notifications(sender.clone());

    let title = title.to_string();
    let body = body.to_string();
    let icon = icon.map(str::to_string);
    let app_icon = app_icon.map(str::to_string);

    let on_interaction = build_host_interaction_callback(sender);

    std::thread::spawn(move || {
        show_notification_with_callback(
            &title,
            &body,
            Some(on_interaction),
            unread_count,
            id,
            target,
            icon.as_deref(),
            app_icon.as_deref(),
        );
    });
}

fn build_host_interaction_callback(sender: HostEventSender) -> NotificationCallback {
    Arc::new(move |_id, target, activated| {
        if activated {
            let _ = sender.send(HostEvent::ShowWindow);
            if let Some(clean_target) = target
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
            {
                let _ = sender.send(HostEvent::NavigateTarget(clean_target));
            }
        }
    })
}

/// Show a desktop notification (preserved for `--legacy-webview` using `tao::event_loop::EventLoopProxy`).
pub fn show_notification(
    title: &str,
    body: &str,
    proxy: Option<EventLoopProxy<UserEvent>>,
    unread_count: u32,
    id: Option<String>,
    target: Option<String>,
    icon: Option<&str>,
    app_icon: Option<&str>,
) {
    let on_interaction: Option<NotificationCallback> = proxy.map(|proxy| {
        Arc::new(move |id, target, activated| {
            let _ = proxy.send_event(UserEvent::NotificationInteraction {
                id,
                target,
                activated,
            });
        }) as NotificationCallback
    });

    show_notification_with_callback(
        title,
        body,
        on_interaction,
        unread_count,
        id,
        target,
        icon,
        app_icon,
    );
}

/// Core unified desktop notification dispatcher supporting arbitrary interaction callbacks.
pub fn show_notification_with_callback(
    title: &str,
    body: &str,
    on_interaction: Option<NotificationCallback>,
    unread_count: u32,
    id: Option<String>,
    target: Option<String>,
    icon: Option<&str>,
    app_icon: Option<&str>,
) {
    info!(
        "Notification: {} - {} (unread: {}, icon: {:?}, app_icon: {:?})",
        title, body, unread_count, icon, app_icon
    );

    let display_title = if title.trim().is_empty() {
        if unread_count > 0 {
            format!("[{}] {}", unread_count, crate::app::APP_NAME)
        } else {
            crate::app::APP_NAME.to_string()
        }
    } else if unread_count > 0 && !title.starts_with('[') {
        format!("[{}] {}", unread_count, title)
    } else {
        title.to_string()
    };
    let safe_title = sanitize_toast_text(&display_title, 100);
    let safe_body_raw = sanitize_toast_text(body, 500);
    let safe_body = if safe_body_raw.trim().is_empty() {
        "Tin nhắn mới".to_string()
    } else {
        safe_body_raw
    };

    let icon_to_use = resolve_notification_icon(icon, app_icon);

    #[cfg(windows)]
    {
        if !AUMID_REGISTERED.load(Ordering::Acquire) {
            register_app_user_model_id_for_variant(app_icon.unwrap_or("original"));
        }
        dispatch_windows_toast(WindowsToastJob {
            safe_title,
            safe_body,
            icon_to_use,
            on_interaction,
            id,
            target,
        });
    }
    #[cfg(target_os = "macos")]
    {
        let _ = on_interaction;
        if !AUMID_REGISTERED.load(Ordering::Acquire) {
            register_app_user_model_id_for_variant(app_icon.unwrap_or("original"));
        }
        macos_un::deliver_notification(
            &safe_title,
            &safe_body,
            id.as_deref(),
            target.as_deref(),
            &icon_to_use,
        );
    }

    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = (on_interaction, id, target);
        let mut noti = notify_rust::Notification::new();
        noti.appname(crate::app::APP_NAME)
            .summary(&safe_title)
            .body(&safe_body);
        if !icon_to_use.is_empty() {
            noti.icon(&icon_to_use);
        }
        let _ = noti.show();
    }
}

fn notification_avatar_cache_dir() -> Option<PathBuf> {
    let base = dirs::cache_dir()
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("THK-Chat").join("notification-avatars");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn cache_avatar_bytes_in_dir(dir: &Path, key: &str, bytes: &[u8]) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};

    if bytes.is_empty() || bytes.len() as u64 > MAX_LOCAL_AVATAR_BYTES {
        return None;
    }
    // Reject obvious HTML/JSON/XML error payloads immediately.
    let trimmed = bytes.iter().copied().skip_while(|b| b.is_ascii_whitespace()).next()?;
    if trimmed == b'<' || trimmed == b'{' || trimmed == b'[' {
        return None;
    }

    let mut hash = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hash);
    let stem = format!("{:016x}", hash.finish());

    if let Some(ext) = avatar_image_extension(bytes) {
        let path = strip_verbatim_prefix(&dir.join(format!("{stem}.{ext}")));
        let needs_write = std::fs::metadata(&path)
            .map(|m| m.len() != bytes.len() as u64)
            .unwrap_or(true);
        if needs_write {
            std::fs::write(&path, bytes).ok()?;
        }
        return Some(path);
    }

    // Fallback for WebP / BMP / ICO: decode with `image` crate and transcode to PNG for Windows Toast.
    let decoded = image::load_from_memory(bytes).ok()?;
    let path = strip_verbatim_prefix(&dir.join(format!("{stem}.png")));
    if !path.is_file() {
        let mut png_out = std::io::Cursor::new(Vec::new());
        decoded
            .write_to(&mut png_out, image::ImageFormat::Png)
            .ok()?;
        std::fs::write(&path, png_out.into_inner()).ok()?;
    }
    Some(path)
}

/// Validate a local image path for OS notification icon / contentImage:
/// - Strips `\\?\` verbatim prefixes
/// - Rejects missing, empty, oversized, or non-image (e.g., HTML error) files
/// - Materializes `.bin`/extensionless `MediaCache` files or WebP/BMP/ICO files as `.png`/`.jpg`/`.gif`
#[cfg(any(windows, target_os = "macos", test))]
fn prepare_local_toast_image(raw_path: &str, cache_dir: Option<&Path>) -> Option<PathBuf> {
    let clean = strip_verbatim_prefix(Path::new(raw_path));
    let meta = std::fs::metadata(&clean).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_LOCAL_AVATAR_BYTES {
        return None;
    }
    let bytes = std::fs::read(&clean).ok()?;
    if let Some(ext) = avatar_image_extension(&bytes) {
        let has_matching_ext = clean
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| {
                let lower = e.to_ascii_lowercase();
                lower == ext || (ext == "jpg" && lower == "jpeg")
            })
            .unwrap_or(false);
        if has_matching_ext && clean.is_absolute() {
            return Some(clean);
        }
    }
    let owned_dir;
    let dir = match cache_dir {
        Some(d) => d,
        None => {
            owned_dir = notification_avatar_cache_dir()?;
            &owned_dir
        }
    };
    cache_avatar_bytes_in_dir(dir, &clean.to_string_lossy(), &bytes)
}

fn resolve_notification_icon(icon: Option<&str>, app_icon: Option<&str>) -> String {
    if let Some(ic) = icon {
        let trimmed = ic.trim();
        if !trimmed.is_empty() {
            #[cfg(any(windows, target_os = "macos"))]
            {
                if trimmed.starts_with("https://") {
                    if let Some(path) = cache_notification_avatar(trimmed) {
                        return path.to_string_lossy().into_owned();
                    }
                } else if !trimmed.starts_with("http://") {
                    if let Some(valid_local) = prepare_local_toast_image(trimmed, None) {
                        return valid_local.to_string_lossy().into_owned();
                    }
                }
            }
            #[cfg(all(not(windows), not(target_os = "macos")))]
            {
                if Path::new(trimmed).is_file() {
                    return trimmed.to_string();
                }
            }
        }
    }

    let variant = app_icon.unwrap_or("original");
    let (ico, png) = get_icon_paths_for_variant(variant);
    if png.is_file() {
        png.to_string_lossy().to_string()
    } else if ico.is_file() {
        #[cfg(any(windows, target_os = "macos"))]
        {
            if let Some(valid_png) = prepare_local_toast_image(&ico.to_string_lossy(), None) {
                return valid_png.to_string_lossy().into_owned();
            }
        }
        ico.to_string_lossy().to_string()
    } else {
        let (fallback_ico, fallback_png) = get_icon_paths_for_variant("original");
        if fallback_png.is_file() {
            fallback_png.to_string_lossy().to_string()
        } else if fallback_ico.is_file() {
            fallback_ico.to_string_lossy().to_string()
        } else {
            String::new()
        }
    }
}

#[cfg(any(windows, target_os = "macos", test))]
fn is_avatar_url(address: &str) -> bool {
    let Ok(uri) = address.parse::<wry::http::Uri>() else {
        return false;
    };
    let Some(host) = uri.host().map(str::to_ascii_lowercase) else {
        return false;
    };
    uri.scheme_str() == Some("https")
        && ["chatwork.com", "kcw.kddi.ne.jp", "kcw.kddi.com"]
            .iter()
            .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
}

fn avatar_image_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else {
        None
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn cache_notification_avatar(address: &str) -> Option<PathBuf> {
    use std::{
        fs,
        hash::{Hash, Hasher},
        process::{Command, Stdio},
        sync::atomic::{AtomicU64, Ordering},
        time::Duration,
    };
    if address.len() > 8192 || !is_avatar_url(address) {
        return None;
    }
    let directory = notification_avatar_cache_dir()?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    address.hash(&mut hash);
    let stem = format!("{:016x}", hash.finish());
    for extension in ["png", "jpg", "gif"] {
        let path = directory.join(format!("{stem}.{extension}"));
        if fs::metadata(&path)
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age < Duration::from_secs(86400))
        {
            return Some(strip_verbatim_prefix(&path));
        }
    }
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let pending = directory.join(format!(
        "{stem}-{}-{}.part",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut cmd = if cfg!(windows) {
            Command::new("C:\\Windows\\System32\\curl.exe")
        } else {
            Command::new("/usr/bin/curl")
        };
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let status = cmd
            .args([
                "--silent",
                "--fail",
                "--location",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--connect-timeout",
                "2",
                "--max-time",
                "3",
                "--max-filesize",
                "1048576",
                "--output",
            ])
            .arg(&pending)
            .arg(address)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .ok()?;
        if !status.success() || fs::metadata(&pending).ok()?.len() > 1_048_576 {
            return None;
        }
        let bytes = fs::read(&pending).ok()?;
        let path = cache_avatar_bytes_in_dir(&directory, address, &bytes)?;
        // Keep files for notification history, and expire only this cache's old images.
        for entry in fs::read_dir(&directory).ok()?.flatten() {
            let expired = entry
                .metadata()
                .ok()
                .filter(|metadata| metadata.is_file())
                .and_then(|metadata| metadata.modified().ok())
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age > Duration::from_secs(7 * 86400));
            if expired {
                let _ = fs::remove_file(entry.path());
            }
        }
        Some(path)
    })();
    let _ = fs::remove_file(&pending);
    result
}

/// Return `true` iff `exe_path` resides inside a standard macOS `.app` bundle
/// (`<Name>.app/Contents/MacOS/<binary>`). Calling `UNUserNotificationCenter`
/// outside a `.app` bundle (e.g. `cargo test` or bare `cargo run` binary) throws
/// `NSInternalInconsistencyException` (`SIGABRT`).
#[cfg(any(target_os = "macos", test))]
fn is_app_bundle_exe_path(exe_path: &Path) -> bool {
    let Some(macos_dir) = exe_path.parent() else {
        return false;
    };
    if macos_dir.file_name().and_then(|n| n.to_str()) != Some("MacOS") {
        return false;
    }
    let Some(contents_dir) = macos_dir.parent() else {
        return false;
    };
    if contents_dir.file_name().and_then(|n| n.to_str()) != Some("Contents") {
        return false;
    }
    let Some(bundle_dir) = contents_dir.parent() else {
        return false;
    };
    bundle_dir
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("app"))
}

/// Build injection-safe `/usr/bin/osascript` argv arguments for fallback notifications
/// when running as a bare macOS development binary outside a `.app` bundle.
#[cfg(any(target_os = "macos", test))]
fn build_osascript_notification_args(title: &str, body: &str) -> Vec<String> {
    vec![
        "-e".to_string(),
        "on run argv\n  display notification (item 2 of argv) with title (item 1 of argv) sound name \"default\"\nend run".to_string(),
        "--".to_string(),
        title.to_string(),
        body.to_string(),
    ]
}

/// Initialize native macOS `UserNotifications.framework` (`UNUserNotificationCenter`)
/// delegate, foreground banner presentation, click-to-jump routing, and permission prompt.
///
/// Safe no-op outside a `.app` bundle or before `NSApp` is initialized (never traps
/// headless `cargo test` runners). Safe to call multiple times (idempotent).
#[cfg(target_os = "macos")]
pub fn init_macos_notifications(sender: HostEventSender) {
    macos_un::store_host_sender(sender);
    if macos_un::ensure_initialized() {
        AUMID_REGISTERED.store(true, Ordering::Release);
    }
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
mod macos_un {
    use std::ffi::{c_int, c_ulong, c_void, CStr};
    use std::path::Path;
    use std::ptr;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Once, OnceLock, RwLock};

    use objc::declare::ClassDecl;
    use objc::runtime::{Class, Object, Sel, BOOL, YES};
    use objc::{msg_send, sel, sel_impl};
    use tracing::{info, warn};

    use crate::app::{HostEvent, HostEventSender};

    #[link(name = "AppKit", kind = "framework")]
    extern "C" {
        static NSApp: *mut Object;
    }

    #[link(name = "UserNotifications", kind = "framework")]
    extern "C" {
        static UNNotificationDismissActionIdentifier: *mut Object;
    }

    #[repr(C)]
    struct OpaqueClass {
        _private: [u8; 0],
    }

    extern "C" {
        static _NSConcreteGlobalBlock: OpaqueClass;
    }

    #[repr(C)]
    struct BlockDescriptor {
        reserved: c_ulong,
        size: c_ulong,
    }

    #[repr(C)]
    struct GlobalBlock {
        isa: *const OpaqueClass,
        flags: c_int,
        reserved: c_int,
        invoke: *const c_void,
        descriptor: *const BlockDescriptor,
    }

    unsafe impl Sync for GlobalBlock {}

    #[repr(C)]
    struct BlockLiteral {
        isa: *const c_void,
        flags: c_int,
        reserved: c_int,
        invoke: *const c_void,
        descriptor: *const c_void,
    }

    const BLOCK_IS_GLOBAL: c_int = 1 << 28;
    const BLOCK_HAS_DESCRIPTOR: c_int = 1 << 29;

    // UNAuthorizationOptionBadge (1<<0) | Sound (1<<1) | Alert (1<<2)
    const UN_AUTH_OPTIONS: usize = 0x07;
    // UNNotificationPresentationOptionSound (1<<1) | List (1<<3) | Banner (1<<4)
    const UN_PRESENTATION_OPTIONS: usize = (1 << 1) | (1 << 3) | (1 << 4);
    const NS_UTF8_STRING_ENCODING: usize = 4;

    static GLOBAL_BLOCK_DESCRIPTOR: BlockDescriptor = BlockDescriptor {
        reserved: 0,
        size: std::mem::size_of::<GlobalBlock>() as c_ulong,
    };

    static AUTH_GLOBAL_BLOCK: GlobalBlock = GlobalBlock {
        isa: ptr::addr_of!(_NSConcreteGlobalBlock),
        flags: BLOCK_IS_GLOBAL | BLOCK_HAS_DESCRIPTOR,
        reserved: 0,
        invoke: auth_completion_invoke as *const c_void,
        descriptor: &GLOBAL_BLOCK_DESCRIPTOR,
    };

    static ADD_GLOBAL_BLOCK: GlobalBlock = GlobalBlock {
        isa: ptr::addr_of!(_NSConcreteGlobalBlock),
        flags: BLOCK_IS_GLOBAL | BLOCK_HAS_DESCRIPTOR,
        reserved: 0,
        invoke: add_request_completion_invoke as *const c_void,
        descriptor: &GLOBAL_BLOCK_DESCRIPTOR,
    };

    static HOST_SENDER: OnceLock<RwLock<Option<HostEventSender>>> = OnceLock::new();
    static DELEGATE_PTR: OnceLock<usize> = OnceLock::new();
    static AUTH_REQUESTED: Once = Once::new();
    static REQUEST_SEQ: AtomicU64 = AtomicU64::new(1);

    pub(super) fn store_host_sender(sender: HostEventSender) {
        let slot = HOST_SENDER.get_or_init(|| RwLock::new(None));
        if let Ok(mut guard) = slot.write() {
            *guard = Some(sender);
        }
    }

    fn is_running_in_macos_app_bundle() -> bool {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        if !super::is_app_bundle_exe_path(&exe) {
            return false;
        }
        unsafe { !NSApp.is_null() }
    }

    unsafe fn with_autorelease_pool<R>(f: impl FnOnce() -> R) -> R {
        let pool: *mut Object = Class::get("NSAutoreleasePool")
            .map(|cls| msg_send![cls, new])
            .unwrap_or(ptr::null_mut());
        let out = f();
        if !pool.is_null() {
            let _: () = msg_send![pool, drain];
        }
        out
    }

    unsafe fn ns_string_from_str(s: &str) -> *mut Object {
        let Some(cls) = Class::get("NSString") else {
            return ptr::null_mut();
        };
        let alloc: *mut Object = msg_send![cls, alloc];
        if alloc.is_null() {
            return ptr::null_mut();
        }
        let ns: *mut Object = msg_send![
            alloc,
            initWithBytes: s.as_ptr() as *const c_void
            length: s.len()
            encoding: NS_UTF8_STRING_ENCODING
        ];
        if ns.is_null() {
            return ptr::null_mut();
        }
        msg_send![ns, autorelease]
    }

    unsafe fn ns_string_to_rust(ns: *mut Object) -> Option<String> {
        if ns.is_null() {
            return None;
        }
        let Some(str_cls) = Class::get("NSString") else {
            return None;
        };
        let is_string: BOOL = msg_send![ns, isKindOfClass: str_cls];
        if is_string != YES {
            return None;
        }
        let utf8: *const std::os::raw::c_char = msg_send![ns, UTF8String];
        if utf8.is_null() {
            return None;
        }
        Some(CStr::from_ptr(utf8).to_string_lossy().into_owned())
    }

    unsafe fn ns_object_description(obj: *mut Object) -> String {
        if obj.is_null() {
            return String::new();
        }
        let desc: *mut Object = msg_send![obj, localizedDescription];
        if let Some(text) = ns_string_to_rust(desc) {
            return text;
        }
        let fallback: *mut Object = msg_send![obj, description];
        ns_string_to_rust(fallback).unwrap_or_default()
    }

    unsafe extern "C" fn auth_completion_invoke(
        _block: *mut GlobalBlock,
        granted: BOOL,
        error: *mut Object,
    ) {
        with_autorelease_pool(|| {
            if !error.is_null() {
                warn!(
                    "macOS UNUserNotificationCenter authorization error: {}",
                    ns_object_description(error)
                );
            } else {
                info!(
                    "macOS UNUserNotificationCenter authorization completed (granted={})",
                    granted == YES
                );
            }
        });
    }

    unsafe extern "C" fn add_request_completion_invoke(
        _block: *mut GlobalBlock,
        error: *mut Object,
    ) {
        with_autorelease_pool(|| {
            if !error.is_null() {
                warn!(
                    "macOS UNUserNotificationCenter addNotificationRequest error: {}",
                    ns_object_description(error)
                );
            }
        });
    }

    extern "C" fn will_present_notification(
        _this: &Object,
        _cmd: Sel,
        _center: *mut Object,
        _notification: *mut Object,
        completion_handler: *mut Object,
    ) {
        if completion_handler.is_null() {
            return;
        }
        unsafe {
            let block = completion_handler as *const BlockLiteral;
            let invoke: unsafe extern "C" fn(*mut Object, usize) =
                std::mem::transmute((*block).invoke);
            invoke(completion_handler, UN_PRESENTATION_OPTIONS);
        }
    }

    extern "C" fn did_receive_notification_response(
        _this: &Object,
        _cmd: Sel,
        _center: *mut Object,
        response: *mut Object,
        completion_handler: *mut Object,
    ) {
        unsafe {
            with_autorelease_pool(|| {
                if !response.is_null() {
                    let action_id: *mut Object = msg_send![response, actionIdentifier];
                    let dismissed: BOOL = if !action_id.is_null()
                        && !UNNotificationDismissActionIdentifier.is_null()
                    {
                        msg_send![action_id, isEqualToString: UNNotificationDismissActionIdentifier]
                    } else {
                        objc::runtime::NO
                    };
                    if dismissed != YES {
                        let notification: *mut Object = msg_send![response, notification];
                        let request: *mut Object = if !notification.is_null() {
                            msg_send![notification, request]
                        } else {
                            ptr::null_mut()
                        };
                        let content: *mut Object = if !request.is_null() {
                            msg_send![request, content]
                        } else {
                            ptr::null_mut()
                        };
                        let user_info: *mut Object = if !content.is_null() {
                            msg_send![content, userInfo]
                        } else {
                            ptr::null_mut()
                        };
                        let target = if !user_info.is_null() {
                            let key = ns_string_from_str("target");
                            let val: *mut Object = msg_send![user_info, objectForKey: key];
                            ns_string_to_rust(val)
                                .map(|t| t.trim().to_string())
                                .filter(|t| !t.is_empty())
                        } else {
                            None
                        };

                        if let Some(slot) = HOST_SENDER.get() {
                            if let Ok(guard) = slot.read() {
                                if let Some(sender) = guard.as_ref() {
                                    let _ = sender.send(HostEvent::ShowWindow);
                                    if let Some(clean_target) = target {
                                        let _ = sender.send(HostEvent::NavigateTarget(clean_target));
                                    }
                                }
                            }
                        }
                    }
                }
            });

            if !completion_handler.is_null() {
                let block = completion_handler as *const BlockLiteral;
                let invoke: unsafe extern "C" fn(*mut Object) =
                    std::mem::transmute((*block).invoke);
                invoke(completion_handler);
            }
        }
    }

    unsafe fn delegate_instance() -> *mut Object {
        let addr = *DELEGATE_PTR.get_or_init(|| {
            let cls: Option<&Class> = Class::get("ThkUserNotificationDelegate").or_else(|| {
                let superclass = Class::get("NSObject")?;
                let mut decl = ClassDecl::new("ThkUserNotificationDelegate", superclass)?;
                decl.add_method(
                    sel!(userNotificationCenter:willPresentNotification:withCompletionHandler:),
                    will_present_notification
                        as extern "C" fn(&Object, Sel, *mut Object, *mut Object, *mut Object),
                );
                decl.add_method(
                    sel!(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:),
                    did_receive_notification_response
                        as extern "C" fn(&Object, Sel, *mut Object, *mut Object, *mut Object),
                );
                Some(decl.register())
            });
            let Some(cls) = cls else {
                return 0;
            };
            let alloc: *mut Object = msg_send![cls, alloc];
            if alloc.is_null() {
                return 0;
            }
            let inst: *mut Object = msg_send![alloc, init];
            inst as usize
        });
        addr as *mut Object
    }

    pub(super) fn ensure_initialized() -> bool {
        if !is_running_in_macos_app_bundle() {
            return false;
        }
        unsafe {
            with_autorelease_pool(|| {
                // Reference framework symbol so `UserNotifications.framework` is linked & loaded.
                let _ = ptr::addr_of!(UNNotificationDismissActionIdentifier);
                let Some(center_cls) = Class::get("UNUserNotificationCenter") else {
                    warn!("UNUserNotificationCenter class unavailable on this macOS runtime");
                    return false;
                };
                let center: *mut Object = msg_send![center_cls, currentNotificationCenter];
                if center.is_null() {
                    return false;
                }
                let delegate = delegate_instance();
                if !delegate.is_null() {
                    let _: () = msg_send![center, setDelegate: delegate];
                }
                AUTH_REQUESTED.call_once(|| {
                    let block_ptr = ptr::addr_of!(AUTH_GLOBAL_BLOCK) as *const Object;
                    let _: () = msg_send![
                        center,
                        requestAuthorizationWithOptions: UN_AUTH_OPTIONS
                        completionHandler: block_ptr
                    ];
                });
                true
            })
        }
    }

    pub(super) fn deliver_notification(
        title: &str,
        body: &str,
        id: Option<&str>,
        target: Option<&str>,
        icon_path: &str,
    ) {
        if ensure_initialized() {
            unsafe {
                with_autorelease_pool(|| {
                    let (Some(center_cls), Some(content_cls), Some(req_cls)) = (
                        Class::get("UNUserNotificationCenter"),
                        Class::get("UNMutableNotificationContent"),
                        Class::get("UNNotificationRequest"),
                    ) else {
                        return;
                    };
                    let center: *mut Object = msg_send![center_cls, currentNotificationCenter];
                    if center.is_null() {
                        return;
                    }
                    let content: *mut Object = msg_send![content_cls, new];
                    if content.is_null() {
                        return;
                    }

                    let ns_title = ns_string_from_str(title);
                    let ns_body = ns_string_from_str(body);
                    let _: () = msg_send![content, setTitle: ns_title];
                    let _: () = msg_send![content, setBody: ns_body];

                    if let Some(sound_cls) = Class::get("UNNotificationSound") {
                        let sound: *mut Object = msg_send![sound_cls, defaultSound];
                        if !sound.is_null() {
                            let _: () = msg_send![content, setSound: sound];
                        }
                    }

                    if let Some(dict_cls) = Class::get("NSMutableDictionary") {
                        let dict: *mut Object = msg_send![dict_cls, new];
                        if !dict.is_null() {
                            if let Some(id_val) = id.filter(|s| !s.trim().is_empty()) {
                                let k = ns_string_from_str("id");
                                let v = ns_string_from_str(id_val);
                                let _: () = msg_send![dict, setObject: v forKey: k];
                            }
                            if let Some(target_val) = target.filter(|s| !s.trim().is_empty()) {
                                let k = ns_string_from_str("target");
                                let v = ns_string_from_str(target_val);
                                let _: () = msg_send![dict, setObject: v forKey: k];
                            }
                            let _: () = msg_send![content, setUserInfo: dict];
                            let _: () = msg_send![dict, release];
                        }
                    }

                    let req_id = format!(
                        "thk-{}-{}",
                        std::process::id(),
                        REQUEST_SEQ.fetch_add(1, Ordering::Relaxed)
                    );

                    // Copy local image to a unique temp path because UNNotificationAttachment
                    // moves the file into the system notification store.
                    if !icon_path.is_empty() && Path::new(icon_path).is_file() {
                        let ext = Path::new(icon_path)
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.to_ascii_lowercase())
                            .filter(|e| matches!(e.as_str(), "png" | "jpg" | "jpeg" | "gif"))
                            .unwrap_or_else(|| "png".to_string());
                        let temp_copy =
                            std::env::temp_dir().join(format!("thk-noti-{req_id}.{ext}"));
                        if std::fs::copy(icon_path, &temp_copy).is_ok() {
                            let mut attached = false;
                            if let (Some(url_cls), Some(att_cls), Some(arr_cls)) = (
                                Class::get("NSURL"),
                                Class::get("UNNotificationAttachment"),
                                Class::get("NSArray"),
                            ) {
                                let ns_path = ns_string_from_str(&temp_copy.to_string_lossy());
                                let file_url: *mut Object =
                                    msg_send![url_cls, fileURLWithPath: ns_path];
                                if !file_url.is_null() {
                                    let att_id = ns_string_from_str(&req_id);
                                    let nil_obj: *mut Object = ptr::null_mut();
                                    let mut err_ptr: *mut Object = ptr::null_mut();
                                    let attachment: *mut Object = msg_send![
                                        att_cls,
                                        attachmentWithIdentifier: att_id
                                        URL: file_url
                                        options: nil_obj
                                        error: (&mut err_ptr as *mut *mut Object) as *mut c_void
                                    ];
                                    if !attachment.is_null() {
                                        let arr: *mut Object =
                                            msg_send![arr_cls, arrayWithObject: attachment];
                                        if !arr.is_null() {
                                            let _: () = msg_send![content, setAttachments: arr];
                                            attached = true;
                                        }
                                    } else if !err_ptr.is_null() {
                                        warn!(
                                            "macOS UNNotificationAttachment failed: {}",
                                            ns_object_description(err_ptr)
                                        );
                                    }
                                }
                            }
                            if !attached {
                                let _ = std::fs::remove_file(&temp_copy);
                            }
                        }
                    }

                    let ns_req_id = ns_string_from_str(&req_id);
                    let nil_trigger: *mut Object = ptr::null_mut();
                    let request: *mut Object = msg_send![
                        req_cls,
                        requestWithIdentifier: ns_req_id
                        content: content
                        trigger: nil_trigger
                    ];
                    if !request.is_null() {
                        let block_ptr = ptr::addr_of!(ADD_GLOBAL_BLOCK) as *const Object;
                        let _: () = msg_send![
                            center,
                            addNotificationRequest: request
                            withCompletionHandler: block_ptr
                        ];
                        info!("macOS UNUserNotificationCenter request queued: {}", title);
                    }
                    let _: () = msg_send![content, release];
                });
            }
            return;
        }

        // Fallback for bare macOS development binaries outside a `.app` bundle.
        use std::process::{Command, Stdio};
        let args = super::build_osascript_notification_args(title, body);
        match Command::new("/usr/bin/osascript")
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(_) => info!("macOS osascript fallback notification dispatched: {}", title),
            Err(err) => warn!("Failed to spawn osascript notification fallback: {}", err),
        }
    }
}

#[cfg(windows)]
struct WindowsToastJob {
    safe_title: String,
    safe_body: String,
    icon_to_use: String,
    on_interaction: Option<NotificationCallback>,
    id: Option<String>,
    target: Option<String>,
}

#[cfg(windows)]
fn should_close_windows_toast(reason: Option<winrt_notification::ToastDismissalReason>) -> bool {
    matches!(
        reason,
        Some(winrt_notification::ToastDismissalReason::UserCanceled)
    )
}

#[cfg(windows)]
fn dispatch_windows_toast(job: WindowsToastJob) {
    use std::collections::VecDeque;
    use std::sync::{mpsc, Mutex, OnceLock};
    use winrt_notification::{Duration, IconCrop, Toast};

    static WORKER: OnceLock<Mutex<mpsc::Sender<WindowsToastJob>>> = OnceLock::new();
    let sender = WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<WindowsToastJob>();
        std::thread::Builder::new()
            .name("thk-winrt-toast".into())
            .spawn(move || {
                unsafe {
                    use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
                    let _ = CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32);
                }
                let mut active_toasts: VecDeque<Toast> = VecDeque::with_capacity(128);
                while let Ok(job) = rx.recv() {
                    let has_valid_icon =
                        !job.icon_to_use.is_empty() && Path::new(&job.icon_to_use).is_file();
                    let build = |app_id: &str, with_avatar: bool| {
                        let mut toast = Toast::new(app_id)
                            .title(&job.safe_title)
                            .text1(&job.safe_body)
                            .add_button("Mở THK-Chat", "open")
                            .duration(Duration::Short);
                        if with_avatar && has_valid_icon {
                            toast = toast.icon(
                                Path::new(&job.icon_to_use),
                                IconCrop::Circular,
                                "Avatar",
                            );
                        }
                        let activate_cb = job.on_interaction.clone();
                        let activate_id = job.id.clone();
                        let activate_target = job.target.clone();
                        toast
                            .on_activated(move |action| {
                                let response = action
                                    .map(notify_rust::NotificationResponse::Action)
                                    .unwrap_or(notify_rust::NotificationResponse::Default);
                                if let Some(cb) = &activate_cb {
                                    cb(
                                        activate_id.clone(),
                                        activate_target.clone(),
                                        is_notification_activation(&response),
                                    );
                                }
                                Ok(())
                            })
                            .on_dismissed({
                                let cb = job.on_interaction.clone();
                                let id = job.id.clone();
                                let target = job.target.clone();
                                move |reason| {
                                    if should_close_windows_toast(reason) {
                                        if let Some(cb) = &cb {
                                            cb(id.clone(), target.clone(), false);
                                        }
                                    }
                                    Ok(())
                                }
                            })
                    };

                    // Multi-tier fallback ladder so Windows toasts are never silently dropped:
                    // 1) THK AUMID + icon -> 2) THK AUMID text-only -> 3) PowerShell AUMID -> 4) notify-rust
                    let shown = {
                        let mut result_toast: Option<Toast> = None;
                        if has_valid_icon {
                            let toast = build("THK", true);
                            match toast.show() {
                                Ok(()) => {
                                    info!(
                                        "Windows toast shown via THK (with icon): {}",
                                        job.safe_title
                                    );
                                    result_toast = Some(toast);
                                }
                                Err(error) => {
                                    warn!(
                                        "Windows toast with icon failed ({:?}), retrying THK text-only",
                                        error
                                    );
                                }
                            }
                        }

                        if result_toast.is_none() {
                            let toast = build("THK", false);
                            match toast.show() {
                                Ok(()) => {
                                    info!(
                                        "Windows toast shown via THK (text-only): {}",
                                        job.safe_title
                                    );
                                    result_toast = Some(toast);
                                }
                                Err(error) => {
                                    warn!(
                                        "Windows toast via THK AUMID failed ({:?}), retrying via PowerShell AppID",
                                        error
                                    );
                                }
                            }
                        }

                        if result_toast.is_none() {
                            let fallback = build(Toast::POWERSHELL_APP_ID, false);
                            match fallback.show() {
                                Ok(()) => {
                                    info!(
                                        "Windows toast shown via PowerShell fallback: {}",
                                        job.safe_title
                                    );
                                    result_toast = Some(fallback);
                                }
                                Err(error) => {
                                    warn!(
                                        "Windows toast via PowerShell fallback failed ({:?}), retrying via notify-rust",
                                        error
                                    );
                                    let mut nr = notify_rust::Notification::new();
                                    nr.appname(crate::app::APP_NAME)
                                        .summary(&job.safe_title)
                                        .body(&job.safe_body);
                                    if let Err(nr_err) = nr.show() {
                                        warn!("notify-rust fallback also failed: {:?}", nr_err);
                                    }
                                }
                            }
                        }

                        result_toast
                    };
                    if let Some(toast) = shown {
                        while active_toasts.len() >= 128 {
                            active_toasts.pop_front();
                        }
                        active_toasts.push_back(toast);
                    }
                }
            })
            .expect("Failed to start Windows notification worker");
        Mutex::new(tx)
    });
    if let Ok(guard) = sender.lock() {
        if let Err(err) = guard.send(job) {
            warn!("Windows notification worker channel closed: {}", err);
        }
    }
}

#[allow(dead_code)]
fn is_notification_activation(response: &notify_rust::NotificationResponse) -> bool {
    matches!(response, notify_rust::NotificationResponse::Default)
        || matches!(
            response,
            notify_rust::NotificationResponse::Action(action)
                if action == "open" || action == "default"
        )
}

#[allow(dead_code)]
fn is_notification_user_dismissal(response: &notify_rust::NotificationResponse) -> bool {
    matches!(
        response,
        notify_rust::NotificationResponse::Closed(
            notify_rust::CloseReason::Dismissed | notify_rust::CloseReason::CloseAction
        )
    )
}

/// Format unread count for badge/title display.
pub fn format_badge_count(count: u32) -> String {
    if count == 0 {
        String::new()
    } else if count > 99 {
        "99+".to_string()
    } else {
        count.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatars_only_load_from_chatwork_https_hosts() {
        assert!(is_avatar_url("https://appdata.chatwork.com/avatar/123.png"));
        assert!(is_avatar_url("https://kcw.kddi.ne.jp/avatar/123"));
        for address in [
            "https://chatwork.com.evil.test/a.png",
            "https://evilchatwork.com/a.png",
            "http://appdata.chatwork.com/a.png",
            "file:///C:/avatar.png",
        ] {
            assert!(!is_avatar_url(address));
        }
    }

    #[test]
    fn downloaded_avatar_formats_are_recognized() {
        assert_eq!(avatar_image_extension(b"\x89PNG\r\n\x1a\nrest"), Some("png"));
        assert_eq!(avatar_image_extension(&[0xff, 0xd8, 0xff, 0xe0]), Some("jpg"));
        assert_eq!(avatar_image_extension(b"GIF89a"), Some("gif"));
        assert_eq!(avatar_image_extension(b"<html>Login</html>"), None);
        assert_eq!(avatar_image_extension(b""), None);
    }

    #[test]
    fn body_click_and_open_action_activate_notification() {
        use notify_rust::NotificationResponse as Response;
        assert!(is_notification_activation(&Response::Default));
        assert!(is_notification_activation(&Response::Action("open".into())));
        assert!(is_notification_activation(&Response::Action(
            "default".into()
        )));
    }

    #[test]
    fn closing_or_expiring_does_not_activate_notification() {
        use notify_rust::{CloseReason, NotificationResponse as Response};
        for reason in [
            CloseReason::Dismissed,
            CloseReason::Expired,
            CloseReason::CloseAction,
        ] {
            assert!(!is_notification_activation(&Response::Closed(reason)));
        }
        assert!(!is_notification_activation(&Response::Action(
            "other".into()
        )));
        assert!(is_notification_user_dismissal(&Response::Closed(
            CloseReason::Dismissed
        )));
        assert!(is_notification_user_dismissal(&Response::Closed(
            CloseReason::CloseAction
        )));
        assert!(!is_notification_user_dismissal(&Response::Closed(
            CloseReason::Expired
        )));
    }

    #[cfg(windows)]
    #[test]
    fn windows_toast_timeout_preserves_notification_for_action_center() {
        use winrt_notification::ToastDismissalReason;
        assert!(should_close_windows_toast(Some(
            ToastDismissalReason::UserCanceled
        )));
        assert!(!should_close_windows_toast(Some(
            ToastDismissalReason::TimedOut
        )));
        assert!(!should_close_windows_toast(Some(
            ToastDismissalReason::ApplicationHidden
        )));
        assert!(!should_close_windows_toast(None));
    }

    #[test]
    fn host_callback_emits_show_window_and_navigate_target_only_on_activation() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let cb = build_host_interaction_callback(tx);

        // Dismissed toast emits nothing
        cb(Some("id-1".into()), Some("#!rid10-20".into()), false);
        assert!(rx.try_recv().is_err());

        // Activated toast emits ShowWindow + NavigateTarget
        cb(Some("id-2".into()), Some("  #!rid10-20  ".into()), true);
        assert!(matches!(rx.try_recv(), Ok(HostEvent::ShowWindow)));
        assert!(matches!(
            rx.try_recv(),
            Ok(HostEvent::NavigateTarget(t)) if t == "#!rid10-20"
        ));
        assert!(rx.try_recv().is_err());

        // Activated toast without target emits ShowWindow only
        cb(Some("id-3".into()), None, true);
        assert!(matches!(rx.try_recv(), Ok(HostEvent::ShowWindow)));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn formats_badge_counts() {
        assert_eq!(format_badge_count(0), "");
        assert_eq!(format_badge_count(7), "7");
        assert_eq!(format_badge_count(99), "99");
        assert_eq!(format_badge_count(100), "99+");
    }

    #[test]
    fn sanitizes_xml_illegal_control_characters() {
        let dirty = "Xin\0chào\x07\x0b thế giới\nDòng 2\tOK\u{FFFF}";
        let clean = sanitize_toast_text(dirty, 100);
        assert_eq!(clean, "Xinchào thế giới\nDòng 2\tOK");
        assert_eq!(sanitize_toast_text("abcdef", 3), "abc");
    }

    #[test]
    fn strips_windows_verbatim_path_prefixes() {
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\C:\Users\Admin\thk.png")),
            PathBuf::from(r"C:\Users\Admin\thk.png")
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\UNC\server\share\thk.png")),
            PathBuf::from(r"\\server\share\thk.png")
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"C:\normal\thk.png")),
            PathBuf::from(r"C:\normal\thk.png")
        );
    }

    #[test]
    fn local_toast_image_validates_images_and_rejects_html() {
        let dir = std::env::temp_dir().join(format!(
            "thk-noti-img-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        // Corrupt HTML disguised as .png must be rejected
        let html_file = dir.join("fake.png");
        std::fs::write(&html_file, b"<html><body>403 Forbidden</body></html>").unwrap();
        assert!(prepare_local_toast_image(&html_file.to_string_lossy(), Some(&dir)).is_none());

        // Extensionless / .bin PNG from MediaCache is materialized with .png extension
        let bin_file = dir.join("abcd1234.bin");
        std::fs::write(&bin_file, EMBEDDED_ICON_ORIGINAL_PNG).unwrap();
        let resolved = prepare_local_toast_image(&bin_file.to_string_lossy(), Some(&dir))
            .expect("valid PNG in .bin file must be materialized");
        assert_eq!(resolved.extension().and_then(|e| e.to_str()), Some("png"));
        assert!(resolved.is_file());

        // Real .png file passes through directly
        let real_png = dir.join("real.png");
        std::fs::write(&real_png, EMBEDDED_ICON_DOG_PNG).unwrap();
        let resolved_png = prepare_local_toast_image(&real_png.to_string_lossy(), Some(&dir))
            .expect("real .png should pass through");
        assert_eq!(resolved_png, strip_verbatim_prefix(&real_png));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn embedded_app_icons_are_valid_pngs() {
        for variant in ["original", "signature", "dog"] {
            let png = embedded_png_for_variant(variant);
            assert_eq!(avatar_image_extension(png), Some("png"));
        }
    }

    #[test]
    fn detects_macos_app_bundle_executable_paths() {
        assert!(is_app_bundle_exe_path(Path::new(
            "/Applications/THK-Chat.app/Contents/MacOS/chatwork"
        )));
        assert!(is_app_bundle_exe_path(Path::new(
            "/Users/dev/dist/THK-Chat.app/Contents/MacOS/chatwork"
        )));
        assert!(!is_app_bundle_exe_path(Path::new(
            "/tmp/mac-check-target/aarch64-apple-darwin/debug/deps/chatwork-abc123"
        )));
        assert!(!is_app_bundle_exe_path(Path::new(
            "/Users/dev/chatwork-rs/target/release/chatwork"
        )));
        assert!(!is_app_bundle_exe_path(Path::new(
            "/Applications/THK-Chat.app/Contents/Resources/icon.png"
        )));
    }

    #[test]
    fn builds_injection_safe_osascript_notification_args() {
        let title = "Alice \"Bob\" \\ 'test'";
        let body = "Line 1\nLine 2 \"quoted\"";
        let args = build_osascript_notification_args(title, body);
        assert_eq!(args.len(), 5);
        assert_eq!(args[0], "-e");
        assert!(args[1].contains("on run argv"));
        assert!(args[1].contains("display notification (item 2 of argv) with title (item 1 of argv)"));
        assert!(!args[1].contains("Alice"));
        assert!(!args[1].contains("Line 1"));
        assert_eq!(args[2], "--");
        assert_eq!(args[3], title);
        assert_eq!(args[4], body);
    }
}
