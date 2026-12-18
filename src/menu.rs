// src/menu.rs - Application menu bar using muda (supports Windows HWND and macOS NSApp)
use muda::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};

use crate::app::{HostEvent, HostEventSender};
use crate::tray::tray_ids;

pub mod ids {
    pub const FILE_NEW_WINDOW: &str = "file_new_window";
    pub const FILE_CLOSE_WINDOW: &str = "file_close_window";
    pub const FILE_QUIT: &str = "file_quit";

    pub const VIEW_ZOOM_IN: &str = "view_zoom_in";
    pub const VIEW_ZOOM_OUT: &str = "view_zoom_out";
    pub const VIEW_ZOOM_RESET: &str = "view_zoom_reset";
    pub const VIEW_TOGGLE_HEADER: &str = "view_toggle_header";
    pub const VIEW_TOGGLE_FOOTER: &str = "view_toggle_footer";
    pub const VIEW_RELOAD: &str = "view_reload";
    pub const VIEW_DEVTOOLS: &str = "view_devtools";

    pub const GO_BACK: &str = "go_back";
    pub const GO_FORWARD: &str = "go_forward";

    pub const WIN_MINIMIZE: &str = "win_minimize";
    pub const WIN_MAXIMIZE: &str = "win_maximize";

    pub const APP_SETTINGS: &str = "app_settings";

    pub const HELP_ABOUT: &str = "help_about";
    pub const HELP_CHECK_UPDATES: &str = "help_check_updates";
    pub const HELP_SUPPORT: &str = "help_support";
}

#[cfg(target_os = "macos")]
fn append_macos_app_menu(menu: &Menu) {
    let app_menu = Submenu::new(crate::app::APP_NAME, true);
    let _ = app_menu.append(&MenuItem::with_id(
        MenuId::new(ids::HELP_ABOUT),
        "About THK-Chat",
        true,
        None,
    ));
    let _ = app_menu.append(&PredefinedMenuItem::separator());
    let _ = app_menu.append(&MenuItem::with_id(
        MenuId::new(ids::APP_SETTINGS),
        "Settings...",
        true,
        None,
    ));
    let _ = app_menu.append(&MenuItem::with_id(
        MenuId::new(ids::HELP_CHECK_UPDATES),
        "Check for Updates...",
        true,
        None,
    ));
    let _ = app_menu.append(&PredefinedMenuItem::separator());
    let _ = app_menu.append(&PredefinedMenuItem::hide(None));
    let _ = app_menu.append(&PredefinedMenuItem::hide_others(None));
    let _ = app_menu.append(&PredefinedMenuItem::show_all(None));
    let _ = app_menu.append(&PredefinedMenuItem::separator());
    let _ = app_menu.append(&MenuItem::with_id(
        MenuId::new(ids::FILE_QUIT),
        "Quit THK-Chat",
        true,
        None,
    ));
    let _ = menu.append(&app_menu);
}

