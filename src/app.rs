// src/app.rs - Application constants, HostEvent channel, and legacy IPC types
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

use crate::config::AppConfig;

/// Primary Chatwork URL
pub const CHATWORK_URL: &str = "https://www.chatwork.com";

/// KDDI/Enterprise Chatwork URL
#[allow(dead_code)]
pub const KDDI_URL: &str = "https://kcw.kddi.ne.jp";

/// Attendance / Quick Leave mini app host
pub const ATTENDANCE_MINI_APP_HOST: &str = "attendance.thk-hd-hn.vn";

/// Attendance / Quick Leave mini app full URL
pub const ATTENDANCE_MINI_APP_URL: &str = "https://attendance.thk-hd-hn.vn/";

/// Attendance / Quick Leave mini app default title
pub const ATTENDANCE_MINI_APP_TITLE: &str = "THK Quick Leave";

/// Room name substring that auto-displays the THK Quick Leave card (even in read-only rooms)
pub const ATTENDANCE_ROOM_KEYWORD: &str = "Attendance infor_THKHN";

/// App name displayed in title bar / tray
pub const APP_NAME: &str = "THK-Chat";

/// App version
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// User-Agent string mimicking the desktop app
pub const USER_AGENT: &str = concat!(
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) ",
    "AppleWebKit/537.36 (KHTML, like Gecko) ",
    "Chrome/128.0.0.0 Safari/537.36 Chatwork/2.25.8"
);

/// Minimum zoom level
pub const ZOOM_MIN: f64 = 0.5;
/// Maximum zoom level
pub const ZOOM_MAX: f64 = 1.5;
/// Zoom increment step
pub const ZOOM_STEP: f64 = 0.1;

/// Shared application state (preserved for legacy WebView mode)
#[derive(Debug, Default)]
pub struct AppState {
    pub config: AppConfig,
    pub unread_count: u32,
    #[allow(dead_code)]
    pub is_logged_in: bool,
}

#[allow(dead_code)]
pub type SharedState = Arc<Mutex<AppState>>;

/// OS/background host events delivered into the Iced Native UI via `Subscription`.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum HostEvent {
    /// Bring the main window to the foreground (e.g., from Tray or Single Instance)
    ShowWindow,
    /// Hide window to tray / menu bar
    HideWindow,
    /// Minimize window
    MinimizeWindow,
    /// Toggle maximized state
    ToggleMaximizeWindow,
    /// Completely quit the application (from Tray Quit or File -> Quit)
    QuitApp,
    /// Zoom in / out / reset from Menu or Tray
    ZoomIn,
    ZoomOut,
    ZoomReset,
    /// Trigger refresh / reload of Chatwork data
    ReloadApp,
    /// Open THK-Chat Settings modal
    OpenSettings,
    /// Open OTA Update modal and check for updates
    CheckForUpdates,
    /// Open support URL in browser
    OpenSupport,
    /// Open About modal
    OpenAbout,
    /// Navigate directly to a Chatwork room/message target (e.g. `#!rid12345-67890`)
    NavigateTarget(String),
    /// Event emitted by the GitHub Releases OTA updater
    UpdaterEvent(crate::updater::Event),
    /// Notification that app icon variant changed externally
    AppIconChanged(String),
    /// A second instance attempted to launch and signaled this running instance
    SecondInstanceActivated,
}

pub type HostEventSender = mpsc::UnboundedSender<HostEvent>;
pub type HostEventReceiver = mpsc::UnboundedReceiver<HostEvent>;

/// Parse a Chatwork hash/URL target like `#!rid12345-67890`, `#!rid12345`,
/// `https://www.chatwork.com/#!rid12345-67890`, or `https://kcw.kddi.ne.jp/#!rid12345-67890`
/// into `(room_id, Option<message_id>)`.
pub fn parse_chatwork_target(target: &str) -> Option<(u64, Option<String>)> {
    let trimmed = target.trim();
    // ASCII lowercasing preserves exact UTF-8 byte offsets for every character.
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(idx) = lower.find("#!rid") {
        &trimmed[idx + 5..]
    } else if let Some(idx) = lower.find("rid") {
        &trimmed[idx + 3..]
    } else {
        return None;
    };
    let rest = rest
        .split(&['?', '&', '#', ' ', '/', '\n', '\r', '\t'][..])
        .next()
        .unwrap_or(rest);
    if let Some((room_raw, msg_raw)) = rest.split_once('-') {
        let room_part = room_raw.trim_end_matches(|c: char| !c.is_ascii_digit());
        let room_id = room_part.parse::<u64>().ok().filter(|&id| id > 0)?;
        let msg_part = msg_raw.trim_end_matches(|c: char| !c.is_ascii_digit());
        let msg_id = if !msg_part.is_empty() && msg_part.bytes().all(|b| b.is_ascii_digit()) {
            Some(msg_part.to_string())
        } else {
            None
        };
        Some((room_id, msg_id))
    } else {
        let room_part = rest.trim_end_matches(|c: char| !c.is_ascii_digit());
        let room_id = room_part.parse::<u64>().ok().filter(|&id| id > 0)?;
        Some((room_id, None))
    }
}

/// IPC message types sent between WebView and Rust host (preserved for `--legacy-webview`)
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", content = "payload")]
pub enum IpcMessage {
    ShowNotification {
        #[serde(default)]
        title: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        target: Option<String>,
        #[serde(default)]
        icon: Option<String>,
    },
    SetBadgeCount(u32),
    GoBack,
    GoForward,
    Reload,
    SetZoomFactor(f64),
    CheckForUpdates,
    DownloadUpdate,
    InstallUpdate,
    UpdateUiReady,
    Logout,
    WriteLogError(String),
    SetAppIcon(String),
    OpenMiniApp {
        #[serde(default)]
        url: String,
        #[serde(default)]
        title: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_chatwork_targets() {
        assert_eq!(
            parse_chatwork_target("#!rid123456-987654321"),
            Some((123456, Some("987654321".to_string())))
        );
        assert_eq!(
            parse_chatwork_target("https://www.chatwork.com/#!rid450501794-2185239775869800448"),
            Some((450501794, Some("2185239775869800448".to_string())))
        );
        assert_eq!(
            parse_chatwork_target("https://kcw.kddi.ne.jp/#!rid450501794-2185239775869800448"),
            Some((450501794, Some("2185239775869800448".to_string())))
        );
        assert_eq!(
            parse_chatwork_target("(https://grid.chatwork.com/#!RID450501794-2185239775869800448)."),
            Some((450501794, Some("2185239775869800448".to_string())))
        );
        assert_eq!(
            parse_chatwork_target("https://www.chatwork.com/#!rid42"),
            Some((42, None))
        );
        assert_eq!(
            parse_chatwork_target("#!rid42-notanumber"),
            Some((42, None))
        );
        assert_eq!(parse_chatwork_target("invalid"), None);
    }
}
