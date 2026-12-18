// src/tray.rs - System tray icon, context menu, and 3-variant icon switcher using tray-icon
use muda::{Menu, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::app::{HostEvent, HostEventSender};

pub mod tray_ids {
    pub const TRAY_SHOW: &str = "tray_show";
    pub const TRAY_QUIT: &str = "tray_quit";
    pub const TRAY_ZOOM_IN: &str = "tray_zoom_in";
    pub const TRAY_ZOOM_OUT: &str = "tray_zoom_out";
    pub const TRAY_ZOOM_RESET: &str = "tray_zoom_reset";
    pub const TRAY_SETTINGS: &str = "tray_settings";
    pub const TRAY_CHECK_UPDATES: &str = "tray_check_updates";
}

/// Normalize any persisted or UI icon variant string to one of the 3 canonical keys:
/// `"original"`, `"thk-signature"`, or `"dog"`.
pub fn normalize_icon_variant(variant: &str) -> &'static str {
    let lower = variant.trim().to_ascii_lowercase();
    if lower.contains("sig") {
        "thk-signature"
    } else if lower.contains("dog") || lower == "mascot" {
        "dog"
    } else {
        "original"
    }
}

/// Load the embedded 16x16 RGBA tray icon buffer for any of the 3 THK brand variants.
pub fn load_tray_icon_rgba_for_variant(variant: &str) -> (Vec<u8>, u32, u32) {
    let rgba = match normalize_icon_variant(variant) {
        "thk-signature" => include_bytes!("../assets/thk_signature_16.rgba").as_slice(),
        "dog" => include_bytes!("../assets/thk_dog_16.rgba").as_slice(),
        _ => include_bytes!("../assets/thk_16.rgba").as_slice(),
    };
    (rgba.to_vec(), 16, 16)
}

/// Load the embedded 32x32 RGBA window icon buffer for any of the 3 THK brand variants
/// (suitable for both `iced::window::icon::from_rgba` and `tao::window::Icon::from_rgba`).
pub fn load_window_icon_rgba_for_variant(variant: &str) -> (Vec<u8>, u32, u32) {
    let rgba = match normalize_icon_variant(variant) {
        "thk-signature" => include_bytes!("../assets/thk_signature_32.rgba").as_slice(),
        "dog" => include_bytes!("../assets/thk_dog_32.rgba").as_slice(),
        _ => include_bytes!("../assets/thk_32.rgba").as_slice(),
    };
    (rgba.to_vec(), 32, 32)
}

/// Build the tray context menu.
pub fn build_tray_menu() -> Menu {
    let menu = Menu::new();

    let title_item = MenuItem::new(crate::app::APP_NAME, false, None);
    menu.append(&title_item).unwrap();
    menu.append(&PredefinedMenuItem::separator()).unwrap();

    menu.append(&MenuItem::with_id(
        MenuId::new(tray_ids::TRAY_SHOW),
        "Show Window",
        true,
        None,
    ))
    .unwrap();
    menu.append(&PredefinedMenuItem::separator()).unwrap();

    menu.append(&MenuItem::with_id(
        MenuId::new(tray_ids::TRAY_ZOOM_IN),
        "Zoom In",
        true,
        None,
    ))
    .unwrap();
    menu.append(&MenuItem::with_id(
        MenuId::new(tray_ids::TRAY_ZOOM_OUT),
        "Zoom Out",
        true,
        None,
    ))
    .unwrap();
    menu.append(&MenuItem::with_id(
        MenuId::new(tray_ids::TRAY_ZOOM_RESET),
        "Reset Zoom",
        true,
        None,
    ))
    .unwrap();
    menu.append(&PredefinedMenuItem::separator()).unwrap();

    menu.append(&MenuItem::with_id(
        MenuId::new(tray_ids::TRAY_SETTINGS),
        "Settings...",
        true,
        None,
    ))
    .unwrap();
    menu.append(&MenuItem::with_id(
        MenuId::new(tray_ids::TRAY_CHECK_UPDATES),
        "Check for Updates...",
        true,
        None,
    ))
    .unwrap();
    menu.append(&PredefinedMenuItem::separator()).unwrap();

    menu.append(&MenuItem::with_id(
        MenuId::new(tray_ids::TRAY_QUIT),
        "Quit",
        true,
        None,
    ))
    .unwrap();

    menu
}

