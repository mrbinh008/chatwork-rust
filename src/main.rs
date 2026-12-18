// src/main.rs - THK-Chat Native UI (Iced 0.14) entry point & CLI mode router
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod app;
mod auth_helper;
mod config;
mod domain;
mod downloads;
mod legacy_webview;
mod menu;
mod mini_app_helper;
mod notification;
mod plugins;
mod save_dialog;
mod session;
mod single_instance;
mod storage;
mod taskbar;
mod tray;
mod ui;
mod updater;

/// Re-exported at crate root so `--legacy-webview` adapters in `notification` & `updater` stay intact.
pub use legacy_webview::UserEvent;

use app::{HostEvent, APP_NAME, APP_VERSION};
use config::AppConfig;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

fn init_tracing() {
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .try_init();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // 1. Ephemeral WebView authentication subprocess (`--auth-login [--host URL]`)
    //    Runs outside the single-instance lock and exits immediately after capturing cookies + `_t`.
    if args
        .iter()
        .any(|a| a == "--auth-login" || a.starts_with("--auth-login="))
    {
        init_tracing();
        let code = auth_helper::run_auth_from_args(&args);
        std::process::exit(code);
    }

    // 2. Ephemeral THK Quick Leave popup subprocess (`--mini-app <url> [--title <t>] [--icon <v>]`)
    if args
        .iter()
        .any(|a| a == "--mini-app" || a.starts_with("--mini-app="))
    {
        init_tracing();
        let code = mini_app_helper::run_mini_app_from_args(&args);
        std::process::exit(code);
    }

    // 3. Emergency fallback to legacy WebView host (`--legacy-webview`)
    if args.iter().any(|a| a == "--legacy-webview") {
        legacy_webview::run_legacy();
        return;
    }

    // 4. Default: 100% Pure Rust Native UI (Iced 0.14) — ZERO WebView initialized in main process!
    let config_path = AppConfig::config_path();
    let config_dir = config_path
        .parent()
        .expect("Config directory missing")
        .to_path_buf();

    let mut instance = match single_instance::Instance::acquire(&config_dir) {
        Ok(single_instance::Launch::Primary(instance)) => instance,
        Ok(single_instance::Launch::Secondary) => return,
        Err(err) => {
            eprintln!("Cannot acquire THK-Chat instance lock: {err}");
            return;
        }
    };

    init_tracing();

    let config = AppConfig::load();
    let initial_icon_variant = tray::normalize_icon_variant(
        config.app_icon.as_deref().unwrap_or("original"),
    );

    #[cfg(any(windows, target_os = "macos"))]
    notification::register_app_user_model_id_for_variant(initial_icon_variant);

    #[cfg(target_os = "macos")]
    taskbar::set_macos_dock_icon_for_variant(initial_icon_variant);

    // Default to smooth hardware GPU (`wgpu` + `WGPU_BACKEND=dx12` on Windows) for 60fps rendering,
    // crisp circular `border_radius` avatars, and zero Vulkan/Intel ICD driver bloat.
    // Pass `--software` or `THK_LOW_RAM=1` (or `ICED_BACKEND=tiny-skia`) to opt into CPU software mode,
    // or `--vulkan` / `WGPU_BACKEND=...` to override the GPU API.
    // Configured while strictly single-threaded, before background listeners or Iced/Tokio start.
    let force_software = args.iter().any(|a| a == "--software")
        || matches!(
            std::env::var("THK_LOW_RAM").ok().as_deref(),
            Some("1" | "true" | "TRUE")
        );
    if std::env::var_os("ICED_BACKEND").is_none() {
        if force_software {
            std::env::set_var("ICED_BACKEND", "tiny-skia");
        } else {
            #[cfg(windows)]
            if std::env::var_os("WGPU_BACKEND").is_none()
                && !args.iter().any(|a| a == "--vulkan")
            {
                std::env::set_var("WGPU_BACKEND", "dx12");
            }
        }
    }
    let active_backend =
        std::env::var("ICED_BACKEND").unwrap_or_else(|_| "wgpu (default)".to_string());
    let active_wgpu_backend =
        std::env::var("WGPU_BACKEND").unwrap_or_else(|_| "auto".to_string());

    info!(
        "Starting {} v{} (Native Iced 0.14 UI, ICED_BACKEND={}, WGPU_BACKEND={})",
        APP_NAME, APP_VERSION, active_backend, active_wgpu_backend
    );

    let (host_tx, host_rx) = tokio::sync::mpsc::unbounded_channel::<HostEvent>();

    // Forward second-instance activation directly to the Iced Subscription
    {
        let tx = host_tx.clone();
        instance.listen(move || {
            let _ = tx.send(HostEvent::SecondInstanceActivated);
            let _ = tx.send(HostEvent::ShowWindow);
        });
    }

    // Wire native menu bar & system tray events into `HostEvent`
    menu::install_host_event_handler(host_tx.clone());
    tray::install_host_event_handler(host_tx.clone());

    if let Err(err) = ui::run_native_app(config, host_tx, host_rx) {
        error!("Native UI terminated with error: {err}");
    }

    // Keep single-instance OS lock alive until clean shutdown.
    drop(instance);
}