/// Build the full application menu bar (used by `--legacy-webview` and compatible with all hosts).
pub fn build_menu_bar() -> Menu {
    let menu = Menu::new();

    #[cfg(target_os = "macos")]
    append_macos_app_menu(&menu);

    // --- File ---
    let file_menu = Submenu::new("File", true);
    file_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::FILE_NEW_WINDOW),
            "New Window\tCtrl+N",
            true,
            None,
        ))
        .unwrap();
    file_menu.append(&PredefinedMenuItem::separator()).unwrap();
    file_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::FILE_CLOSE_WINDOW),
            "Close Window\tCtrl+W",
            true,
            None,
        ))
        .unwrap();
    file_menu.append(&PredefinedMenuItem::separator()).unwrap();
    file_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::FILE_QUIT),
            "Quit\tCtrl+Q",
            true,
            None,
        ))
        .unwrap();
    menu.append(&file_menu).unwrap();

    // --- Edit ---
    let edit_menu = Submenu::new("Edit", true);
    edit_menu.append(&PredefinedMenuItem::undo(None)).unwrap();
    edit_menu.append(&PredefinedMenuItem::redo(None)).unwrap();
    edit_menu.append(&PredefinedMenuItem::separator()).unwrap();
    edit_menu.append(&PredefinedMenuItem::cut(None)).unwrap();
    edit_menu.append(&PredefinedMenuItem::copy(None)).unwrap();
    edit_menu.append(&PredefinedMenuItem::paste(None)).unwrap();
    edit_menu
        .append(&PredefinedMenuItem::select_all(None))
        .unwrap();
    menu.append(&edit_menu).unwrap();

    // --- View ---
    let view_menu = Submenu::new("View", true);
    view_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::VIEW_ZOOM_IN),
            "Zoom In\tCtrl++",
            true,
            None,
        ))
        .unwrap();
    view_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::VIEW_ZOOM_OUT),
            "Zoom Out\tCtrl+-",
            true,
            None,
        ))
        .unwrap();
    view_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::VIEW_ZOOM_RESET),
            "Reset Zoom\tCtrl+0",
            true,
            None,
        ))
        .unwrap();
    view_menu.append(&PredefinedMenuItem::separator()).unwrap();
    view_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::VIEW_TOGGLE_HEADER),
            "Toggle Header",
            true,
            None,
        ))
        .unwrap();
    view_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::VIEW_TOGGLE_FOOTER),
            "Toggle Footer",
            true,
            None,
        ))
        .unwrap();
    view_menu.append(&PredefinedMenuItem::separator()).unwrap();
    view_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::VIEW_RELOAD),
            "Reload\tCtrl+R",
            true,
            None,
        ))
        .unwrap();
    view_menu.append(&PredefinedMenuItem::separator()).unwrap();
    view_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::VIEW_DEVTOOLS),
            "Developer Tools\tF12",
            true,
            None,
        ))
        .unwrap();
    menu.append(&view_menu).unwrap();

    // --- Go ---
    let go_menu = Submenu::new("Go", true);
    go_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::GO_BACK),
            "Back\tAlt+Left",
            true,
            None,
        ))
        .unwrap();
    go_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::GO_FORWARD),
            "Forward\tAlt+Right",
            true,
            None,
        ))
        .unwrap();
    menu.append(&go_menu).unwrap();

    // --- Settings ---
    let settings_menu = Submenu::new("Settings", true);
    settings_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::APP_SETTINGS),
            "THK-Chat Settings...\tCtrl+,",
            true,
            None,
        ))
        .unwrap();
    menu.append(&settings_menu).unwrap();

    // --- Window ---
    let win_menu = Submenu::new("Window", true);
    win_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::WIN_MINIMIZE),
            "Minimize",
            true,
            None,
        ))
        .unwrap();
    win_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::WIN_MAXIMIZE),
            "Maximize",
            true,
            None,
        ))
        .unwrap();
    menu.append(&win_menu).unwrap();

    // --- Help ---
    let help_menu = Submenu::new("Help", true);
    help_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::APP_SETTINGS),
            "Settings...\tCtrl+,",
            true,
            None,
        ))
        .unwrap();
    help_menu.append(&PredefinedMenuItem::separator()).unwrap();
    help_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::HELP_CHECK_UPDATES),
            "Check for Updates...",
            true,
            None,
        ))
        .unwrap();
    help_menu.append(&PredefinedMenuItem::separator()).unwrap();
    help_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::HELP_SUPPORT),
            "Support",
            true,
            None,
        ))
        .unwrap();
    help_menu.append(&PredefinedMenuItem::separator()).unwrap();
    help_menu
        .append(&MenuItem::with_id(
            MenuId::new(ids::HELP_ABOUT),
            "About THK-Chat",
            true,
            None,
        ))
        .unwrap();
    menu.append(&help_menu).unwrap();

    menu
}