/// Build the system tray icon from raw RGBA bytes (preserved for legacy_webview compatibility).
pub fn build_tray(icon_rgba: Vec<u8>, icon_width: u32, icon_height: u32) -> Option<TrayIcon> {
    let icon = Icon::from_rgba(icon_rgba, icon_width, icon_height).ok()?;
    let menu = build_tray_menu();

    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(crate::app::APP_NAME)
        .with_icon(icon)
        .with_menu_on_left_click(!cfg!(windows))
        .build()
        .ok()
}

/// Build the system tray icon directly from one of the 3 THK icon variants.
pub fn build_tray_for_variant(variant: &str) -> Option<TrayIcon> {
    let (rgba, width, height) = load_tray_icon_rgba_for_variant(variant);
    build_tray(rgba, width, height)
}

/// Dynamically switch the live system tray icon to one of the 3 THK variants.
pub fn set_tray_icon_variant(tray: &TrayIcon, variant: &str) -> Result<(), String> {
    let (rgba, width, height) = load_tray_icon_rgba_for_variant(variant);
    let icon = Icon::from_rgba(rgba, width, height).map_err(|e| e.to_string())?;
    tray.set_icon(Some(icon)).map_err(|e| e.to_string())
}

/// Format tray tooltip text for a given unread count.
pub fn format_tray_tooltip(unread_count: u32) -> String {
    if unread_count > 0 {
        format!(
            "[{}] {}",
            crate::notification::format_badge_count(unread_count),
            crate::app::APP_NAME
        )
    } else {
        crate::app::APP_NAME.to_string()
    }
}

/// Update the tray tooltip (and macOS status bar badge title) to reflect unread count.
pub fn set_tray_unread_tooltip(tray: &TrayIcon, unread_count: u32) {
    let tooltip = format_tray_tooltip(unread_count);
    let _ = tray.set_tooltip(Some(tooltip));

    #[cfg(target_os = "macos")]
    {
        if unread_count > 0 {
            tray.set_title(Some(crate::notification::format_badge_count(unread_count)));
        } else {
            tray.set_title(Option::<&str>::None);
        }
    }
}

/// Install a global `tray_icon::TrayIconEvent` handler that forwards left-click
/// activations directly into the Iced `HostEvent` channel.
///
/// Only call this in Native Iced mode — `--legacy-webview` polls `TrayIconEvent::receiver()`.
pub fn install_host_event_handler(sender: HostEventSender) {
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }
        | TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } => {
            let _ = sender.send(HostEvent::ShowWindow);
        }
        _ => {}
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_all_icon_variant_aliases() {
        assert_eq!(normalize_icon_variant("original"), "original");
        assert_eq!(normalize_icon_variant(""), "original");
        assert_eq!(normalize_icon_variant("signature"), "thk-signature");
        assert_eq!(normalize_icon_variant("thk-signature"), "thk-signature");
        assert_eq!(normalize_icon_variant("THK Signature"), "thk-signature");
        assert_eq!(normalize_icon_variant("dog"), "dog");
        assert_eq!(normalize_icon_variant("dog-original"), "dog");
        assert_eq!(normalize_icon_variant("mascot"), "dog");
    }

    #[test]
    fn embedded_rgba_icons_have_exact_dimensions() {
        for variant in ["original", "signature", "dog"] {
            let (tray_rgba, tw, th) = load_tray_icon_rgba_for_variant(variant);
            assert_eq!((tw, th), (16, 16));
            assert_eq!(tray_rgba.len(), 16 * 16 * 4);

            let (win_rgba, ww, wh) = load_window_icon_rgba_for_variant(variant);
            assert_eq!((ww, wh), (32, 32));
            assert_eq!(win_rgba.len(), 32 * 32 * 4);
        }
    }

    #[test]
    fn formats_tray_tooltip_with_unread_badge() {
        assert_eq!(format_tray_tooltip(0), crate::app::APP_NAME);
        assert_eq!(format_tray_tooltip(5), format!("[5] {}", crate::app::APP_NAME));
        assert_eq!(
            format_tray_tooltip(150),
            format!("[99+] {}", crate::app::APP_NAME)
        );
    }
}
