//! Legacy WebView host preserved behind `--legacy-webview` as an emergency fallback
//! and 1:1 visual comparison reference during Phases 1–3.

use crate::app::{
    self, APP_NAME, APP_VERSION, ATTENDANCE_MINI_APP_TITLE, CHATWORK_URL, USER_AGENT, ZOOM_MAX,
    ZOOM_MIN, ZOOM_STEP,
};
use crate::config::{AppConfig, WindowParams};
use crate::mini_app_helper::{
    compute_mini_app_bounds, ensure_webview2_env_for, handle_webview_failure,
    is_allowed_mini_app_navigation, is_allowed_mini_app_url, is_external_openable_scheme,
    is_message_link, load_tao_icon_for_variant, load_tray_icon_rgba_for_variant,
    normalize_icon_variant, present_tao_window,
};
use crate::{downloads, menu, notification, save_dialog, single_instance, taskbar, tray, updater};
use std::sync::{Arc, Mutex};
#[cfg(windows)]
use tao::platform::windows::WindowExtWindows;
use tao::{
    dpi::{LogicalPosition, LogicalSize},
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopWindowTarget},
    window::{Window, WindowBuilder},
};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use wry::{WebView, WebViewBuilder};

struct MiniAppPopup {
    // Drop webview before window so WebView2 detaches cleanly before HWND destruction.
    webview: WebView,
    window: Window,
}

#[allow(dead_code)]
#[derive(Debug)]
pub enum UserEvent {
    ShowNotification {
        title: String,
        body: String,
        id: Option<String>,
        target: Option<String>,
        icon: Option<String>,
    },
    NotificationInteraction {
        id: Option<String>,
        target: Option<String>,
        activated: bool,
    },
    SetBadge(u32),
    Navigate(String),
    StartDownload(String),
    Reload,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Quit,
    ShowWindow,
    HideWindow,
    SaveConfig,
    CheckUpdates(bool),
    DownloadUpdate,
    InstallUpdate,
    UpdateUiReady,
    Updater(updater::Event),
    SetAppIcon(String),
    OpenMiniApp {
        url: String,
        title: Option<String>,
    },
}