fn native_menu_label(label: &str, win_accel: &str) -> String {
    if cfg!(target_os = "macos") || win_accel.is_empty() {
        label.to_string()
    } else {
        format!("{label}\t{win_accel}")
    }
}

/// Build the streamlined native application menu bar for Iced Native UI.
pub fn build_native_menu_bar() -> Menu {
    let menu = Menu::new();

    #[cfg(target_os = "macos")]
    append_macos_app_menu(&menu);

    // --- File ---
    let file_menu = Submenu::new("File", true);
    let _ = file_menu.append(&MenuItem::with_id(
        MenuId::new(ids::FILE_NEW_WINDOW),
        "Show Window",
        true,
        None,
    ));
    let _ = file_menu.append(&PredefinedMenuItem::separator());
    let _ = file_menu.append(&MenuItem::with_id(
        MenuId::new(ids::FILE_CLOSE_WINDOW),
        native_menu_label("Hide to Tray", "Ctrl+W"),
        true,
        None,
    ));
    let _ = file_menu.append(&PredefinedMenuItem::separator());
    let _ = file_menu.append(&MenuItem::with_id(
        MenuId::new(ids::FILE_QUIT),
        native_menu_label("Quit", "Ctrl+Q"),
        true,
        None,
    ));
    let _ = menu.append(&file_menu);

    // --- Edit ---
    let edit_menu = Submenu::new("Edit", true);
    let _ = edit_menu.append(&PredefinedMenuItem::undo(None));
    let _ = edit_menu.append(&PredefinedMenuItem::redo(None));
    let _ = edit_menu.append(&PredefinedMenuItem::separator());
    let _ = edit_menu.append(&PredefinedMenuItem::cut(None));
    let _ = edit_menu.append(&PredefinedMenuItem::copy(None));
    let _ = edit_menu.append(&PredefinedMenuItem::paste(None));
    let _ = edit_menu.append(&PredefinedMenuItem::select_all(None));
    let _ = menu.append(&edit_menu);

    // --- View ---
    let view_menu = Submenu::new("View", true);
    let _ = view_menu.append(&MenuItem::with_id(
        MenuId::new(ids::VIEW_ZOOM_IN),
        native_menu_label("Zoom In", "Ctrl++"),
        true,
        None,
    ));
    let _ = view_menu.append(&MenuItem::with_id(
        MenuId::new(ids::VIEW_ZOOM_OUT),
        native_menu_label("Zoom Out", "Ctrl+-"),
        true,
        None,
    ));
    let _ = view_menu.append(&MenuItem::with_id(
        MenuId::new(ids::VIEW_ZOOM_RESET),
        native_menu_label("Reset Zoom", "Ctrl+0"),
        true,
        None,
    ));
    let _ = view_menu.append(&PredefinedMenuItem::separator());
    let _ = view_menu.append(&MenuItem::with_id(
        MenuId::new(ids::VIEW_RELOAD),
        native_menu_label("Refresh", "Ctrl+R"),
        true,
        None,
    ));
    let _ = menu.append(&view_menu);

    // --- Settings ---
    let settings_menu = Submenu::new("Settings", true);
    let _ = settings_menu.append(&MenuItem::with_id(
        MenuId::new(ids::APP_SETTINGS),
        native_menu_label("THK-Chat Settings...", "Ctrl+,"),
        true,
        None,
    ));
    let _ = menu.append(&settings_menu);

    // --- Window ---
    let win_menu = Submenu::new("Window", true);
    let _ = win_menu.append(&MenuItem::with_id(
        MenuId::new(ids::WIN_MINIMIZE),
        "Minimize",
        true,
        None,
    ));
    let _ = win_menu.append(&MenuItem::with_id(
        MenuId::new(ids::WIN_MAXIMIZE),
        "Maximize",
        true,
        None,
    ));
    let _ = menu.append(&win_menu);

    // --- Help ---
    let help_menu = Submenu::new("Help", true);
    let _ = help_menu.append(&MenuItem::with_id(
        MenuId::new(ids::HELP_CHECK_UPDATES),
        "Check for Updates...",
        true,
        None,
    ));
    let _ = help_menu.append(&PredefinedMenuItem::separator());
    let _ = help_menu.append(&MenuItem::with_id(
        MenuId::new(ids::HELP_SUPPORT),
        "Support",
        true,
        None,
    ));
    let _ = help_menu.append(&PredefinedMenuItem::separator());
    let _ = help_menu.append(&MenuItem::with_id(
        MenuId::new(ids::HELP_ABOUT),
        "About THK-Chat",
        true,
        None,
    ));
    let _ = menu.append(&help_menu);

    menu
}

/// Attach a `muda::Menu` to a raw Win32 `HWND` (`isize`) on Windows,
/// or to `NSApp` on macOS. Safe no-op when `hwnd == 0` on Windows.
pub fn init_menu_for_hwnd(menu: &Menu, hwnd: isize) -> Result<(), muda::Error> {
    #[cfg(windows)]
    {
        if hwnd == 0 {
            return Ok(());
        }
        unsafe { menu.init_for_hwnd(hwnd) }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = hwnd;
        menu.init_for_nsapp();
        Ok(())
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = (menu, hwnd);
        Ok(())
    }
}

/// Initialize the menu bar for macOS `NSApplication` (no-op on other platforms).
pub fn init_menu_for_nsapp(menu: &Menu) {
    #[cfg(target_os = "macos")]
    {
        menu.init_for_nsapp();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = menu;
    }
}

/// Map a `muda` menu bar or tray context menu item ID to a `HostEvent` for Iced.
pub fn menu_id_to_host_event(id: &str) -> Option<HostEvent> {
    match id {
        ids::FILE_NEW_WINDOW | tray_ids::TRAY_SHOW => Some(HostEvent::ShowWindow),
        ids::FILE_CLOSE_WINDOW => Some(HostEvent::HideWindow),
        ids::FILE_QUIT | tray_ids::TRAY_QUIT => Some(HostEvent::QuitApp),
        ids::VIEW_ZOOM_IN | tray_ids::TRAY_ZOOM_IN => Some(HostEvent::ZoomIn),
        ids::VIEW_ZOOM_OUT | tray_ids::TRAY_ZOOM_OUT => Some(HostEvent::ZoomOut),
        ids::VIEW_ZOOM_RESET | tray_ids::TRAY_ZOOM_RESET => Some(HostEvent::ZoomReset),
        ids::VIEW_RELOAD => Some(HostEvent::ReloadApp),
        ids::WIN_MINIMIZE => Some(HostEvent::MinimizeWindow),
        ids::WIN_MAXIMIZE => Some(HostEvent::ToggleMaximizeWindow),
        ids::APP_SETTINGS | tray_ids::TRAY_SETTINGS => Some(HostEvent::OpenSettings),
        ids::HELP_CHECK_UPDATES | tray_ids::TRAY_CHECK_UPDATES => Some(HostEvent::CheckForUpdates),
        ids::HELP_SUPPORT => Some(HostEvent::OpenSupport),
        ids::HELP_ABOUT => Some(HostEvent::OpenAbout),
        _ => None,
    }
}

/// Install a global `muda::MenuEvent` handler that forwards both menu-bar and
/// tray context-menu activations directly into the Iced `HostEvent` channel.
///
/// Only call this in Native Iced mode — `--legacy-webview` reads `MenuEvent::receiver()`.
pub fn install_host_event_handler(sender: HostEventSender) {
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if let Some(host_event) = menu_id_to_host_event(&event.id.0) {
            let _ = sender.send(host_event);
        }
    }));
}