/// Run the original WebView2 / WKWebView desktop host (`--legacy-webview`).
pub fn run_legacy() {
    let config_path = AppConfig::config_path();
    let mut instance = match single_instance::Instance::acquire(
        config_path.parent().expect("Config directory missing"),
    ) {
        Ok(single_instance::Launch::Primary(instance)) => instance,
        Ok(single_instance::Launch::Secondary) => return,
        Err(error) => {
            eprintln!("Cannot acquire THK-Chat instance lock: {error}");
            return;
        }
    };

    ensure_webview2_env_for("WebView2Data");

    let config = AppConfig::load();
    let initial_icon_variant =
        normalize_icon_variant(config.app_icon.as_deref().unwrap_or("original"));

    #[cfg(windows)]
    notification::register_app_user_model_id_for_variant(initial_icon_variant);

    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .try_init();

    info!("Starting {} v{} (legacy WebView mode)", APP_NAME, APP_VERSION);
    info!(
        "Config loaded: zoom={}, tabs={}",
        config.zoom_factor,
        config.tabs.len()
    );

    let event_loop: EventLoop<UserEvent> = EventLoopBuilder::with_user_event().build();
    let proxy = event_loop.create_proxy();
    {
        let focus_proxy = proxy.clone();
        instance.listen(move || {
            let _ = focus_proxy.send_event(UserEvent::ShowWindow);
        });
    }

    let wp = &config.window_params;
    let window = WindowBuilder::new()
        .with_title(APP_NAME)
        .with_inner_size(LogicalSize::new(wp.width, wp.height))
        .with_min_inner_size(LogicalSize::new(400u32, 300u32))
        .with_position(LogicalPosition::new(wp.x, wp.y))
        .with_maximized(wp.maximized)
        .with_window_icon(load_tao_icon_for_variant(initial_icon_variant))
        .build(&event_loop)
        .expect("Failed to create window");

    let app_menu = menu::build_menu_bar();
    #[cfg(windows)]
    unsafe {
        let _ = app_menu.init_for_hwnd(window.hwnd() as _);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = app_menu.init_for_nsapp();
    }

    let initial_url = config
        .tabs
        .first()
        .map(|t| t.url.as_str())
        .unwrap_or(CHATWORK_URL)
        .to_string();
    let zoom = config.zoom_factor;

    let mut download_manager = downloads::DownloadManager::new(config.download_dir.as_deref());
    let save_dialog = save_dialog::SaveDialog::new(&window);
    let dismissed_downloads =
        std::rc::Rc::new(std::cell::RefCell::new(std::collections::HashSet::<String>::new()));

    let webview = match WebViewBuilder::new()
        .with_url(&initial_url)
        .with_user_agent(USER_AGENT)
        .with_hotkeys_zoom(false)
        .with_background_color((255, 255, 255, 255))
        .with_devtools(true)
        .with_initialization_script(&build_init_script(zoom))
        .with_ipc_handler({
            let proxy = proxy.clone();
            move |req: wry::http::Request<String>| handle_ipc_message(req.body(), &proxy)
        })
        .with_download_started_handler({
            let proxy = proxy.clone();
            let dismissed = dismissed_downloads.clone();
            move |url, path| {
                dismissed.borrow_mut().remove(&url);
                match download_manager
                    .destination(path)
                    .and_then(|suggested| save_dialog.choose(&suggested))
                {
                    Ok(Some(destination)) => {
                        download_manager.remember_destination(&destination);
                        info!("Downloading file to {}", destination.display());
                        *path = destination;
                        true
                    }
                    Ok(None) => {
                        dismissed.borrow_mut().insert(url);
                        false
                    }
                    Err(error) => {
                        dismissed.borrow_mut().insert(url);
                        warn!("Cannot prepare download: {}", error);
                        let _ = proxy.send_event(UserEvent::ShowNotification {
                            title: "Không tải được file".into(),
                            body: error.to_string(),
                            id: None,
                            target: None,
                            icon: None,
                        });
                        false
                    }
                }
            }
        })
        .with_download_completed_handler({
            let proxy = proxy.clone();
            let dismissed = dismissed_downloads.clone();
            move |url, path, success| {
                if dismissed.borrow_mut().remove(&url) && !success {
                    return;
                }
                let body = if success {
                    path.map(|p| format!("Đã lưu: {}", p.display()))
                        .unwrap_or_else(|| "File đã tải xong vào thư mục tải xuống.".into())
                } else {
                    "Tải file thất bại hoặc đã bị hủy. Vui lòng thử lại.".into()
                };
                let _ = proxy.send_event(UserEvent::ShowNotification {
                    title: if success {
                        "Đã tải file".into()
                    } else {
                        "Không tải được file".into()
                    },
                    body,
                    id: None,
                    target: None,
                    icon: None,
                });
            }
        })
        .with_navigation_handler(|url: String| is_allowed_url(&url))
        .with_new_window_req_handler({
            let proxy = proxy.clone();
            move |url: String, _features| {
                if is_message_link(&url) {
                    info!("Intercepted message link in new window request: {}", url);
                    let _ = proxy.send_event(UserEvent::Navigate(url));
                    wry::NewWindowResponse::Deny
                } else if downloads::is_download_url(&url) {
                    let _ = proxy.send_event(UserEvent::StartDownload(url));
                    wry::NewWindowResponse::Deny
                } else if !is_chatwork_url(&url) {
                    let _ = open::that(&url);
                    wry::NewWindowResponse::Deny
                } else {
                    wry::NewWindowResponse::Allow
                }
            }
        })
        .build(&window)
    {
        Ok(wv) => {
            info!("Legacy WebView successfully created");
            wv
        }
        Err(e) => {
            error!("Failed to create Legacy WebView: {:?}", e);
            handle_webview_failure(&e);
            return;
        }
    };

    let state = Arc::new(Mutex::new(app::AppState {
        config,
        ..Default::default()
    }));

    let mut taskbar_mgr = taskbar::TaskbarManager::new();
    let (rgba, w, h) = load_tray_icon_rgba_for_variant(initial_icon_variant);
    let tray = tray::build_tray(rgba, w, h);

    let state_clone = state.clone();
    let proxy_clone = proxy.clone();
    let mut update_controller = updater::Controller::new();
    let mut mini_app_popup: Option<MiniAppPopup> = None;

    {
        let update_proxy = proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(15));
            loop {
                if update_proxy
                    .send_event(UserEvent::CheckUpdates(false))
                    .is_err()
                {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(6 * 60 * 60));
            }
        });
    }

    event_loop.run(move |event, event_loop_target, control_flow| {
        let _keep_instance_lock = &instance;
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event, window_id, ..
            } if window_id == window.id() => match event {
                WindowEvent::CloseRequested => {
                    window.set_visible(false);
                    info!("Window minimized to tray");
                }
                WindowEvent::Resized(_) | WindowEvent::Moved(_) => {
                    save_window_params(&window, &state_clone);
                }
                WindowEvent::Focused(focused) => {
                    if focused {
                        let mut s = state_clone.lock().unwrap();
                        if s.unread_count > 0 {
                            s.unread_count = 0;
                        }
                    }
                }
                _ => {}
            },
            Event::WindowEvent {
                event, window_id, ..
            } if mini_app_popup
                .as_ref()
                .is_some_and(|p| p.window.id() == window_id) =>
            {
                if let WindowEvent::CloseRequested = event {
                    info!("Closing mini app popup window");
                    mini_app_popup = None;
                }
            }
            Event::MainEventsCleared => {
                while let Ok(menu_event) = muda::MenuEvent::receiver().try_recv() {
                    handle_menu_event(
                        &menu_event.id.0,
                        &window,
                        &webview,
                        &mut mini_app_popup,
                        &state_clone,
                        &proxy_clone,
                        control_flow,
                    );
                }
                while let Ok(tray_event) = tray_icon::TrayIconEvent::receiver().try_recv() {
                    if let tray_icon::TrayIconEvent::Click {
                        button: tray_icon::MouseButton::Left,
                        ..
                    } = tray_event
                    {
                        present_tao_window(&window);
                    }
                }
            }
            Event::UserEvent(evt) => {
                handle_user_event(
                    evt,
                    &window,
                    &webview,
                    &mut mini_app_popup,
                    event_loop_target,
                    &state_clone,
                    &proxy_clone,
                    &mut taskbar_mgr,
                    tray.as_ref(),
                    &mut update_controller,
                    control_flow,
                );
            }
            Event::NewEvents(StartCause::Init) => {
                info!("Legacy event loop started");
                window.set_visible(true);
            }
            _ => {}
        }
    });
}