/// Show a platform-native About dialog (optional fallback for menu `About THK-Chat`).
pub fn show_about_dialog() {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;

        let title: Vec<u16> = OsStr::new("About THK-Chat")
            .encode_wide()
            .chain(Some(0))
            .collect();
        let msg: Vec<u16> = OsStr::new(&format!(
            "THK-Chat Desktop App\nTeam Communication Client\nVersion {}\n\nPowered by Rust & Iced",
            crate::app::APP_VERSION
        ))
        .encode_wide()
        .chain(Some(0))
        .collect();

        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                std::ptr::null_mut(),
                msg.as_ptr(),
                title.as_ptr(),
                windows_sys::Win32::UI::WindowsAndMessaging::MB_OK
                    | windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONINFORMATION,
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        use objc::runtime::Class;
        use objc::{msg_send, sel, sel_impl};
        unsafe {
            if let Some(cls) = Class::get("NSApplication") {
                let app: *mut objc::runtime::Object = msg_send![cls, sharedApplication];
                if !app.is_null() {
                    let nil: *mut objc::runtime::Object = std::ptr::null_mut();
                    let () = msg_send![app, orderFrontStandardAboutPanel: nil];
                }
            }
        }
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        tracing::info!("THK-Chat Desktop App v{}", crate::app::APP_VERSION);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_menu_and_tray_ids_to_host_events() {
        assert!(matches!(
            menu_id_to_host_event(ids::FILE_QUIT),
            Some(HostEvent::QuitApp)
        ));
        assert!(matches!(
            menu_id_to_host_event(tray_ids::TRAY_QUIT),
            Some(HostEvent::QuitApp)
        ));
        assert!(matches!(
            menu_id_to_host_event(ids::FILE_CLOSE_WINDOW),
            Some(HostEvent::HideWindow)
        ));
        assert!(matches!(
            menu_id_to_host_event(tray_ids::TRAY_SHOW),
            Some(HostEvent::ShowWindow)
        ));
        assert!(matches!(
            menu_id_to_host_event(ids::VIEW_ZOOM_IN),
            Some(HostEvent::ZoomIn)
        ));
        assert!(matches!(
            menu_id_to_host_event(tray_ids::TRAY_ZOOM_OUT),
            Some(HostEvent::ZoomOut)
        ));
        assert!(matches!(
            menu_id_to_host_event(tray_ids::TRAY_ZOOM_RESET),
            Some(HostEvent::ZoomReset)
        ));
        assert!(matches!(
            menu_id_to_host_event(ids::VIEW_RELOAD),
            Some(HostEvent::ReloadApp)
        ));
        assert!(matches!(
            menu_id_to_host_event(ids::APP_SETTINGS),
            Some(HostEvent::OpenSettings)
        ));
        assert!(matches!(
            menu_id_to_host_event(tray_ids::TRAY_SETTINGS),
            Some(HostEvent::OpenSettings)
        ));
        assert!(matches!(
            menu_id_to_host_event(ids::HELP_CHECK_UPDATES),
            Some(HostEvent::CheckForUpdates)
        ));
        assert!(matches!(
            menu_id_to_host_event(tray_ids::TRAY_CHECK_UPDATES),
            Some(HostEvent::CheckForUpdates)
        ));
        assert!(matches!(
            menu_id_to_host_event(ids::HELP_SUPPORT),
            Some(HostEvent::OpenSupport)
        ));
        assert!(matches!(
            menu_id_to_host_event(ids::HELP_ABOUT),
            Some(HostEvent::OpenAbout)
        ));
        assert!(matches!(
            menu_id_to_host_event(ids::WIN_MINIMIZE),
            Some(HostEvent::MinimizeWindow)
        ));
        assert!(matches!(
            menu_id_to_host_event(ids::WIN_MAXIMIZE),
            Some(HostEvent::ToggleMaximizeWindow)
        ));
        assert!(menu_id_to_host_event("unknown_item").is_none());
    }
}