// ── Helper functions ─────────────────────────────────────────────────────────

#[inline(never)]
fn embedded_text(bytes: &'static [u8]) -> &'static str {
    std::str::from_utf8(bytes).expect("Embedded UI assets must be valid UTF-8")
}

fn build_init_script(zoom: f64) -> String {
    let css = serde_json::to_string(embedded_text(include_bytes!("ui.css")))
        .expect("UI CSS is serializable");
    let brand_icon = serde_json::to_string(include_str!("../assets/branding/icon.svg"))
        .expect("Brand icon is serializable");
    let brand_icons = serde_json::json!({
        "original": include_str!("../assets/branding/icon.svg"),
        "thk-signature": include_str!("../assets/branding/icon-signature.svg"),
        "dog": include_str!("../assets/branding/icon-dog.svg"),
    });
    let brand_icons_json =
        serde_json::to_string(&brand_icons).expect("Brand icons serializable");
    let script = format!(
        "window.__thk_ui_css = {}; window.__thk_brand_icons = {}; window.__thk_brand_icon_svg = {};\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
        css,
        brand_icons_json,
        brand_icon,
        embedded_text(include_bytes!("injected.js")),
        embedded_text(include_bytes!("toolkit.js")),
        embedded_text(include_bytes!("room-folders.js")),
        embedded_text(include_bytes!("downloads.js")),
        embedded_text(include_bytes!("files.js")),
        embedded_text(include_bytes!("file-preview.js")),
        embedded_text(include_bytes!("update-ui.js"))
    );
    script
        .replace("__ZOOM__", &zoom.to_string())
        .replace("__VERSION__", APP_VERSION)
}

fn handle_ipc_message(msg: &str, proxy: &tao::event_loop::EventLoopProxy<UserEvent>) {
    match serde_json::from_str::<app::IpcMessage>(msg) {
        Ok(ipc_msg) => {
            info!("IPC message: {:?}", ipc_msg);
            match ipc_msg {
                app::IpcMessage::ShowNotification {
                    title,
                    body,
                    id,
                    target,
                    icon,
                } => {
                    let _ = proxy.send_event(UserEvent::ShowNotification {
                        title,
                        body,
                        id,
                        target,
                        icon,
                    });
                }
                app::IpcMessage::SetBadgeCount(n) => {
                    let _ = proxy.send_event(UserEvent::SetBadge(n));
                }
                app::IpcMessage::GoBack => {
                    let _ = proxy.send_event(UserEvent::Reload);
                }
                app::IpcMessage::Logout => {
                    let _ = proxy.send_event(UserEvent::Navigate(CHATWORK_URL.to_string()));
                }
                app::IpcMessage::WriteLogError(msg) => {
                    error!("Renderer error: {}", msg);
                }
                app::IpcMessage::CheckForUpdates => {
                    let _ = proxy.send_event(UserEvent::CheckUpdates(true));
                }
                app::IpcMessage::DownloadUpdate => {
                    let _ = proxy.send_event(UserEvent::DownloadUpdate);
                }
                app::IpcMessage::InstallUpdate => {
                    let _ = proxy.send_event(UserEvent::InstallUpdate);
                }
                app::IpcMessage::UpdateUiReady => {
                    let _ = proxy.send_event(UserEvent::UpdateUiReady);
                }
                app::IpcMessage::SetAppIcon(variant) => {
                    let _ = proxy.send_event(UserEvent::SetAppIcon(variant));
                }
                app::IpcMessage::OpenMiniApp { url, title } => {
                    let _ = proxy.send_event(UserEvent::OpenMiniApp { url, title });
                }
                _ => {}
            }
        }
        Err(e) => {
            warn!("Failed to parse IPC message '{}': {}", msg, e);
        }
    }
}

fn handle_menu_event(
    id: &str,
    window: &Window,
    webview: &WebView,
    mini_app_popup: &mut Option<MiniAppPopup>,
    state: &Arc<Mutex<app::AppState>>,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    control_flow: &mut ControlFlow,
) {
    use menu::ids::*;
    use tray::tray_ids::*;

    match id {
        FILE_QUIT | TRAY_QUIT => {
            *mini_app_popup = None;
            save_config_now(state);
            *control_flow = ControlFlow::Exit;
        }
        FILE_CLOSE_WINDOW => {
            window.set_visible(false);
        }
        TRAY_SHOW => {
            present_tao_window(window);
        }
        VIEW_ZOOM_IN | TRAY_ZOOM_IN => {
            let zoom = zoom_adjust(state, ZOOM_STEP);
            apply_zoom(webview, zoom);
        }
        VIEW_ZOOM_OUT | TRAY_ZOOM_OUT => {
            let zoom = zoom_adjust(state, -ZOOM_STEP);
            apply_zoom(webview, zoom);
        }
        VIEW_ZOOM_RESET | TRAY_ZOOM_RESET => {
            zoom_set(state, 1.0);
            apply_zoom(webview, 1.0);
        }
        VIEW_RELOAD => {
            let _ = webview.evaluate_script("window.location.reload()");
        }
        VIEW_DEVTOOLS => {
            webview.open_devtools();
        }
        VIEW_TOGGLE_HEADER => {
            let show = {
                let mut s = state.lock().unwrap();
                s.config.show_header = !s.config.show_header;
                s.config.show_header
            };
            let script = format!(
                "document.querySelector('header')?.style.display = '{}';",
                if show { "block" } else { "none" }
            );
            let _ = webview.evaluate_script(&script);
        }
        VIEW_TOGGLE_FOOTER => {
            let show = {
                let mut s = state.lock().unwrap();
                s.config.show_footer = !s.config.show_footer;
                s.config.show_footer
            };
            let script = format!(
                "document.querySelector('footer')?.style.display = '{}';",
                if show { "block" } else { "none" }
            );
            let _ = webview.evaluate_script(&script);
        }
        GO_BACK => {
            let _ = webview.evaluate_script("history.back()");
        }
        GO_FORWARD => {
            let _ = webview.evaluate_script("history.forward()");
        }
        WIN_MINIMIZE => {
            window.set_minimized(true);
        }
        WIN_MAXIMIZE => {
            window.set_maximized(!window.is_maximized());
        }
        APP_SETTINGS => {
            let _ = webview.evaluate_script("window.__thkToolkit?.openSettings?.();");
        }
        HELP_ABOUT => {
            show_about_dialog();
        }
        HELP_CHECK_UPDATES => {
            let _ = proxy.send_event(UserEvent::CheckUpdates(true));
        }
        HELP_SUPPORT => {
            let _ = open::that("https://support-en.chatwork.com/hc/en-us");
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_user_event(
    event: UserEvent,
    window: &Window,
    webview: &WebView,
    mini_app_popup: &mut Option<MiniAppPopup>,
    event_loop_target: &EventLoopWindowTarget<UserEvent>,
    state: &Arc<Mutex<app::AppState>>,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    taskbar_mgr: &mut taskbar::TaskbarManager,
    tray: Option<&tray_icon::TrayIcon>,
    updater: &mut updater::Controller,
    control_flow: &mut ControlFlow,
) {
    match event {
        UserEvent::CheckUpdates(interactive) => {
            updater.check(interactive, proxy.clone());
            publish_update_status(updater, webview);
        }
        UserEvent::DownloadUpdate => {
            updater.download(proxy.clone());
            publish_update_status(updater, webview);
        }
        UserEvent::Updater(event) => {
            updater.handle(event);
            publish_update_status(updater, webview);
        }
        UserEvent::UpdateUiReady => {
            updater.previous_result();
            publish_update_status(updater, webview);
        }
        UserEvent::InstallUpdate => {
            match updater.install() {
                Ok(()) => {
                    *mini_app_popup = None;
                    save_config_now(state);
                    *control_flow = ControlFlow::Exit;
                }
                Err(error) => updater.fail(error),
            }
            publish_update_status(updater, webview);
        }
        UserEvent::ShowNotification {
            title,
            body,
            id,
            target,
            icon,
        } => {
            let (unread, app_icon) = {
                let s = state.lock().unwrap();
                (s.unread_count, s.config.app_icon.clone())
            };
            let notification_proxy = proxy.clone();
            std::thread::spawn(move || {
                notification::show_notification(
                    &title,
                    &body,
                    Some(notification_proxy),
                    unread,
                    id,
                    target,
                    icon.as_deref(),
                    app_icon.as_deref(),
                );
            });
            #[cfg(windows)]
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::FlashWindow(
                    window.hwnd() as _,
                    1,
                );
            }
        }
        UserEvent::SetBadge(count) => {
            {
                let mut s = state.lock().unwrap();
                s.unread_count = count;
            }
            update_window_title(window, count);
            taskbar_mgr.set_badge(window, count);
            if let Some(t) = tray {
                let tooltip = if count > 0 {
                    format!("[{}] {}", count, APP_NAME)
                } else {
                    APP_NAME.to_string()
                };
                let _ = t.set_tooltip(Some(tooltip));
            }
        }
        UserEvent::StartDownload(url) => {
            let url = serde_json::to_string(&url).expect("Download URL is serializable");
            let _ = webview
                .evaluate_script(&format!("window.__thk_startDownload && window.__thk_startDownload({url});"));
        }
        UserEvent::Navigate(url) => {
            let target = serde_json::to_string(&url).expect("URL is serializable");
            let script = format!(
                "if (!window.__thk_navigateToMessage || !window.__thk_navigateToMessage({0})) window.location.href = {0};",
                target
            );
            let _ = webview.evaluate_script(&script);
        }
        UserEvent::NotificationInteraction {
            id,
            target,
            activated,
        } => {
            if activated {
                present_tao_window(window);
            }
            if let Some(script) =
                build_notification_interaction_script(id.as_deref(), target.as_deref(), activated)
            {
                let _ = webview.evaluate_script(&script);
            }
        }
        UserEvent::Reload => {
            let _ = webview.evaluate_script("window.location.reload()");
        }
        UserEvent::ZoomIn => {
            let zoom = zoom_adjust(state, ZOOM_STEP);
            apply_zoom(webview, zoom);
        }
        UserEvent::ZoomOut => {
            let zoom = zoom_adjust(state, -ZOOM_STEP);
            apply_zoom(webview, zoom);
        }
        UserEvent::ZoomReset => {
            zoom_set(state, 1.0);
            apply_zoom(webview, 1.0);
        }
        UserEvent::ShowWindow => {
            present_tao_window(window);
        }
        UserEvent::HideWindow => {
            window.set_visible(false);
        }
        UserEvent::SaveConfig => {
            save_config_now(state);
        }
        UserEvent::SetAppIcon(variant) => {
            let normalized = normalize_icon_variant(&variant);
            info!("Changing app icon to variant: {}", normalized);
            {
                let mut s = state.lock().unwrap();
                s.config.app_icon = Some(normalized.to_string());
            }
            save_config_now(state);
            #[cfg(windows)]
            notification::update_app_icon_registry(normalized);
            if let Some(w_icon) = load_tao_icon_for_variant(normalized) {
                window.set_window_icon(Some(w_icon));
            }
            if let Some(popup) = mini_app_popup.as_ref() {
                if let Some(p_icon) = load_tao_icon_for_variant(normalized) {
                    popup.window.set_window_icon(Some(p_icon));
                }
            }
            if let Some(t) = tray {
                let (rgba, w, h) = load_tray_icon_rgba_for_variant(normalized);
                if let Ok(t_icon) = tray_icon::Icon::from_rgba(rgba, w, h) {
                    let _ = t.set_icon(Some(t_icon));
                }
            }
        }
        UserEvent::OpenMiniApp { url, title } => {
            open_mini_app_popup(
                window,
                webview,
                mini_app_popup,
                event_loop_target,
                state,
                proxy,
                &url,
                title.as_deref(),
            );
        }
        UserEvent::Quit => {
            *mini_app_popup = None;
            save_config_now(state);
            *control_flow = ControlFlow::Exit;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn open_mini_app_popup(
    main_window: &Window,
    main_webview: &WebView,
    mini_app_popup: &mut Option<MiniAppPopup>,
    event_loop_target: &EventLoopWindowTarget<UserEvent>,
    state: &Arc<Mutex<app::AppState>>,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    url: &str,
    title: Option<&str>,
) {
    let target_url = url.trim();
    if !is_allowed_mini_app_url(target_url) {
        warn!("Rejected unauthorized mini app URL: {}", url);
        return;
    }
    let popup_title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(ATTENDANCE_MINI_APP_TITLE);

    if let Some(popup) = mini_app_popup.as_ref() {
        popup.window.set_title(popup_title);
        present_tao_window(&popup.window);
        if popup
            .webview
            .url()
            .ok()
            .is_some_and(|current| !is_allowed_mini_app_navigation(&current))
        {
            let _ = popup.webview.load_url(target_url);
        }
        return;
    }

    let scale = main_window.scale_factor();
    let main_size: LogicalSize<u32> = main_window.inner_size().to_logical(scale);
    let main_pos = main_window
        .outer_position()
        .ok()
        .map(|p| p.to_logical::<i32>(scale))
        .map(|p| (p.x, p.y))
        .unwrap_or((100, 100));
    let (mon_pos, mon_size) = main_window
        .current_monitor()
        .or_else(|| main_window.primary_monitor())
        .map(|m| {
            let ms = m.scale_factor();
            let p: LogicalPosition<i32> = m.position().to_logical(ms);
            let s: LogicalSize<u32> = m.size().to_logical(ms);
            ((p.x, p.y), (s.width, s.height))
        })
        .unwrap_or(((0, 0), (1440, 900)));
    let (x, y, width, height) =
        compute_mini_app_bounds(main_pos, (main_size.width, main_size.height), mon_pos, mon_size);

    let icon_variant = {
        let s = state.lock().unwrap();
        normalize_icon_variant(s.config.app_icon.as_deref().unwrap_or("original")).to_string()
    };

    let popup_window = match WindowBuilder::new()
        .with_title(popup_title)
        .with_inner_size(LogicalSize::new(width, height))
        .with_min_inner_size(LogicalSize::new(380u32, 540u32))
        .with_position(LogicalPosition::new(x, y))
        .with_window_icon(load_tao_icon_for_variant(&icon_variant))
        .build(event_loop_target)
    {
        Ok(win) => win,
        Err(e) => {
            error!("Failed to create mini app popup window: {:?}", e);
            return;
        }
    };

    let nav_proxy = proxy.clone();
    let new_win_proxy = proxy.clone();
    let builder = WebViewBuilder::new()
        .with_url(target_url)
        .with_background_color((248, 250, 252, 255))
        .with_devtools(true)
        .with_navigation_handler(move |nav_url: String| {
            handle_mini_app_navigation(&nav_url, &nav_proxy)
        })
        .with_new_window_req_handler(move |new_url: String, _features| {
            handle_mini_app_new_window(&new_url, &new_win_proxy)
        });

    #[cfg(windows)]
    let builder = {
        use wry::{WebViewBuilderExtWindows, WebViewExtWindows};
        builder.with_environment(main_webview.environment())
    };
    #[cfg(not(windows))]
    let _ = main_webview;

    match builder.build(&popup_window) {
        Ok(popup_webview) => {
            info!("Opened mini app popup: {}", target_url);
            present_tao_window(&popup_window);
            *mini_app_popup = Some(MiniAppPopup {
                webview: popup_webview,
                window: popup_window,
            });
        }
        Err(e) => {
            error!("Failed to create mini app WebView: {:?}", e);
            let _ = open::that(target_url);
        }
    }
}

fn handle_mini_app_navigation(
    url: &str,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
) -> bool {
    if is_allowed_mini_app_navigation(url) {
        return true;
    }
    if is_message_link(url) {
        let _ = proxy.send_event(UserEvent::ShowWindow);
        let _ = proxy.send_event(UserEvent::Navigate(url.to_string()));
        return false;
    }
    if is_external_openable_scheme(url) {
        info!("Mini app opening external link in default browser: {}", url);
        let _ = open::that(url);
    }
    false
}

fn handle_mini_app_new_window(
    url: &str,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
) -> wry::NewWindowResponse {
    if url.trim().eq_ignore_ascii_case("about:blank") || is_allowed_mini_app_navigation(url) {
        return wry::NewWindowResponse::Allow;
    }
    if is_message_link(url) {
        let _ = proxy.send_event(UserEvent::ShowWindow);
        let _ = proxy.send_event(UserEvent::Navigate(url.to_string()));
        return wry::NewWindowResponse::Deny;
    }
    if is_external_openable_scheme(url) {
        let _ = open::that(url);
    }
    wry::NewWindowResponse::Deny
}

fn normalize_message_target(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    let rest = trimmed
        .strip_prefix("#!rid")
        .or_else(|| trimmed.strip_prefix("#_rid"))?;
    let mut parts = rest.split('-');
    let room = parts.next()?;
    if room.is_empty() || !room.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    match (parts.next(), parts.next()) {
        (None, None) => Some(format!("#!rid{room}")),
        (Some(msg), None) if !msg.is_empty() && msg.chars().all(|c| c.is_ascii_digit()) => {
            Some(format!("#!rid{room}-{msg}"))
        }
        _ => None,
    }
}

fn build_notification_interaction_script(
    id: Option<&str>,
    target: Option<&str>,
    activated: bool,
) -> Option<String> {
    let clean_id = id.map(str::trim).filter(|s| !s.is_empty());
    let clean_target = normalize_message_target(target);
    if !activated {
        let id_json = serde_json::to_string(clean_id?).ok()?;
        return Some(format!("window.__thk_notificationClosed?.({id_json});"));
    }
    match (clean_id, clean_target) {
        (Some(id_str), Some(target_str)) => {
            let id_json = serde_json::to_string(id_str).ok()?;
            let target_json = serde_json::to_string(&target_str).ok()?;
            Some(format!(
                "if (!window.__thk_notificationClicked?.({id_json})) window.__thk_navigateToMessage?.({target_json});"
            ))
        }
        (Some(id_str), None) => {
            let id_json = serde_json::to_string(id_str).ok()?;
            Some(format!("window.__thk_notificationClicked?.({id_json});"))
        }
        (None, Some(target_str)) => {
            let target_json = serde_json::to_string(&target_str).ok()?;
            Some(format!("window.__thk_navigateToMessage?.({target_json});"))
        }
        (None, None) => None,
    }
}

fn publish_update_status(updater: &mut updater::Controller, webview: &WebView) {
    if let Ok(status) = serde_json::to_string(&updater.status) {
        let _ = webview.evaluate_script(&format!("window.__thk_updateState?.({status});"));
    }
    updater.status.open = false;
}

fn is_allowed_url(url: &str) -> bool {
    let lower = url.to_lowercase();
    if lower.starts_with("about:")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
        || lower.starts_with("javascript:")
    {
        return true;
    }
    if lower.contains("chatwork.com")
        || lower.contains("kcw.kddi.ne.jp")
        || lower.contains("kcw.kddi.com")
    {
        return true;
    }
    if lower.contains("auth0.com")
        || lower.contains("google.com")
        || lower.contains("gstatic.com")
        || lower.contains("apple.com")
        || lower.contains("appleid.apple.com")
        || lower.contains("microsoft.com")
        || lower.contains("microsoftonline.com")
        || lower.contains("live.com")
        || lower.contains("twitter.com")
        || lower.contains("x.com")
        || lower.contains("linkedin.com")
    {
        return true;
    }
    info!("Intercepted external navigation to default browser: {}", url);
    let _ = open::that(url);
    false
}

fn is_chatwork_url(url: &str) -> bool {
    let lower = url.to_lowercase();
    lower.contains("chatwork.com")
        || lower.contains("kcw.kddi.ne.jp")
        || lower.contains("kcw.kddi.com")
        || lower.contains("auth0.com")
}

fn apply_zoom(webview: &WebView, zoom: f64) {
    let script = format!("document.documentElement.style.zoom = '{}';", zoom);
    let _ = webview.evaluate_script(&script);
    info!("Zoom set to {:.1}", zoom);
}

fn zoom_adjust(state: &Arc<Mutex<app::AppState>>, delta: f64) -> f64 {
    let mut s = state.lock().unwrap();
    let new_zoom = (s.config.zoom_factor + delta).clamp(ZOOM_MIN, ZOOM_MAX);
    let new_zoom = (new_zoom * 10.0).round() / 10.0;
    s.config.zoom_factor = new_zoom;
    new_zoom
}

fn zoom_set(state: &Arc<Mutex<app::AppState>>, zoom: f64) {
    let mut s = state.lock().unwrap();
    s.config.zoom_factor = zoom;
}

fn update_window_title(window: &Window, unread: u32) {
    if unread > 0 {
        window.set_title(&format!(
            "[{}] {}",
            notification::format_badge_count(unread),
            APP_NAME
        ));
    } else {
        window.set_title(APP_NAME);
    }
}

fn save_window_params(window: &Window, state: &Arc<Mutex<app::AppState>>) {
    let size: LogicalSize<u32> = window.inner_size().to_logical(window.scale_factor());
    let pos = window
        .outer_position()
        .ok()
        .map(|p| p.to_logical::<i32>(window.scale_factor()));

    let mut s = state.lock().unwrap();
    s.config.window_params = WindowParams {
        width: size.width,
        height: size.height,
        x: pos.map(|p| p.x).unwrap_or(0),
        y: pos.map(|p| p.y).unwrap_or(0),
        maximized: window.is_maximized(),
        fullscreen: window.fullscreen().is_some(),
    };
}

fn save_config_now(state: &Arc<Mutex<app::AppState>>) {
    let config = {
        let s = state.lock().unwrap();
        s.config.clone()
    };
    config.save();
    info!("Config saved");
}

#[cfg_attr(target_os = "macos", allow(unexpected_cfgs))]
fn show_about_dialog() {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;

        let title: Vec<u16> = OsStr::new("About THK-Chat")
            .encode_wide()
            .chain(Some(0))
            .collect();
        let msg: Vec<u16> = OsStr::new(&format!(
            "THK-Chat Desktop App\nTeam Communication Client\nVersion {}\n\nPowered by Rust & WebView2 (Legacy Mode)",
            APP_VERSION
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
        info!("THK-Chat Desktop App v{}", APP_VERSION);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialization_contains_complete_valid_ui_sources() {
        let script = build_init_script(1.0);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for name in [
            "injected.js",
            "toolkit.js",
            "room-folders.js",
            "downloads.js",
            "files.js",
            "file-preview.js",
            "update-ui.js",
        ] {
            let source = std::fs::read_to_string(root.join(name))
                .unwrap()
                .replace("__ZOOM__", "1")
                .replace("__VERSION__", crate::app::APP_VERSION);
            assert!(
                script.contains(&source),
                "Embedded script differs from source: {name}"
            );
        }
        let css = std::fs::read_to_string(root.join("ui.css")).unwrap();
        assert!(script.contains(&serde_json::to_string(&css).unwrap()));
    }

    #[test]
    fn activation_script_invokes_click_handler_even_without_explicit_target() {
        assert_eq!(
            build_notification_interaction_script(Some("toast-1"), None, true).as_deref(),
            Some("window.__thk_notificationClicked?.(\"toast-1\");")
        );
        assert_eq!(
            build_notification_interaction_script(Some("toast-2"), Some("#_rid12-34"), true)
                .as_deref(),
            Some("if (!window.__thk_notificationClicked?.(\"toast-2\")) window.__thk_navigateToMessage?.(\"#!rid12-34\");")
        );
        assert_eq!(
            build_notification_interaction_script(None, Some("#!rid99-100"), true).as_deref(),
            Some("window.__thk_navigateToMessage?.(\"#!rid99-100\");")
        );
        assert_eq!(
            build_notification_interaction_script(Some("toast-3"), Some("javascript:alert(1)"), true)
                .as_deref(),
            Some("window.__thk_notificationClicked?.(\"toast-3\");")
        );
        assert_eq!(
            build_notification_interaction_script(Some("toast-4"), Some("#!rid12-34"), false)
                .as_deref(),
            Some("window.__thk_notificationClosed?.(\"toast-4\");")
        );
        assert_eq!(
            build_notification_interaction_script(None, None, true),
            None
        );
    }
}
