//! Root Iced 0.14 Native UI Application Shell for THK-Chat.
//!
//! Wires together:
//! - Core views (`login_view`, `header`, `sidebar`, `timeline`, `message_card`, `composer`, `room_info`)
//! - All modal overlays (`modals::view`, `modals::handle_escape`)
//! - Chatwork Internal Web Protocol (`crate::api`) & Realtime Sync (`RealtimeSyncHandle`)
//! - Ephemeral `--auth-login` & `--mini-app` subprocess launchers
//! - Pure-Rust domain engines (`bbcode`, `folders`, `mention`, `formatting`, `translator`, `file_preview`, `i18n`, `shortcuts`)
//! - Pure-Rust local `redb` cache & `MediaCache` (`crate::storage`)
//! - Native OS integrations (`menu`, `tray`, `taskbar`, `notification`, `downloads`, `save_dialog`, `updater`)

pub mod composer;
pub mod header;
pub mod icons;
#[cfg(any(test, target_os = "macos"))]
mod ime_range;
pub mod login_view;
#[cfg(target_os = "macos")]
mod macos_input;
pub mod message_card;
mod message_selection;
pub mod modals;
pub mod room_info;
pub mod sidebar;
pub mod state;
pub mod theme;
pub mod timeline;
pub mod web_classic;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock, RwLock as StdRwLock};
use std::time::{Duration, Instant};

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use futures::SinkExt;
use iced::alignment;
use iced::keyboard::{self, key};
use iced::mouse;
use iced::widget::{
    button, column, container, mouse_area, operation, row, scrollable, space, stack, text,
    text_editor,
};
use iced::{Element, Event, Length, Padding, Size, Subscription, Task, Theme, window};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

use crate::api::ai::{
    self as api_ai, AiActionKind, AiContextMessage, AiRequest, AiResponse, McpToolInfo,
};
use crate::api::mcp_server::{
    self as api_mcp, McpBookmarkSnapshot, McpBridgeAction, McpMessageSnapshot, McpRoomSnapshot,
    McpServerHandle, McpServerRuntime, McpTaskSnapshot, McpWorkspaceSnapshot,
};
use crate::api::files::{self as api_files, MAX_MEDIA_PREVIEW_BYTES, MAX_OFFICE_PREVIEW_BYTES, MAX_TEXT_PREVIEW_BYTES};
use crate::api::gateway::LoadChatResponse;
use crate::api::models::{
    candidate_avatar_urls, resolve_chatwork_asset_url, resolve_chatwork_cover_url,
    resolve_chatwork_room_icon_url, Account, Bookmark, Category, Contact, ContactRequest,
    FileAttachment, InitLoadData, InviteLinkInfo, Message, Reaction, Room,
    RoomMember as ApiRoomMember, RoomRole as ApiRoomRole, RoomType as ApiRoomType, SearchResult,
    Task as ApiTask, TaskLimitType as ApiTaskLimitType, TaskStatus as ApiTaskStatus,
};
use crate::api::profile as api_profile;
use crate::api::rooms::{CreateGroupRoomRequest, LeaveOrDeleteAction, UpdateRoomSettingsRequest};
use crate::api::sync::{RealtimeSyncHandle, SyncConfig, SyncEvent};
use crate::api::{ApiError, ChatworkClient};
use crate::app::{
    parse_chatwork_target, HostEvent, HostEventReceiver, HostEventSender, APP_NAME,
    ATTENDANCE_MINI_APP_TITLE, ZOOM_MAX, ZOOM_MIN, ZOOM_STEP,
};
use crate::config::{AppConfig, AppIconVariant, ThemeMode, ToolbarButtonKind};
use crate::domain::bbcode;
use crate::domain::file_preview::{
    self, FileCategory as DomainFileCategory, PreviewData, PreviewKind,
};
use crate::domain::folders::{self, CategoryRecord, FolderPreferences};
use crate::domain::formatting;
use crate::domain::i18n::{Language, LanguageSetting};
use crate::domain::mention;
use crate::domain::plugins::{self as domain_plugins, PluginTemplateVars};
use crate::domain::scheduled::{self, ScheduledMessage, ScheduledMessageStatus};
use crate::domain::shortcuts::{
    self, is_record_cancel_key, is_record_reset_key, KeyCombo, ShortcutAction, ShortcutMap,
};
use crate::domain::themes as domain_themes;
use crate::domain::translator::{TranslationError, TranslationResult, Translator};
use crate::downloads::DownloadManager;
use crate::save_dialog::SaveDialog;
use crate::session::SessionBundle;
use crate::storage::media_cache::{
    decode_image_to_rgba_handle_with_max_dim, AnimatedMedia, MediaPurpose,
    FILE_PREVIEW_MAX_DECODED_DIMENSION, INLINE_THUMB_MAX_DECODED_DIMENSION,
};
use crate::storage::LocalStorage;
use crate::ui::state::{
    ActiveModal, AiAssistantState, AiResultEntry, AuthState, BookmarkItem, ChatMessage,
    ContactItem, ContactRequestItem, ContactsModalState, FileCategory, FileItem, FileManagerState,
    FilePreviewContent, FolderEditorMode, FolderEditorState, FolderRoomPickerFilter,
    GlobalSearchModalState, InlineTranslation, McpToolEntry, MemberActionModalState,
    MessagePreviewState, MyProfileFormState, NativeAppState, PendingAttachment, PreviewTarget,
    ProfileField, ProfilePrivacyField, ProviderErrorDetail, ReactionItem, RoomFilter, RoomInfoSection, RoomItem, RoomMember, RoomRole,
    RoomSettingsModalState, RoomSettingsMode, RoomSettingsTab, RoomType, ScheduleMessageModalState,
    ScheduledListModalState, SearchHit, SettingsModalState, SettingsTab, SidebarTab, SyncStatus,
    TaskEditorModalState, TaskGroupMember, TaskItem, TaskLimitType, TaskStatus,
    TasksGlobalModalState, ToastKind, ToolbarScope, TranslatePopoverState, UiMessage,
    UpdateModalState, UserProfile, WebSidebarMode, XlsxSheetData,
};

// One-time bootstrap handoff slots for `iced::application` boot closure and `Subscription::run`.
static BOOT_PAYLOAD: OnceLock<StdMutex<Option<BootPayload>>> = OnceLock::new();
static HOST_RX_SLOT: OnceLock<StdMutex<Option<HostEventReceiver>>> = OnceLock::new();
static SYNC_RX_SLOT: OnceLock<StdMutex<Option<mpsc::UnboundedReceiver<SyncEvent>>>> =
    OnceLock::new();
static MCP_BRIDGE_RX_SLOT: OnceLock<StdMutex<Option<mpsc::UnboundedReceiver<McpBridgeAction>>>> =
    OnceLock::new();
static PUBLIC_ANIMATED_HTTP: OnceLock<reqwest::Client> = OnceLock::new();

struct BootPayload {
    config: AppConfig,
    host_tx: HostEventSender,
    sync_tx: mpsc::UnboundedSender<SyncEvent>,
}

const MEDIA_RETRY_COOLDOWN: Duration = Duration::from_secs(30);
const NOTIFICATION_DEDUP_WINDOW: Duration = Duration::from_secs(5);
const TIMELINE_SCROLLED_UP_SHOW_PX: f32 = 140.0;
const TIMELINE_SCROLLED_UP_HIDE_PX: f32 = 40.0;
const TIMELINE_NEAR_TOP_REL: f32 = 0.90;
const TIMELINE_AUTO_LOAD_OLDER_REL: f32 = 0.93;
const TIMELINE_SCROLL_HOVER_SUPPRESS: Duration = Duration::from_millis(200);
const LOAD_OLDER_COOLDOWN: Duration = Duration::from_millis(1500);

/// Internal runtime message wrapping public [`UiMessage`] plus typed async backend completions.
#[derive(Debug, Clone)]
enum AppMsg {
    Ui(UiMessage),
    Sync(SyncEvent),
    WindowHwndCaptured(isize),
    WarmCacheLoaded(WarmCacheSnapshot),
    SessionChecked(Option<SessionBundle>),
    AuthBundleCaptured(Result<SessionBundle, String>),
    InitLoadRaw(Result<Box<InitLoadData>, ApiError>),
    PeriodicUpdateTick,
    FilesPickedForAttach(u64, Vec<PathBuf>),
    ClipboardImageSaved(u64, Result<PendingAttachment, String>),
    FolderImportFileRead(Result<String, String>),
    RoomMessagesRaw {
        room_id: u64,
        older: bool,
        result: Result<LoadChatResponse, ApiError>,
    },
    RoomMessagesJumpRaw {
        room_id: u64,
        target_message_id: String,
        result: Result<LoadChatResponse, ApiError>,
    },
    /// Pre-navigation validation of a `#!rid...-mid` jump link via `load_chat_around`.
    /// Only switches rooms when the target message actually exists; otherwise keeps user in current room.
    JumpLinkValidated {
        room_id: u64,
        target_message_id: String,
        result: Result<LoadChatResponse, ApiError>,
    },
    RoomMembersRaw {
        room_id: u64,
        result: Result<Vec<ApiRoomMember>, ApiError>,
    },
    RoomTasksRaw {
        room_id: u64,
        result: Result<Vec<ApiTask>, ApiError>,
    },
    RoomFilesRaw {
        room_id: u64,
        result: Result<Vec<FileAttachment>, ApiError>,
    },
    ReactionToggled {
        room_id: u64,
        message_id: String,
        add: bool,
        prev_reactions: Vec<ReactionItem>,
        result: Result<Vec<Reaction>, ApiError>,
    },
    InviteLinkLoaded {
        room_id: u64,
        silent: bool,
        result: Result<InviteLinkInfo, ApiError>,
    },
    RoomPinToggled {
        room_id: u64,
        sticky: bool,
        prev_sticky: bool,
        result: Result<(), String>,
    },
    RoomMuteToggled {
        room_id: u64,
        muted: bool,
        prev_muted: bool,
        result: Result<(), String>,
    },
    DirectChatStarted {
        account_id: u64,
        result: Result<u64, String>,
    },
    TaskDeleted {
        room_id: u64,
        prev_room_tasks: Vec<TaskItem>,
        prev_authoritative_my_tasks_count: Option<u32>,
        result: Result<(), String>,
    },
    RoomReadSynced {
        room_id: u64,
        result: Result<(), ApiError>,
    },
    MessageBookmarkToggled {
        room_id: u64,
        message_id: String,
        add: bool,
        prev_bookmarked: bool,
        prev_bookmarks: Vec<BookmarkItem>,
        result: Result<(), String>,
    },
    FullPageTranslateItem {
        generation: u64,
        message_id: String,
        result: Result<TranslationResult, TranslationError>,
    },
    OpenTempFileFinished(Result<PathBuf, String>),
    DownloadSavePathChosen {
        file: FileItem,
        path: Option<PathBuf>,
    },
    RoomCreated(Result<Room, ApiError>),
    RoomUpdatedResult(Result<Room, ApiError>),
    RoomLeftOrDeleted {
        room_id: u64,
        result: Result<(), ApiError>,
    },
    CategoryMutationDone {
        new_category: Option<Category>,
        deleted_id: Option<String>,
        parent_id: String,
        position: Option<usize>,
        result: Result<String, ApiError>,
    },
    GlobalSearchRaw(Result<Vec<SearchResult>, ApiError>),
    ChatworkAiSearchCompleted {
        request_id: iced::widget::Id,
        result: Result<crate::api::ai_search::Answer, ApiError>,
    },
    TasksGlobalRaw {
        tasks: Result<Vec<ApiTask>, ApiError>,
        bookmarks: Result<Vec<Bookmark>, ApiError>,
    },
    TaskCreatedRaw {
        room_id: u64,
        edited_task_id: Option<u64>,
        result: Result<Vec<ApiTask>, ApiError>,
    },
    ContactsRefreshed {
        contacts: Result<Vec<Contact>, ApiError>,
        requests: Result<Vec<ContactRequest>, ApiError>,
    },
    UserSearchRaw(Result<Vec<Account>, ApiError>),
    /// One decoded image handle stored under one or more lookup keys (e.g. `file:{fid}` + URL).
    MediaBatchLoaded {
        keys: Vec<String>,
        handle: Option<iced::widget::image::Handle>,
    },
    /// Best-effort latest message fetch triggered by a background `UnreadChanged` / `RoomUpdated`
    /// increase so desktop notifications include real sender name + message text + `#!rid-mid` target.
    NotificationPreviewFetched {
        room_id: u64,
        room_name: String,
        unread_delta: u32,
        is_mention: bool,
        result: Result<LoadChatResponse, ApiError>,
    },
    /// Deferred desktop notification dispatched after hydrating missing sender / `[pname:AID]`
    /// accounts via `load_account_info` so notifications show real user names instead of `User #...` / `[pname:]`.
    PendingNotificationHydrated {
        room_id: u64,
        room_name: String,
        message_id: String,
        sender_account_id: u64,
        body: String,
        accounts: Vec<Account>,
    },
    /// Batch profile hydration from `ChatworkClient::load_account_info` for non-contact members & senders.
    AccountsInfoLoaded {
        requested_ids: Vec<u64>,
        result: Result<Vec<Account>, ApiError>,
    },
    /// Fallback category load when `init_load.php` omits custom categories.
    CategoriesFallbackLoaded(Result<Vec<Category>, ApiError>),
    /// AI Assistant request completion (summarize, draft, reply, improve, translate).
    AiCompleted {
        req_id: u64,
        room_id: u64,
        room_name: String,
        title: String,
        insertable: bool,
        reply_prefix: Option<String>,
        result: Result<AiResponse, String>,
    },
    /// AI Provider connection test completion from `SettingsTab::Ai`.
    AiConnectionTested {
        result: Result<AiResponse, String>,
    },
    /// MCP server `tools/list` discovery result from `SettingsTab::Ai`.
    AiMcpToolsLoaded(Result<Vec<McpToolInfo>, String>),
    /// Periodic 5-second tick active ONLY while at least one `Pending` scheduled message exists.
    ScheduledDispatchTick,
    /// Scheduled message send completion (auto-dispatch or manual "Send now").
    ScheduledMessageDispatched {
        id: String,
        room_id: u64,
        room_name: String,
        result: Result<Option<Message>, String>,
    },
    /// Built-in stateless MCP server startup/status result.
    McpServerStatusChanged {
        generation: u64,
        running: bool,
        port: Option<u16>,
        error: Option<String>,
    },
    /// Action bridged from an external MCP client (Gemini Web / Claude.ai / ChatGPT) into the UI.
    McpBridgeEvent(McpBridgeAction),
    /// Async native file-picker result when importing Gemini Web Cookie JSON/TXT.
    GeminiWebCookieFilePicked(Option<Result<String, String>>),
    /// Dynamic web/provider model-list fetch result for `SettingsTab::Ai`.
    AiModelsFetched {
        provider_id: String,
        result: Result<Vec<String>, String>,
    },
    /// Composer send / edit / attachment upload completion (supports optimistic pending reconciliation).
    ComposerMessageSent {
        room_id: u64,
        generation: u64,
        pending_id: Option<String>,
        original_text: String,
        result: Result<Option<ChatMessage>, String>,
    },
    /// Async native file-picker result when importing an external JSON theme plugin.
    ThemePluginFilePicked(Option<Result<(String, String), String>>),
    /// Async native Save dialog result when exporting the active theme as a JSON template.
    ThemeTemplateExported(Option<Result<PathBuf, String>>),
    /// Async native file-picker result when importing a standalone `plugin.json`.
    PluginManifestPicked(Option<Result<(String, String), String>>),
    /// Async native folder-picker result when importing a plugin folder.
    PluginFolderPicked(Option<PathBuf>),
    /// Async plugin / native module action completion.
    PluginActionFinished {
        plugin_name: String,
        slash_token: Option<String>,
        result: Result<crate::plugins::PluginActionOutcome, String>,
    },
    /// Official Chatwork animated emoticon/reaction GIF fetch completion (`emo_*.gif`).
    AnimatedEmoticonLoaded {
        filename: String,
        result: Result<AnimatedMedia, String>,
    },
    /// Animation frame tick (80ms, active ONLY while window is focused/visible and animations are active).
    AnimationTick,
    /// Full member profile fetch completion (`get_account_info.php?get_private_data=1`).
    MemberProfileLoaded {
        account_id: u64,
        result: Result<Option<Account>, ApiError>,
    },
}

#[derive(Debug, Clone, Default)]
struct WarmCacheSnapshot {
    my_profile: Option<Account>,
    rooms: Vec<Room>,
    contacts: Vec<Contact>,
    categories: Vec<Category>,
    drafts: HashMap<u64, String>,
    last_room_id: Option<u64>,
    folder_prefs: Option<FolderPreferences>,
}

/// Top-level Iced 0.14 Native UI state container.
struct NativeApp {
    state: NativeAppState,
    host_tx: HostEventSender,
    client: Option<ChatworkClient>,
    storage: Option<LocalStorage>,
    translator: Translator,
    sync_handle: Option<RealtimeSyncHandle>,
    sync_tx: mpsc::UnboundedSender<SyncEvent>,
    updater: crate::updater::Controller,
    download_manager: DownloadManager,
    window_hwnd: isize,
    tray_icon: Option<tray_icon::TrayIcon>,
    app_menu: Option<muda::Menu>,
    taskbar_mgr: crate::taskbar::TaskbarManager,
    full_page_translate_gen: u64,
    /// True while the main window is hidden to the system tray / menu bar.
    window_hidden: bool,
    /// Last notified `message_id` per room to guarantee zero duplicate notifications.
    last_notified_message_id: HashMap<u64, String>,
    /// Last notification timestamp per room to coalesce back-to-back `NewMessages` + `UnreadChanged`.
    last_notified_room_at: HashMap<u64, Instant>,
    /// Cached API contacts map for enriching room member/file parsers.
    api_contacts: HashMap<u64, Account>,
    /// Account IDs already resolved via `load_account_info` (prevents repeated fetches for avatar-less accounts).
    accounts_fetched: HashSet<u64>,
    /// Room IDs whose `get_room_members_with_fallback` call is currently in flight.
    members_fetch_inflight: HashSet<u64>,
    /// Room IDs whose member list has already been fetched in the current session/refresh cycle.
    members_fetched: HashSet<u64>,
    /// Last timestamp when `LoadOlderMessages` fired a network fetch (1.5s cooldown prevents duplicate bursts).
    last_load_older_at: Option<Instant>,
    /// Unread message counts captured on room switch before `MarkRoomRead` clears them,
    /// used to place `unread_divider_message_id` cleanly once messages arrive.
    pending_unread_counts: HashMap<u64, u32>,
    /// Pending jump target received before rooms/messages finished loading.
    pending_jump_target: Option<(u64, Option<String>)>,
    /// Active jump-to-message target currently awaiting `load_chat_around` completion.
    pending_jump_message: Option<(u64, String)>,
    /// MRU room order (front = most recently active) used to bound in-memory room caches.
    recent_room_order: Vec<u64>,
    /// Monotonic request ID for ignoring stale/superseded AI assistant responses.
    next_ai_req_id: u64,
    active_ai_req_id: Option<u64>,
    /// Monotonic ID for `AiResultEntry` items stored in `state.ai.recent_results`.
    next_ai_result_id: u64,
    /// Built-in stateless MCP Server runtime shared with the HTTP listener.
    mcp_server_runtime: Arc<McpServerRuntime>,
    /// Active MCP Server handle slot (kept behind Mutex so `AppMsg` stays `Clone + Debug`).
    mcp_server_handle_slot: Arc<StdMutex<Option<McpServerHandle>>>,
    /// Monotonic generation guard preventing stale start attempts from leaking a bound listener.
    mcp_server_gen: Arc<AtomicU64>,
    /// Monotonic sequence counter for optimistic local pending message IDs (`pending-{rid}-{seq}`).
    next_pending_msg_seq: u64,
    /// Official Chatwork animated emoticon/reaction filenames currently downloading.
    animated_emoticons_inflight: HashSet<String>,
    /// Guards one-time deferred native macOS menu bar & tray initialization on `WindowOpened`
    /// (after `winit::EventLoop::run_app()` starts so winit does not overwrite `NSApp.mainMenu`).
    #[cfg(target_os = "macos")]
    macos_menu_tray_initialized: bool,
}

/// Entry point called by `src/main.rs` to launch the 100% Pure Rust Iced 0.14 Native UI.
pub fn run_native_app(
    config: AppConfig,
    host_tx: HostEventSender,
    host_rx: HostEventReceiver,
) -> iced::Result {
    let wp = &config.window_params;
    let initial_size = Size::new(
        (wp.width.max(960)) as f32,
        (wp.height.max(640)) as f32,
    );
    let initial_maximized = wp.maximized;
    let icon_variant = config.icon_variant().as_str().to_string();
    let initial_font_preset = config.font_preset.clone();
    theme::set_active_font_preset(&initial_font_preset);
    theme::set_chatwork_web_ui_mode(theme::theme_id_uses_web_ui(
        &config.active_theme_id,
        &[],
    ));

    let (rgba, w, h) = crate::tray::load_window_icon_rgba_for_variant(&icon_variant);
    let window_icon = window::icon::from_rgba(rgba, w, h).ok();

    let (sync_tx, sync_rx) = mpsc::unbounded_channel::<SyncEvent>();

    *HOST_RX_SLOT.get_or_init(|| StdMutex::new(None)).lock().unwrap() = Some(host_rx);
    *SYNC_RX_SLOT.get_or_init(|| StdMutex::new(None)).lock().unwrap() = Some(sync_rx);
    *BOOT_PAYLOAD.get_or_init(|| StdMutex::new(None)).lock().unwrap() = Some(BootPayload {
        config,
        host_tx,
        sync_tx,
    });

    let win_settings = window::Settings {
        size: initial_size,
        min_size: Some(Size::new(900.0, 600.0)),
        maximized: initial_maximized,
        position: window::Position::Centered,
        icon: window_icon,
        exit_on_close_request: false,
        ..window::Settings::default()
    };

    iced::application(NativeApp::boot, NativeApp::update, NativeApp::view)
        .title(NativeApp::title)
        .theme(NativeApp::theme)
        .subscription(NativeApp::subscription)
        .scale_factor(NativeApp::scale_factor)
        .default_font(theme::active_ui_font())
        .window(win_settings)
        .antialiasing(true)
        .run()
}

impl NativeApp {
    fn boot() -> (Self, Task<AppMsg>) {
        let payload = BOOT_PAYLOAD
            .get()
            .and_then(|m| m.lock().ok())
            .and_then(|mut g| g.take())
            .expect("BootPayload must be initialized before run_native_app");

        let config = payload.config;
        #[cfg(not(target_os = "macos"))]
        let icon_variant = config.icon_variant().as_str().to_string();
        let download_manager = DownloadManager::new(config.download_dir.as_deref());

        let storage = match LocalStorage::open_default() {
            Ok(s) => Some(s),
            Err(err) => {
                warn!("Failed to open LocalStorage (continuing without local cache): {err}");
                None
            }
        };

        // Construct tray icon and menu bar on the main UI thread.
        // On macOS, `iced_winit` calls `boot()` BEFORE `winit::EventLoop::run_app()`, which would
        // overwrite `NSApp.mainMenu` on launch — defer both to `UiMessage::WindowOpened`.
        #[cfg(not(target_os = "macos"))]
        let tray_icon = crate::tray::build_tray_for_variant(&icon_variant);
        #[cfg(target_os = "macos")]
        let tray_icon = None;

        #[cfg(not(target_os = "macos"))]
        let app_menu = Some(crate::menu::build_native_menu_bar());
        #[cfg(target_os = "macos")]
        let app_menu = None;

        let mut state = NativeAppState::new(config);
        state.rebuild_folder_tree();
        {
            let mut loaded = crate::plugins::ModuleRegistry::with_builtin_modules().list_manifests();
            let (external, plugin_errors) = domain_plugins::load_external_plugins();
            loaded.extend(external);
            state.loaded_plugins = loaded;
            state.plugin_errors = plugin_errors;
            let (custom_themes, theme_plugin_errors) = domain_themes::load_custom_theme_plugins();
            state.custom_themes = custom_themes;
            state.theme_plugin_errors = theme_plugin_errors;
            let all_custom = state.all_available_custom_themes();
            let (eff_id, name, pal) = theme::resolve_theme_palette(
                &state.config.active_theme_id,
                state.config.theme_mode,
                state.system_is_dark,
                &all_custom,
            );
            theme::set_active_theme(&name, pal);
            theme::set_chatwork_web_ui_mode(theme::theme_id_uses_web_ui(&eff_id, &all_custom));
        }
        state.ai.api_keys = crate::session::load_ai_keys();
        state.scheduled_messages = scheduled::load_scheduled_messages();
        let missed_scheduled_count = state
            .scheduled_messages
            .iter()
            .filter(|m| matches!(m.status, ScheduledMessageStatus::Missed))
            .count();
        let missed_toast_id = if missed_scheduled_count > 0 {
            Some(state.push_toast(
                format!(
                    "Có {missed_scheduled_count} tin nhắn hẹn giờ đã quá hạn khi ứng dụng đóng. Mở danh sách hẹn giờ để gửi hoặc hủy."
                ),
                ToastKind::Warning,
            ))
        } else {
            None
        };

        let mcp_secret = crate::session::ensure_mcp_server_key()
            .unwrap_or_else(|_| crate::session::generate_mcp_secret_key());
        let (mcp_bridge_tx, mcp_bridge_rx) = mpsc::unbounded_channel::<McpBridgeAction>();
        *MCP_BRIDGE_RX_SLOT
            .get_or_init(|| StdMutex::new(None))
            .lock()
            .unwrap() = Some(mcp_bridge_rx);
        let mcp_server_runtime = Arc::new(McpServerRuntime {
            snapshot: Arc::new(StdRwLock::new(McpWorkspaceSnapshot::default())),
            client: Arc::new(StdRwLock::new(None)),
            bridge_tx: mcp_bridge_tx,
            secret_key: Arc::new(StdRwLock::new(mcp_secret)),
            allow_write_tools: Arc::new(AtomicBool::new(state.config.mcp_server.allow_write_tools)),
        });
        let mcp_auto_start = state.config.mcp_server.enabled;

        let mut app = Self {
            state,
            host_tx: payload.host_tx,
            client: None,
            storage: storage.clone(),
            translator: Translator::new(),
            sync_handle: None,
            sync_tx: payload.sync_tx,
            updater: crate::updater::Controller::new(),
            download_manager,
            window_hwnd: 0,
            tray_icon,
            app_menu,
            taskbar_mgr: crate::taskbar::TaskbarManager::new(),
            full_page_translate_gen: 0,
            window_hidden: false,
            last_notified_message_id: HashMap::new(),
            last_notified_room_at: HashMap::new(),
            api_contacts: HashMap::new(),
            accounts_fetched: HashSet::new(),
            members_fetch_inflight: HashSet::new(),
            members_fetched: HashSet::new(),
            last_load_older_at: None,
            pending_unread_counts: HashMap::new(),
            pending_jump_target: None,
            pending_jump_message: None,
            recent_room_order: Vec::new(),
            next_ai_req_id: 1,
            active_ai_req_id: None,
            next_ai_result_id: 1,
            mcp_server_runtime,
            mcp_server_handle_slot: Arc::new(StdMutex::new(None)),
            mcp_server_gen: Arc::new(AtomicU64::new(0)),
            next_pending_msg_seq: 1,
            animated_emoticons_inflight: HashSet::new(),
            #[cfg(target_os = "macos")]
            macos_menu_tray_initialized: false,
        };

        let mut startup_tasks: Vec<Task<AppMsg>> = Vec::new();
        if mcp_auto_start {
            startup_tasks.push(app.start_mcp_server_task());
        }
        if let Some(tid) = missed_toast_id {
            startup_tasks.push(Task::perform(
                async move {
                    tokio::time::sleep(Duration::from_secs(8)).await;
                },
                move |_| AppMsg::Ui(UiMessage::DismissToast(tid)),
            ));
        }

        // 1. Read system theme once at startup
        startup_tasks.push(
            iced::system::theme()
                .map(|mode| AppMsg::Ui(UiMessage::SystemThemeChanged(mode))),
        );

        // 2. Warm-load local redb cache for instant (<200ms) UI/offline preview readiness
        if let Some(store) = storage {
            startup_tasks.push(Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || load_warm_cache(&store))
                        .await
                        .unwrap_or_default()
                },
                AppMsg::WarmCacheLoaded,
            ));
        }

        // 3. Load encrypted session bundle (Windows DPAPI / Unix 0600 vault) — ZERO WebView spawned
        startup_tasks.push(Task::perform(
            async move {
                tokio::task::spawn_blocking(|| crate::session::load_session().ok().flatten())
                    .await
                    .ok()
                    .flatten()
            },
            AppMsg::SessionChecked,
        ));

        // 4. Non-interactive OTA update check 15 seconds after boot
        startup_tasks.push(Task::perform(
            async move {
                tokio::time::sleep(Duration::from_secs(15)).await;
            },
            |_| AppMsg::PeriodicUpdateTick,
        ));

        (app, Task::batch(startup_tasks))
    }

    fn title(&self) -> String {
        if self.state.total_unread_count > 0 {
            format!(
                "[{}] {}",
                crate::notification::format_badge_count(self.state.total_unread_count),
                APP_NAME
            )
        } else {
            APP_NAME.to_string()
        }
    }

    fn theme(&self) -> Theme {
        theme::iced_theme(self.state.is_dark())
    }

    fn scale_factor(&self) -> f32 {
        self.state
            .config
            .zoom_factor
            .clamp(ZOOM_MIN, ZOOM_MAX) as f32
    }

    fn subscription(&self) -> Subscription<AppMsg> {
        let mut subs = vec![
            Subscription::run(host_event_stream),
            Subscription::run(sync_event_stream),
            Subscription::run(mcp_bridge_event_stream),
            window::open_events().map(|id| AppMsg::Ui(UiMessage::WindowOpened(id))),
            iced::system::theme_changes()
                .map(|m| AppMsg::Ui(UiMessage::SystemThemeChanged(m))),
            iced::event::listen_with(filter_runtime_event),
            iced::time::every(Duration::from_secs(6 * 60 * 60)).map(|_| AppMsg::PeriodicUpdateTick),
        ];

        if self.state.resizing_sidebar || self.state.resizing_right_panel {
            subs.push(iced::event::listen_with(filter_splitter_drag_event));
        }

        if self
            .state
            .scheduled_messages
            .iter()
            .any(|m| m.status == ScheduledMessageStatus::Pending)
        {
            subs.push(
                iced::time::every(Duration::from_secs(5))
                    .map(|_| AppMsg::ScheduledDispatchTick),
            );
        }

        if self.state.window_focused
            && !self.window_hidden
            && should_run_animation_tick_state(&self.state)
        {
            subs.push(
                iced::time::every(Duration::from_millis(80)).map(|_| AppMsg::AnimationTick),
            );
        }

        Subscription::batch(subs)
    }

    // ========================================================================
    // Root View Composition (Login vs 3-Column Chatwork Workspace + Overlays)
    // ========================================================================

    fn view(&self) -> Element<'_, AppMsg> {
        let ui_root = self.view_ui();
        ui_root.map(AppMsg::Ui)
    }

    fn view_ui(&self) -> Element<'_, UiMessage> {
        let is_workspace =
            self.state.auth == AuthState::Authenticated || self.state.offline_preview_mode;

        #[cfg(target_os = "macos")]
        macos_input::allow_editor(if is_workspace {
            match &self.state.active_modal {
                ActiveModal::None => self.state.active_room()
                    .filter(|room| !room.is_readonly())
                    .map(|room| macos_input::Editor::Composer(room.room_id)),
                ActiveModal::TaskEditor(_) => Some(macos_input::Editor::Task),
                _ => None,
            }
        } else {
            None
        });

        let base: Element<'_, UiMessage> = if !is_workspace {
            login_view::view(&self.state)
        } else if theme::is_chatwork_web_ui_mode() {
            web_classic::view(&self.state)
        } else {
            let p = theme::palette(self.state.is_dark());

            // Center column: Timeline + Divider + Composer.
            // ALWAYS keeps the exact 3-child `container(...)` structure whether the composer is
            // hidden (read-only / no room), collapsed, or expanded so Iced NEVER resets `Scrollable` state!
            // `composer::view` already renders its own 1px top border rule, so `divider_el` stays 0px
            // to prevent a 2px double divider line while keeping the exact widget tree depth intact.
            let composer_hidden = self.state.active_room().is_none_or(|r| r.is_readonly());
            let divider_el = container(space().width(Length::Fill).height(Length::Fixed(0.0)))
                .width(Length::Fill)
                .height(Length::Fixed(0.0));
            let (timeline_h, composer_h) = if composer_hidden {
                (Length::Fill, Length::Fixed(0.0))
            } else if self.state.composer.expanded {
                (Length::FillPortion(25), Length::FillPortion(75))
            } else {
                (Length::Fill, Length::Shrink)
            };
            let center_col = column![
                container(
                    stack![
                        timeline::view(&self.state),
                        composer::mention_overlay(&self.state),
                    ]
                    .width(Length::Fill)
                    .height(Length::Fill),
                )
                .width(Length::Fill)
                .height(timeline_h),
                divider_el,
                container(composer::view(&self.state))
                    .width(Length::Fill)
                    .height(composer_h)
                    .clip(composer_hidden),
            ]
            .width(Length::Fill)
            .height(Length::Fill);

            let mut workspace_row = row![].width(Length::Fill).height(Length::Fill);

            // Collapsible Left Room Sidebar + splitter handle (supported across ALL themes)
            if !self.state.web_sidebar_collapsed {
                let left_splitter = mouse_area(
                    container(space().width(Length::Fixed(4.0)).height(Length::Fill))
                        .width(Length::Fixed(4.0))
                        .height(Length::Fill)
                        .style(theme::splitter_handle),
                )
                .interaction(mouse::Interaction::ResizingHorizontally)
                .on_press(UiMessage::StartResizeSidebar);

                workspace_row = workspace_row
                    .push(sidebar::view(&self.state))
                    .push(left_splitter);
            }

            workspace_row = workspace_row.push(center_col);

            // Collapsible Right Room Info panel + splitter handle
            if self.state.config.show_right_panel {
                let right_splitter = mouse_area(
                    container(space().width(Length::Fixed(4.0)).height(Length::Fill))
                        .width(Length::Fixed(4.0))
                        .height(Length::Fill)
                        .style(theme::splitter_handle),
                )
                .interaction(mouse::Interaction::ResizingHorizontally)
                .on_press(UiMessage::StartResizeRightPanel);

                workspace_row = workspace_row
                    .push(right_splitter)
                    .push(room_info::view(&self.state));
            }

            let mut main_col = column![].width(Length::Fill).height(Length::Fill);
            if self.state.config.show_header {
                main_col = main_col.push(header::view(&self.state));
            }
            main_col = main_col.push(
                container(workspace_row)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(p.timeline_bg.into()),
                        ..Default::default()
                    }),
            );
            main_col.into()
        };

        let mut layers = stack![base].width(Length::Fill).height(Length::Fill);

        // Floating Header Profile Dropdown Menu
        if is_workspace {
            if let Some(profile_overlay) = header::profile_menu_overlay(&self.state) {
                layers = layers.push(profile_overlay);
            }
        }

        // Active Modal Dialog / Popover Overlay
        if let Some(modal_overlay) = modals::view(&self.state) {
            layers = layers.push(modal_overlay);
        }

        // Bottom-right Toast Notifications Stack
        if !self.state.toasts.is_empty() {
            layers = layers.push(self.view_toasts());
        }

        layers.into()
    }

    fn view_toasts(&self) -> Element<'_, UiMessage> {
        let p = theme::palette(self.state.is_dark());
        let mut toast_col = column![]
            .spacing(8.0)
            .align_x(alignment::Horizontal::Right);

        for toast in &self.state.toasts {
            let is_error = toast.kind == ToastKind::Error;
            let (_toast_bg, toast_fg, toast_close_fg) = theme::toast_colors(&p, is_error);
            let accent = match toast.kind {
                ToastKind::Info => theme::hex(0x60A5FA),
                ToastKind::Success => theme::hex(0x34D399),
                ToastKind::Warning => theme::hex(0xFBBF24),
                ToastKind::Error => theme::hex(0xFECACA),
            };
            let card = container(
                row![
                    container(space().width(Length::Fixed(4.0)).height(Length::Fixed(20.0)))
                        .style(move |_| container::Style {
                            background: Some(accent.into()),
                            border: iced::border::rounded(2.0),
                            ..Default::default()
                        }),
                    text(&toast.message)
                        .size(13)
                        .color(toast_fg)
                        .shaping(text::Shaping::Advanced),
                    button(icons::icon(icons::close(), 12.0, toast_close_fg))
                        .padding(3)
                        .style(theme::toast_close_button(is_error))
                        .on_press(UiMessage::DismissToast(toast.id)),
                ]
                .spacing(10.0)
                .align_y(alignment::Vertical::Center),
            )
            .max_width(400.0)
            .padding([9, 12])
            .style(theme::toast_card(is_error));

            toast_col = toast_col.push(card);
        }

        container(toast_col)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(alignment::Horizontal::Right)
            .align_y(alignment::Vertical::Bottom)
            .padding(Padding {
                top: 16.0,
                right: 18.0,
                bottom: 18.0,
                left: 16.0,
            })
            .into()
    }

    // ========================================================================
    // Update Dispatcher
    // ========================================================================

    fn update(&mut self, msg: AppMsg) -> Task<AppMsg> {
        match msg {
            AppMsg::Ui(ui_msg) => self.handle_ui_message(ui_msg),
            AppMsg::Sync(sync_ev) => self.handle_sync_event(sync_ev),
            AppMsg::WindowHwndCaptured(hwnd) => {
                self.window_hwnd = hwnd;
                #[cfg(windows)]
                if hwnd != 0 {
                    if let Some(ref menu) = self.app_menu {
                        if let Err(err) = crate::menu::init_menu_for_hwnd(menu, hwnd) {
                            warn!("Failed to attach native menu bar to HWND: {err}");
                        }
                    }
                    self.taskbar_mgr
                        .set_badge_hwnd(hwnd, self.state.total_unread_count);
                }
                Task::none()
            }
            AppMsg::WarmCacheLoaded(snap) => self.apply_warm_cache(snap),
            AppMsg::SessionChecked(Some(bundle)) => {
                let normalized = bundle.normalized_base_url();
                if crate::auth_helper::is_allowed_chatwork_host(&normalized) {
                    self.state.host_url = normalized;
                } else {
                    self.state.host_url = crate::app::CHATWORK_URL.to_string();
                }
                match ChatworkClient::from_session(&bundle) {
                    Ok(client) => {
                        self.client = Some(client.clone());
                        self.sync_mcp_client();
                        self.rebind_media_cache(client.http_client().clone());
                        self.fetch_init_load()
                    }
                    Err(err) => {
                        warn!("Stored session could not initialize ChatworkClient: {err}");
                        self.state.auth = AuthState::LoggedOut {
                            error: Some(err.to_string()),
                        };
                        Task::none()
                    }
                }
            }
            AppMsg::SessionChecked(None) => {
                if matches!(self.state.auth, AuthState::CheckingSession) {
                    self.state.auth = AuthState::LoggedOut { error: None };
                }
                Task::none()
            }
            AppMsg::AuthBundleCaptured(Ok(bundle)) => {
                let host = bundle.normalized_base_url();
                if !crate::auth_helper::is_allowed_chatwork_host(&host) {
                    self.state.auth = AuthState::LoggedOut {
                        error: Some(format!("Host Chatwork không hợp lệ: {host}")),
                    };
                    return Task::none();
                }
                self.state.host_url = host.clone();
                self.state.config.chatwork_host = host;
                self.state.config.save();

                if let Err(err) = crate::session::save_session(&bundle) {
                    warn!("Failed to persist encrypted session: {err}");
                }

                match ChatworkClient::from_session(&bundle) {
                    Ok(client) => {
                        self.client = Some(client.clone());
                        self.sync_mcp_client();
                        self.rebind_media_cache(client.http_client().clone());
                        self.state.offline_preview_mode = false;
                        self.state.auth = AuthState::CheckingSession;
                        self.fetch_init_load()
                    }
                    Err(err) => {
                        self.state.auth = AuthState::LoggedOut {
                            error: Some(err.to_string()),
                        };
                        Task::none()
                    }
                }
            }
            AppMsg::AuthBundleCaptured(Err(err)) => {
                self.state.auth = AuthState::LoggedOut {
                    error: if err.is_empty() { None } else { Some(err) },
                };
                Task::none()
            }
            AppMsg::InitLoadRaw(Ok(data)) => self.apply_init_load(*data),
            AppMsg::InitLoadRaw(Err(err)) => {
                if err.is_session_expired() {
                    self.transition_session_expired(err.to_string());
                } else if self.state.auth != AuthState::Authenticated {
                    self.state.auth = AuthState::LoggedOut {
                        error: Some(err.to_string()),
                    };
                } else {
                    return self.toast(format!("Không thể đồng bộ dữ liệu: {err}"), ToastKind::Error);
                }
                Task::none()
            }
            AppMsg::PeriodicUpdateTick => {
                self.updater.check_host(false, self.host_tx.clone());
                self.state.updater_status = self.updater.status.clone();
                Task::none()
            }
            AppMsg::FilesPickedForAttach(generation, paths)
                if generation == self.state.composer_room_generation =>
            {
                for path in paths {
                    self.push_pending_attachment(path);
                }
                Task::none()
            }
            AppMsg::ClipboardImageSaved(generation, Ok(att))
                if generation == self.state.composer_room_generation
                    && !self.state.composer.sending
                    && self.state.active_room().is_some_and(|room| !room.is_readonly()) =>
            {
                self.state.composer.pending_attachments.push(att);
                self.toast("Đã dán ảnh từ clipboard vào danh sách đính kèm.", ToastKind::Success)
            }
            AppMsg::ClipboardImageSaved(generation, Err(err))
                if generation == self.state.composer_room_generation =>
            {
                self.toast(err, ToastKind::Warning)
            }
            AppMsg::FilesPickedForAttach(..) | AppMsg::ClipboardImageSaved(..) => Task::none(),
            AppMsg::FolderImportFileRead(Ok(json_text)) => {
                self.handle_ui_message(UiMessage::SettingsImportFoldersJsonChanged(json_text))
            }
            AppMsg::FolderImportFileRead(Err(err)) => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.import_error = Some(err);
                }
                Task::none()
            }
            AppMsg::RoomMessagesRaw {
                room_id,
                older,
                result,
            } => self.handle_room_messages_raw(room_id, older, result),
            AppMsg::RoomMessagesJumpRaw {
                room_id,
                target_message_id,
                result,
            } => self.handle_room_messages_jump_raw(room_id, target_message_id, result),
            AppMsg::JumpLinkValidated {
                room_id,
                target_message_id,
                result,
            } => self.handle_jump_link_validated(room_id, target_message_id, result),
            AppMsg::RoomMembersRaw { room_id, result } => {
                self.members_fetch_inflight.remove(&room_id);
                match result {
                    Ok(members) => {
                        self.members_fetched.insert(room_id);
                        let base_url = self.state.host_url.clone();
                        let mut urls: Vec<String> = Vec::new();
                        let mut ui_members: Vec<RoomMember> = Vec::with_capacity(members.len());
                        for m in members {
                            let ui_m = api_member_to_ui(m, &base_url);
                            if !ui_m.avatar_url.is_empty() {
                                urls.push(ui_m.avatar_url.clone());
                            }
                            self.upsert_known_account_from_member(&ui_m);
                            ui_members.push(ui_m);
                        }
                        self.sync_room_roles_from_members(room_id, &ui_members);
                        self.state.room_members.insert(room_id, ui_members);
                        if let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal {
                            if rs.mode == RoomSettingsMode::EditRoom(room_id)
                                && rs.member_roles.is_empty()
                            {
                                if let Some(loaded) = self.state.room_members.get(&room_id) {
                                    for m in loaded {
                                        if m.account_id > 0 {
                                            rs.member_roles.insert(m.account_id, m.role);
                                        }
                                    }
                                }
                            }
                        }
                        self.backfill_room_messages_from_known_accounts(room_id);
                        self.refresh_mention_candidates();
                        let missing = self.collect_missing_account_ids_for_room(room_id, &[]);
                        let mut tasks = Vec::new();
                        if !urls.is_empty() {
                            tasks.push(self.fetch_media_urls(urls));
                        }
                        if !missing.is_empty() {
                            tasks.push(self.fetch_missing_accounts(missing));
                        }
                        if self.state.composer.mention_query.is_some() {
                            tasks.push(operation::focus(self.state.composer.editor_id.clone()));
                        }
                        return Task::batch(tasks);
                    }
                    Err(err) => {
                        warn!("get_room_members(room_id={room_id}) failed: {err}");
                        if err.is_session_expired() {
                            self.transition_session_expired(err.to_string());
                        }
                        if self.state.composer.mention_query.is_some() {
                            return operation::focus(self.state.composer.editor_id.clone());
                        }
                    }
                }
                Task::none()
            }
            AppMsg::RoomTasksRaw { room_id, result } => {
                if self.state.active_room_id == Some(room_id) {
                    self.state.room_info.tasks_loading = false;
                }
                match result {
                    Ok(tasks) => {
                        let ui_tasks: Vec<TaskItem> = tasks
                            .into_iter()
                            .map(|t| self.api_task_to_ui(t))
                            .collect();
                        let mut account_ids: Vec<u64> = Vec::new();
                        let mut avatar_urls: Vec<String> = Vec::new();
                        for t in &ui_tasks {
                            if t.assignee_account_id > 0 {
                                account_ids.push(t.assignee_account_id);
                                if !t.assignee_avatar_url.is_empty() {
                                    avatar_urls.push(t.assignee_avatar_url.clone());
                                }
                            }
                            if t.assigned_by_account_id > 0 {
                                account_ids.push(t.assigned_by_account_id);
                                let assigner_av =
                                    self.state.resolve_account_avatar_url(t.assigned_by_account_id);
                                if !assigner_av.is_empty() {
                                    avatar_urls.push(assigner_av);
                                }
                            }
                            for gm in &t.group_assignments {
                                if gm.account_id > 0 {
                                    account_ids.push(gm.account_id);
                                    if !gm.avatar_url.is_empty() {
                                        avatar_urls.push(gm.avatar_url.clone());
                                    }
                                }
                            }
                        }
                        self.state.tasks_by_room.insert(room_id, ui_tasks);
                        recompute_room_task_counts(&mut self.state, room_id);
                        self.sync_os_badges();
                        self.sync_mcp_snapshot();

                        let mut tasks_out: Vec<Task<AppMsg>> = Vec::new();
                        if !account_ids.is_empty() {
                            tasks_out.push(self.fetch_missing_accounts(account_ids));
                        }
                        if !avatar_urls.is_empty() {
                            tasks_out.push(self.fetch_media_urls(avatar_urls));
                        }
                        if !tasks_out.is_empty() {
                            return Task::batch(tasks_out);
                        }
                    }
                    Err(err) => {
                        warn!("get_room_tasks(room_id={room_id}) failed: {err}");
                        if err.is_session_expired() {
                            self.transition_session_expired(err.to_string());
                        }
                    }
                }
                Task::none()
            }
            AppMsg::RoomFilesRaw { room_id, result } => {
                match result {
                    Ok(files) => {
                        let ui_files: Vec<FileItem> = files
                            .into_iter()
                            .map(|f| self.api_file_to_ui(f))
                            .collect();
                        let image_file_ids: Vec<(u64, Option<String>)> = ui_files
                            .iter()
                            .filter(|f| {
                                f.category == FileCategory::Images
                                    || f.thumbnail_url.as_deref().is_some_and(|u| !u.is_empty())
                            })
                            .map(|f| (f.file_id, Some(f.filename.clone())))
                            .collect();
                        self.merge_room_files(room_id, ui_files);
                        let merged_files = self.state.files_for_room(room_id).to_vec();
                        if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                            if fm.room_id == room_id {
                                fm.files = merged_files;
                                fm.loading = false;
                                fm.error = None;
                            }
                        }
                        let mut tasks = Vec::new();
                        if !image_file_ids.is_empty() {
                            tasks.push(self.fetch_inline_file_media(room_id, image_file_ids));
                        }
                        // Also retry any inline media tags in loaded messages now that `files_by_room` has URLs.
                        if let Some(msgs) = self.state.messages_by_room.get(&room_id).cloned() {
                            tasks.push(self.fetch_inline_media_for_messages(room_id, &msgs));
                        }
                        return Task::batch(tasks);
                    }
                    Err(err) => {
                        if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                            if fm.room_id == room_id {
                                fm.loading = false;
                                fm.error = Some(err.to_string());
                            }
                        }
                    }
                }
                Task::none()
            }
            AppMsg::ReactionToggled {
                room_id,
                message_id,
                add,
                prev_reactions,
                result,
            } => {
                let my_id = self.state.my_account_id();
                match result {
                    Ok(reactions) => {
                        if let Some(msgs) = self.state.messages_by_room.get_mut(&room_id) {
                            if let Some(msg) = msgs.iter_mut().find(|m| m.message_id == message_id)
                            {
                                reconcile_reaction_toggle_result(
                                    &mut msg.reactions,
                                    add,
                                    prev_reactions,
                                    Some(reactions),
                                    my_id,
                                );
                            }
                        }
                        self.persist_room_messages_async(room_id);
                self.sync_mcp_snapshot();
                    }
                    Err(err) => {
                        if let Some(msgs) = self.state.messages_by_room.get_mut(&room_id) {
                            if let Some(msg) = msgs.iter_mut().find(|m| m.message_id == message_id)
                            {
                                reconcile_reaction_toggle_result(
                                    &mut msg.reactions,
                                    add,
                                    prev_reactions,
                                    None,
                                    my_id,
                                );
                            }
                        }
                        return self.handle_api_error("Cập nhật reaction thất bại", err);
                    }
                }
                Task::none()
            }
            AppMsg::InviteLinkLoaded {
                room_id,
                silent,
                result,
            } => {
                apply_invite_link_loaded(
                    &mut self.state.rooms,
                    &mut self.state.active_modal,
                    room_id,
                    silent,
                    result,
                );
                Task::none()
            }
            AppMsg::RoomPinToggled {
                room_id,
                sticky,
                prev_sticky,
                result,
            } => match reconcile_room_pin_result(
                &mut self.state.rooms,
                room_id,
                sticky,
                prev_sticky,
                result,
            ) {
                Ok(toast_msg) => {
                    self.persist_room_sticky_async(room_id, sticky);
                    self.toast(toast_msg, ToastKind::Success)
                }
                Err(err) => self.toast(format!("Ghim phòng thất bại: {err}"), ToastKind::Error),
            },
            AppMsg::RoomMuteToggled {
                room_id,
                muted,
                prev_muted,
                result,
            } => {
                let res = reconcile_room_mute_result(
                    &mut self.state.rooms,
                    &mut self.state.config.muted_room_ids,
                    room_id,
                    muted,
                    prev_muted,
                    result,
                );
                self.state.config.save();
                self.state.recompute_badge_counts();
                self.sync_os_badges();
                match res {
                    Ok(toast_msg) => self.toast(toast_msg, ToastKind::Success),
                    Err(err) => {
                        self.toast(format!("Cập nhật tắt thông báo thất bại: {err}"), ToastKind::Error)
                    }
                }
            }
            AppMsg::DirectChatStarted { account_id, result } => match result {
                Ok(room_id) if room_id > 0 => {
                    ensure_direct_room_entry(&mut self.state, account_id, room_id);
                    if let Some(c) = self.api_contacts.get_mut(&account_id) {
                        c.room_id = Some(room_id);
                    }
                    self.state.sidebar_tab = SidebarTab::User;
                    if matches!(self.state.active_modal, ActiveModal::Contacts(_)) {
                        self.state.active_modal = ActiveModal::None;
                    }
                    let t_select = self.select_room(room_id, None);
                    let t_init = self.fetch_init_load();
                    Task::batch([t_select, t_init])
                }
                Ok(_) => self.toast(
                    "Chatwork không trả về mã phòng chat trực tiếp.",
                    ToastKind::Warning,
                ),
                Err(err) => self.toast(
                    format!("Không thể tạo phòng chat trực tiếp: {err}"),
                    ToastKind::Error,
                ),
            },
            AppMsg::TaskDeleted {
                room_id,
                prev_room_tasks,
                prev_authoritative_my_tasks_count,
                result,
            } => match result {
                Ok(()) => self.toast("Đã xóa task.", ToastKind::Success),
                Err(err) => {
                    self.state.tasks_by_room.insert(room_id, prev_room_tasks);
                    self.state.authoritative_my_tasks_count = prev_authoritative_my_tasks_count;
                    recompute_room_task_counts(&mut self.state, room_id);
                    self.sync_os_badges();
                    self.toast(format!("Xóa task thất bại: {err}"), ToastKind::Error)
                }
            },
            AppMsg::RoomReadSynced { room_id, result } => {
                if let Err(err) = result {
                    warn!("mark_read(room_id={room_id}) background sync failed: {err}");
                    if err.is_session_expired() {
                        self.transition_session_expired(err.to_string());
                    }
                }
                Task::none()
            }
            AppMsg::MessageBookmarkToggled {
                room_id,
                message_id,
                add,
                prev_bookmarked,
                prev_bookmarks,
                result,
            } => match reconcile_message_bookmark_result(
                &mut self.state.messages_by_room,
                &mut self.state.bookmarks,
                room_id,
                &message_id,
                add,
                prev_bookmarked,
                prev_bookmarks,
                result,
            ) {
                Ok(toast_msg) => {
                    self.persist_room_messages_async(room_id);
                self.sync_mcp_snapshot();
                    self.toast(toast_msg, ToastKind::Success)
                }
                Err(err) => {
                    let refreshed = self.collect_cached_bookmarks();
                    if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
                        tm.bookmarks = refreshed;
                    }
                    self.toast(format!("Cập nhật đánh dấu thất bại: {err}"), ToastKind::Error)
                }
            },
            AppMsg::FullPageTranslateItem {
                generation,
                message_id,
                result,
            } => {
                if generation != self.full_page_translate_gen
                    || !self.state.full_page_translate.active
                {
                    return Task::none();
                }
                self.state.full_page_translate.in_progress =
                    self.state.full_page_translate.in_progress.saturating_sub(1);
                match result {
                    Ok(tr) => {
                        if tr.skipped_same_language {
                            self.state.full_page_translate.skipped_vi_count += 1;
                            self.state.message_translations.remove(&message_id);
                        } else {
                            self.state.full_page_translate.translated_count += 1;
                            self.state.message_translations.insert(
                                message_id,
                                InlineTranslation {
                                    source_lang: tr.detected_lang,
                                    translated_text: tr.translated,
                                    loading: false,
                                    error: None,
                                    provider_errors: Vec::new(),
                                },
                            );
                        }
                    }
                    Err(err) => {
                        self.state.full_page_translate.error_count += 1;
                        let details: Vec<ProviderErrorDetail> = err
                            .provider_errors()
                            .iter()
                            .map(|pe| ProviderErrorDetail {
                                provider: pe.provider_name.clone(),
                                message: pe.message.clone(),
                            })
                            .collect();
                        self.state.message_translations.insert(
                            message_id,
                            InlineTranslation {
                                source_lang: String::new(),
                                translated_text: String::new(),
                                loading: false,
                                error: Some(err.to_string()),
                                provider_errors: details,
                            },
                        );
                    }
                }
                Task::none()
            }
            AppMsg::OpenTempFileFinished(Ok(path)) => {
                let path_str = path.to_string_lossy();
                if !is_safe_system_open_extension(&path_str) {
                    let _ = std::fs::remove_file(&path);
                    return self.toast(
                        "Vì lý do bảo mật, không mở trực tiếp định dạng file này. Vui lòng dùng Lưu xuống (Save As).",
                        ToastKind::Warning,
                    );
                }
                if let Err(err) = open::that(&path) {
                    return self.toast(
                        format!("Không thể mở file bằng ứng dụng hệ thống: {err}"),
                        ToastKind::Error,
                    );
                }
                Task::none()
            }
            AppMsg::OpenTempFileFinished(Err(err)) => self.toast(err, ToastKind::Error),
            AppMsg::DownloadSavePathChosen { file, path } => {
                let Some(dest_path) = path else {
                    return Task::none();
                };
                self.download_manager.remember_destination(&dest_path);
                let Some(client) = self.client.clone() else {
                    return self.toast("Chưa đăng nhập để tải file.", ToastKind::Warning);
                };
                let url = file
                    .download_url
                    .clone()
                    .filter(|u| !u.is_empty())
                    .unwrap_or_else(|| api_files::build_download_url(client.base_url(), file.file_id));
                let file_id = file.file_id;
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    fm.downloading_file_id = Some(file_id);
                    fm.download_progress = 0.0;
                }
                Task::perform(
                    async move {
                        client
                            .stream_download_to_path(&url, &dest_path, |_done, _total| {})
                            .await
                            .map(|_| dest_path)
                            .map_err(|e| e.to_string())
                    },
                    move |result| {
                        AppMsg::Ui(UiMessage::FileDownloadFinished { file_id, result })
                    },
                )
            }
            AppMsg::RoomCreated(Ok(room)) => {
                let ui_room = self.api_room_to_ui(room, self.state.rooms.len());
                let rid = ui_room.room_id;
                self.state.rooms.insert(0, ui_room);
                self.state.active_modal = ActiveModal::None;
                let toast_task = self.toast("Đã tạo nhóm chat mới.", ToastKind::Success);
                let select_task = self.select_room(rid, None);
                Task::batch([toast_task, select_task])
            }
            AppMsg::RoomCreated(Err(err)) => {
                if let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal {
                    rs.saving = false;
                    rs.error = Some(err.to_string());
                }
                Task::none()
            }
            AppMsg::RoomUpdatedResult(Ok(updated)) => {
                if let Some(existing) = self
                    .state
                    .rooms
                    .iter_mut()
                    .find(|r| r.room_id == updated.room_id)
                {
                    if !updated.name.is_empty() {
                        existing.name = updated.name;
                    }
                    existing.description = updated.description;
                }
                self.state.active_modal = ActiveModal::None;
                self.toast("Đã lưu cài đặt phòng.", ToastKind::Success)
            }
            AppMsg::RoomUpdatedResult(Err(err)) => {
                if let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal {
                    rs.saving = false;
                    rs.error = Some(err.to_string());
                }
                Task::none()
            }
            AppMsg::RoomLeftOrDeleted { room_id, result } => match result {
                Ok(()) => {
                    self.state.rooms.retain(|r| r.room_id != room_id);
                    self.state.messages_by_room.remove(&room_id);
                    self.state.tasks_by_room.remove(&room_id);
                    self.state.files_by_room.remove(&room_id);
                    if self.state.active_room_id == Some(room_id) {
                        self.state.set_composer_room(self.state.rooms.first().map(|r| r.room_id));
                        self.state.last_timeline_scroll_at = None;
                        self.state.last_timeline_scroll_y = None;
                    }
                    self.state.active_modal = ActiveModal::None;
                    self.state.recompute_badge_counts();
                    self.sync_os_badges();
                    self.toast("Đã rời/xóa phòng chat.", ToastKind::Info)
                }
                Err(err) => {
                    if let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal {
                        rs.saving = false;
                        rs.error = Some(err.to_string());
                    }
                    Task::none()
                }
            },
            AppMsg::CategoryMutationDone {
                new_category,
                deleted_id,
                parent_id,
                position,
                result,
            } => match result {
                Ok(notice) => {
                    if let Some(cat) = new_category {
                        let rec = CategoryRecord {
                            id: cat.id.clone(),
                            name: cat.name,
                            room_ids: cat.room_ids,
                        };
                        if let Some(existing) =
                            self.state.categories.iter_mut().find(|c| c.id == rec.id)
                        {
                            *existing = rec;
                        } else {
                            self.state.categories.push(rec);
                        }
                        let _ = folders::reparent_and_position(
                            &self.state.categories,
                            &mut self.state.config.folder_prefs,
                            &cat.id,
                            &parent_id,
                            position,
                        );
                        // Ensure the parent folder is expanded so the newly created/moved subfolder is visible immediately.
                        if !parent_id.is_empty() {
                            self.state.config.folder_prefs.collapsed.remove(&parent_id);
                        }
                    }
                    if let Some(del_id) = deleted_id {
                        self.state.categories.retain(|c| c.id != del_id);
                        self.state.config.folder_prefs.parents.remove(&del_id);
                        for v in self.state.config.folder_prefs.parents.values_mut() {
                            if *v == del_id {
                                v.clear();
                            }
                        }
                        for list in self.state.config.folder_prefs.order.values_mut() {
                            list.retain(|id| id != &del_id);
                        }
                        self.state.config.folder_prefs.collapsed.remove(&del_id);
                        if self.state.selected_category_id.as_deref() == Some(del_id.as_str()) {
                            self.state.selected_category_id = None;
                        }
                    }
                    self.state.rebuild_folder_tree();
                    self.persist_folder_prefs();
                    self.persist_categories_async();
                    self.state.active_modal = ActiveModal::None;
                    self.toast(notice, ToastKind::Success)
                }
                Err(err) => {
                    if let ActiveModal::FolderEditor(ref mut fe) = self.state.active_modal {
                        fe.saving = false;
                        fe.error = Some(err.to_string());
                    }
                    Task::none()
                }
            },
            AppMsg::ChatworkAiSearchCompleted { request_id, result } => {
                let ActiveModal::GlobalSearch(search) = &mut self.state.active_modal else {
                    return Task::none();
                };
                if let Some(ai) = search.chatwork_ai.as_mut().filter(|ai| {
                    matches!(&ai.status, state::ChatworkAiStatus::Loading { request_id: active, .. } if *active == request_id)
                }) {
                    ai.status = match result {
                        Ok(answer) => state::ChatworkAiStatus::Ready(answer),
                        Err(error) => state::ChatworkAiStatus::Failed(error.to_string()),
                    };
                }
                Task::none()
            }
            AppMsg::GlobalSearchRaw(result) => {
                let mut missing_accounts: Vec<u64> = Vec::new();
                let mut avatar_urls: Vec<String> = Vec::new();
                let mut seen_aids: HashSet<u64> = HashSet::new();
                let mapped = result
                    .map(|items| {
                        let hits: Vec<SearchHit> = items
                            .into_iter()
                            .map(|hit| self.api_search_to_ui(hit))
                            .collect();
                        for hit in &hits {
                            if hit.account_id > 0 && seen_aids.insert(hit.account_id) {
                                let av = self.state.resolve_account_avatar_url(hit.account_id);
                                let missing_avatar = av.is_empty();
                                if !missing_avatar {
                                    avatar_urls.push(av);
                                }
                                let unresolved_name = hit.sender_name.trim().is_empty()
                                    || hit.sender_name.starts_with("User #");
                                if (unresolved_name || missing_avatar)
                                    && !self.accounts_fetched.contains(&hit.account_id)
                                    && !self.state.accounts_inflight.contains(&hit.account_id)
                                {
                                    missing_accounts.push(hit.account_id);
                                }
                            }
                        }
                        hits
                    })
                    .map_err(|e| e.to_string());
                let mut tasks = vec![self.handle_ui_message(UiMessage::GlobalSearchCompleted(mapped))];
                if !missing_accounts.is_empty() {
                    tasks.push(self.fetch_missing_accounts(missing_accounts));
                }
                if !avatar_urls.is_empty() {
                    tasks.push(self.fetch_media_urls(avatar_urls));
                }
                Task::batch(tasks)
            }
            AppMsg::TasksGlobalRaw { tasks, bookmarks } => {
                let ui_tasks = tasks
                    .map(|list| list.into_iter().map(|t| self.api_task_to_ui(t)).collect())
                    .map_err(|e| e.to_string());
                let ui_bookmarks = bookmarks
                    .map(|list| {
                        list.into_iter()
                            .map(|b| self.api_bookmark_to_ui(b))
                            .collect()
                    })
                    .map_err(|e| e.to_string());
                self.handle_ui_message(UiMessage::TasksGlobalLoaded {
                    tasks: ui_tasks,
                    bookmarks: ui_bookmarks,
                })
            }
            AppMsg::TaskCreatedRaw {
                room_id,
                edited_task_id,
                result,
            } => match result {
                Ok(created) => {
                    let my_id = self.state.my_account_id();
                    let ui_created: Vec<TaskItem> = created
                        .into_iter()
                        .map(|t| self.api_task_to_ui(t))
                        .collect();
                    let mut old_my_open = 0i32;
                    let entry = self.state.tasks_by_room.entry(room_id).or_default();
                    if let Some(old_tid) = edited_task_id {
                        if let Some(old_t) = entry.iter().find(|t| t.task_id == old_tid) {
                            if old_t.status == TaskStatus::Open
                                && (my_id == 0 || old_t.assignee_account_id == my_id)
                            {
                                old_my_open += 1;
                            }
                        }
                        entry.retain(|t| t.task_id != old_tid);
                    }
                    let mut new_my_open = 0i32;
                    for item in ui_created {
                        if let Some(existing) = entry.iter().find(|t| t.task_id == item.task_id) {
                            if existing.status == TaskStatus::Open
                                && (my_id == 0 || existing.assignee_account_id == my_id)
                            {
                                old_my_open += 1;
                            }
                        }
                        if item.status == TaskStatus::Open
                            && (my_id == 0 || item.assignee_account_id == my_id)
                        {
                            new_my_open += 1;
                        }
                        entry.retain(|t| t.task_id != item.task_id);
                        entry.push(item);
                    }
                    adjust_authoritative_my_tasks_count(&mut self.state, new_my_open - old_my_open);
                    recompute_room_task_counts(&mut self.state, room_id);
                    self.sync_os_badges();
                    self.state.active_modal = ActiveModal::None;
                    let toast_msg = if edited_task_id.is_some() {
                        "Đã cập nhật Task."
                    } else {
                        "Đã tạo Task mới."
                    };
                    let t_toast = self.toast(toast_msg, ToastKind::Success);
                    let t_room = self.handle_ui_message(UiMessage::RefreshRoomTasks(room_id));
                    let t_global = self.fetch_tasks_and_bookmarks();
                    Task::batch([t_toast, t_room, t_global])
                }
                Err(err) => {
                    if let ActiveModal::TaskEditor(ref mut te) = self.state.active_modal {
                        te.saving = false;
                        te.error = Some(err.to_string());
                    }
                    Task::none()
                }
            },
            AppMsg::ContactsRefreshed { contacts, requests } => {
                let mut urls = Vec::new();
                let base_url = self.state.host_url.clone();
                if let Ok(list) = contacts {
                    for c in &list {
                        self.upsert_known_account(c);
                    }
                    let ui_list: Vec<ContactItem> = list
                        .into_iter()
                        .map(|c| api_contact_to_ui(c, &base_url))
                        .collect();
                    // Only eagerly download contact avatars when the Contacts modal is actually open.
                    if matches!(self.state.active_modal, ActiveModal::Contacts(_)) {
                        urls.extend(
                            ui_list
                                .iter()
                                .filter(|c| !c.avatar_url.is_empty())
                                .take(60)
                                .map(|c| c.avatar_url.clone()),
                        );
                    }
                    self.state.contacts = ui_list;
                }
                if let Ok(reqs) = requests {
                    let ui_reqs: Vec<ContactRequestItem> = reqs
                        .into_iter()
                        .filter(|r| r.is_incoming || r.request_id > 0)
                        .map(|r| api_request_to_ui(r, &base_url))
                        .collect();
                    urls.extend(
                        ui_reqs
                            .iter()
                            .filter(|r| !r.avatar_url.is_empty())
                            .map(|r| r.avatar_url.clone()),
                    );
                    self.state.incoming_requests = ui_reqs;
                }
                if let ActiveModal::Contacts(ref mut cm) = self.state.active_modal {
                    cm.loading = false;
                }
                // Re-hydrate any direct chat rooms whose names/avatars were missing before contacts loaded.
                let hydrated_urls = self.hydrate_direct_rooms_from_contacts();
                urls.extend(hydrated_urls);
                self.fetch_media_urls(urls)
            }
            AppMsg::UserSearchRaw(result) => {
                let base_url = self.state.host_url.clone();
                let mapped = result
                    .map(|list| {
                        list.into_iter()
                            .map(|c| api_contact_to_ui(c, &base_url))
                            .collect()
                    })
                    .map_err(|e| e.to_string());
                self.handle_ui_message(UiMessage::ContactsUserSearchCompleted(mapped))
            }
            AppMsg::MediaBatchLoaded { keys, handle } => {
                match handle {
                    Some(h) => {
                        for k in keys {
                            self.state.media_inflight.remove(&k);
                            self.state.media_failed_at.remove(&k);
                            self.state.insert_media_handle(k, h.clone());
                        }
                    }
                    None => {
                        let now = Instant::now();
                        for k in keys {
                            self.state.media_inflight.remove(&k);
                            self.state.media_failed_at.insert(k, now);
                        }
                    }
                }
                Task::none()
            }
            AppMsg::NotificationPreviewFetched {
                room_id,
                room_name,
                unread_delta,
                is_mention,
                result,
            } => {
                if self.is_room_active_and_focused(room_id) {
                    return Task::none();
                }
                let is_muted = self
                    .state
                    .rooms
                    .iter()
                    .find(|r| r.room_id == room_id)
                    .is_some_and(|r| r.is_muted);
                if is_muted {
                    return Task::none();
                }
                let my_id = self.state.my_account_id();
                let lang = resolved_ui_lang_code(&self.state);
                if let Ok(resp) = result {
                    let mut new_urls: Vec<String> = Vec::new();
                    if !resp.accounts.is_empty() {
                        for acc in &resp.accounts {
                            if let Some(url) = self.upsert_known_account(acc) {
                                new_urls.push(url);
                            }
                        }
                        self.backfill_all_from_known_accounts();
                    }
                    let mut ui_msgs: Vec<ChatMessage> = resp
                        .messages
                        .into_iter()
                        .map(|m| self.api_message_to_ui(m))
                        .collect();
                    ui_msgs.sort_by_key(|m| (m.send_time, m.message_id.parse::<u64>().unwrap_or(0)));
                    if let Some(latest) = ui_msgs.iter().rev().find(|m| m.account_id != my_id) {
                        let preview =
                            resolve_plain_text_for_notification(&self.state, &latest.body, lang);
                        if let Some(room) =
                            self.state.rooms.iter_mut().find(|r| r.room_id == room_id)
                        {
                            room.last_update_time = room.last_update_time.max(latest.send_time);
                            if !preview.trim().is_empty() {
                                room.last_message_preview = preview.clone();
                            }
                        }
                        let title = format_notification_title(&latest.sender_name, &room_name);
                        self.fire_desktop_notification(
                            room_id,
                            Some(&latest.message_id),
                            &title,
                            &preview,
                            &latest.sender_avatar_url,
                        );
                        if !new_urls.is_empty() {
                            return self.fetch_media_urls(new_urls);
                        }
                        return Task::none();
                    }
                    if !new_urls.is_empty() {
                        return self.fetch_media_urls(new_urls);
                    }
                }
                // Fallback summary notification if `load_chat` failed or returned no other-sender message.
                let recently_notified = self
                    .last_notified_room_at
                    .get(&room_id)
                    .is_some_and(|at| at.elapsed() < NOTIFICATION_DEDUP_WINDOW);
                if !recently_notified {
                    let fallback_avatar = self
                        .state
                        .rooms
                        .iter()
                        .find(|r| r.room_id == room_id)
                        .map(|r| r.icon_url.clone())
                        .unwrap_or_default();
                    let body = if is_mention {
                        "Có lượt nhắc đến bạn (TO)".to_string()
                    } else if unread_delta > 1 {
                        format!("Bạn có {unread_delta} tin nhắn mới")
                    } else {
                        "Bạn có tin nhắn mới".to_string()
                    };
                    let title = if room_name.trim().is_empty() {
                        format!("Chat #{room_id}")
                    } else {
                        room_name
                    };
                    self.fire_desktop_notification(room_id, None, &title, &body, &fallback_avatar);
                }
                Task::none()
            }
            AppMsg::PendingNotificationHydrated {
                room_id,
                room_name,
                message_id,
                sender_account_id,
                body,
                accounts,
            } => {
                let mut new_urls: Vec<String> = Vec::new();
                if !accounts.is_empty() {
                    for acc in &accounts {
                        if let Some(url) = self.upsert_known_account(acc) {
                            new_urls.push(url);
                        }
                    }
                    self.backfill_all_from_known_accounts();
                }
                let lang = resolved_ui_lang_code(&self.state);
                let body_text = resolve_plain_text_for_notification(&self.state, &body, lang);
                if !body_text.trim().is_empty() {
                    if let Some(room) = self.state.rooms.iter_mut().find(|r| r.room_id == room_id) {
                        room.last_message_preview = body_text.clone();
                    }
                }
                let is_muted = self
                    .state
                    .rooms
                    .iter()
                    .find(|r| r.room_id == room_id)
                    .map(|r| r.is_muted)
                    .unwrap_or_else(|| self.state.config.muted_room_ids.contains(&room_id));
                if !is_muted && !self.is_room_active_and_focused(room_id) {
                    let sender_name = self.state.resolve_account_name(sender_account_id);
                    let sender_avatar = self.state.resolve_account_avatar_url(sender_account_id);
                    let title = format_notification_title(&sender_name, &room_name);
                    self.fire_desktop_notification(
                        room_id,
                        Some(&message_id),
                        &title,
                        &body_text,
                        &sender_avatar,
                    );
                }
                if !new_urls.is_empty() {
                    self.fetch_media_urls(new_urls)
                } else {
                    Task::none()
                }
            }
            AppMsg::AccountsInfoLoaded {
                requested_ids,
                result,
            } => {
                for aid in &requested_ids {
                    self.state.accounts_inflight.remove(aid);
                }
                match result {
                    Ok(accounts) => {
                        for aid in requested_ids {
                            self.accounts_fetched.insert(aid);
                        }
                        let mut new_urls: Vec<String> = Vec::new();
                        for acc in &accounts {
                            if let Some(url) = self.upsert_known_account(acc) {
                                new_urls.push(url);
                            }
                        }
                        self.backfill_all_from_known_accounts();
                        new_urls.extend(self.hydrate_direct_rooms_from_contacts());
                        self.refresh_mention_candidates();
                        let mut tasks = Vec::new();
                        if !new_urls.is_empty() {
                            tasks.push(self.fetch_media_urls(new_urls));
                        }
                        if self.state.composer.mention_query.is_some() {
                            tasks.push(operation::focus(self.state.composer.editor_id.clone()));
                        }
                        if !tasks.is_empty() {
                            return Task::batch(tasks);
                        }
                    }
                    Err(err) => {
                        warn!("load_account_info failed: {err}");
                        if err.is_session_expired() {
                            self.transition_session_expired(err.to_string());
                        }
                        if self.state.composer.mention_query.is_some() {
                            return operation::focus(self.state.composer.editor_id.clone());
                        }
                    }
                }
                Task::none()
            }
            AppMsg::CategoriesFallbackLoaded(result) => {
                match result {
                    Ok(cats) if !cats.is_empty() => {
                        self.state.categories = cats
                            .into_iter()
                            .map(|c| CategoryRecord {
                                id: c.id,
                                name: c.name,
                                room_ids: c.room_ids,
                            })
                            .collect();
                        if let Some(ref sel_cat) = self.state.selected_category_id {
                            if !self.state.categories.iter().any(|c| c.id == *sel_cat) {
                                self.state.selected_category_id = None;
                            }
                        }
                        self.state.rebuild_folder_tree();
                        self.persist_categories_async();
                    }
                    Ok(_) => {}
                    Err(err) => {
                        warn!("Fallback get_categories() failed: {err}");
                    }
                }
                Task::none()
            }
            AppMsg::AiCompleted {
                req_id,
                room_id,
                room_name,
                title,
                insertable,
                reply_prefix,
                result,
            } => {
                if self.active_ai_req_id != Some(req_id) {
                    return Task::none();
                }
                self.active_ai_req_id = None;
                self.state.ai.loading = false;
                self.state.ai.active_label.clear();
                match result {
                    Ok(resp) => {
                        let raw_content = resp.content.trim();
                        let content = if let Some(prefix) = reply_prefix {
                            if raw_content.starts_with("[rp ") {
                                raw_content.to_string()
                            } else {
                                format!("{prefix}\n{raw_content}")
                            }
                        } else {
                            raw_content.to_string()
                        };
                        let id = self.next_ai_result_id;
                        self.next_ai_result_id = self.next_ai_result_id.saturating_add(1);
                        let entry = AiResultEntry {
                            id,
                            room_id,
                            room_name,
                            title,
                            content,
                            provider_label: resp.provider_name,
                            model: resp.model,
                            created_at: Local::now().timestamp(),
                            latency_ms: resp.latency_ms,
                            insertable,
                        };
                        push_ai_result_entry(&mut self.state.ai, entry);
                        Task::none()
                    }
                    Err(err) => {
                        self.state.ai.error = Some(err.clone());
                        self.toast(err, ToastKind::Error)
                    }
                }
            }
            AppMsg::AiConnectionTested { result } => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.ai_testing = false;
                    s.ai_test_result = Some(match result {
                        Ok(resp) => {
                            let model = resp.model.trim();
                            if model.is_empty() {
                                Ok(format!(
                                    "{} — {}ms: {}",
                                    resp.provider_name,
                                    resp.latency_ms,
                                    resp.content.trim()
                                ))
                            } else {
                                Ok(format!(
                                    "{} ({}) — {}ms: {}",
                                    resp.provider_name,
                                    model,
                                    resp.latency_ms,
                                    resp.content.trim()
                                ))
                            }
                        }
                        Err(err) => Err(err),
                    });
                }
                Task::none()
            }
            AppMsg::AiMcpToolsLoaded(result) => {
                match result {
                    Ok(tools) => {
                        let entries: Vec<McpToolEntry> = tools
                            .into_iter()
                            .map(|t| McpToolEntry {
                                name: t.name,
                                description: t.description,
                                suggested_prompt_arg: t.suggested_prompt_arg,
                            })
                            .collect();
                        if auto_select_first_mcp_tool_if_empty(&mut self.state.config.ai, &entries)
                        {
                            self.state.config.save();
                        }
                        let count = entries.len();
                        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                            s.mcp_tools_loading = false;
                            s.mcp_tools = entries;
                            s.mcp_tools_error = None;
                        }
                        self.toast(
                            format!("Đã tải {count} công cụ từ MCP Server."),
                            ToastKind::Success,
                        )
                    }
                    Err(err) => {
                        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                            s.mcp_tools_loading = false;
                            s.mcp_tools_error = Some(err.clone());
                        }
                        self.toast(format!("Tải danh sách MCP tool thất bại: {err}"), ToastKind::Error)
                    }
                }
            }
            AppMsg::ScheduledDispatchTick => {
                if self.state.auth != AuthState::Authenticated || self.client.is_none() {
                    return Task::none();
                }
                let now_ts = Local::now().timestamp();
                let due = claim_due_scheduled_messages(&mut self.state.scheduled_messages, now_ts);
                if due.is_empty() {
                    return Task::none();
                }
                let tasks: Vec<Task<AppMsg>> = due
                    .into_iter()
                    .map(|item| self.dispatch_scheduled_item(item))
                    .collect();
                Task::batch(tasks)
            }
            AppMsg::ScheduledMessageDispatched {
                id,
                room_id,
                room_name,
                result,
            } => match result {
                Ok(maybe_msg) => {
                    apply_scheduled_dispatch_result(
                        &mut self.state.scheduled_messages,
                        &id,
                        Ok(()),
                    );
                    let _ = scheduled::save_scheduled_messages(&self.state.scheduled_messages);
                    if let Some(api_msg) = maybe_msg {
                        let ui_msg = self.api_message_to_ui(api_msg);
                        if let Some(list) = self.state.messages_by_room.get_mut(&room_id) {
                            if !list.iter().any(|m| m.message_id == ui_msg.message_id) {
                                list.push(ui_msg);
                            }
                        }
                        self.persist_room_messages_async(room_id);
                self.sync_mcp_snapshot();
                    }
                    self.toast(
                        format!("Đã gửi tin nhắn hẹn giờ tới {room_name}."),
                        ToastKind::Success,
                    )
                }
                Err(err) => {
                    apply_scheduled_dispatch_result(
                        &mut self.state.scheduled_messages,
                        &id,
                        Err(err.clone()),
                    );
                    let _ = scheduled::save_scheduled_messages(&self.state.scheduled_messages);
                    self.toast(
                        format!("Gửi tin nhắn hẹn giờ tới {room_name} thất bại: {err}"),
                        ToastKind::Warning,
                    )
                }
            },
            AppMsg::McpServerStatusChanged {
                generation,
                running,
                port,
                error,
            } => {
                if generation != self.mcp_server_gen.load(Ordering::SeqCst) {
                    return Task::none();
                }
                self.state.mcp_server_running = running;
                self.state.mcp_server_bound_port = port;
                self.state.mcp_server_error = error.clone();
                if running {
                    self.sync_mcp_snapshot();
                    let shown_port = port.unwrap_or(self.state.config.mcp_server.port);
                    self.toast(
                        format!("Máy chủ MCP nội bộ đang chạy tại 127.0.0.1:{shown_port}."),
                        ToastKind::Success,
                    )
                } else if let Some(err) = error {
                    self.toast(format!("Không thể khởi chạy máy chủ MCP: {err}"), ToastKind::Error)
                } else {
                    Task::none()
                }
            }
            AppMsg::McpBridgeEvent(action) => match action {
                McpBridgeAction::InsertDraft { room_id, text } => {
                    let clean = text.trim();
                    if clean.is_empty() {
                        return Task::none();
                    }
                    let target_room = room_id.or(self.state.active_room_id);
                    if target_room == self.state.active_room_id {
                        if self.state.composer.content.text().trim().is_empty() {
                            self.replace_composer_text_and_cursor(clean, clean.len());
                        } else {
                            self.insert_into_composer(clean);
                        }
                        Task::batch([
                            operation::focus(self.state.composer.editor_id.clone()),
                            self.toast(
                                "MCP đã chèn bản nháp vào khung soạn tin.",
                                ToastKind::Info,
                            ),
                        ])
                    } else if let Some(rid) = target_room {
                        let draft_owned = clean.to_string();
                        self.state
                            .composer
                            .drafts_by_room
                            .insert(rid, draft_owned.clone());
                        self.persist_draft_async(rid, draft_owned);
                        let t_select = self.select_room(rid, None);
                        let t_toast = self.toast(
                            "MCP đã chèn bản nháp vào khung soạn tin.",
                            ToastKind::Info,
                        );
                        Task::batch([t_select, t_toast])
                    } else {
                        Task::none()
                    }
                }
                McpBridgeAction::ScheduleMessage {
                    room_id,
                    room_name,
                    body,
                    scheduled_at,
                } => {
                    let trimmed_body = body.trim().to_string();
                    if trimmed_body.is_empty() || room_id == 0 {
                        return Task::none();
                    }
                    let resolved_room_name = if !room_name.trim().is_empty() {
                        room_name
                    } else {
                        self.state
                            .rooms
                            .iter()
                            .find(|r| r.room_id == room_id)
                            .map(|r| r.name.clone())
                            .unwrap_or_else(|| format!("Room #{room_id}"))
                    };
                    let entry = ScheduledMessage {
                        id: scheduled::new_scheduled_id(),
                        room_id,
                        room_name: resolved_room_name,
                        body: trimmed_body,
                        scheduled_at,
                        created_at: Local::now().timestamp(),
                        status: ScheduledMessageStatus::Pending,
                    };
                    self.state.scheduled_messages.push(entry);
                    let _ = scheduled::save_scheduled_messages(&self.state.scheduled_messages);
                    self.toast(
                        format!(
                            "MCP đã lên lịch gửi tin nhắn lúc {}.",
                            scheduled::format_scheduled_display(scheduled_at)
                        ),
                        ToastKind::Success,
                    )
                }
            },
            AppMsg::GeminiWebCookieFilePicked(picked) => match picked {
                None => Task::none(),
                Some(Err(err)) => {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.gemini_web_import_status = Some(Err(err.clone()));
                    }
                    self.toast(err, ToastKind::Warning)
                }
                Some(Ok(raw)) => self.save_gemini_web_cookie_raw(&raw),
            },
            AppMsg::AiModelsFetched {
                provider_id,
                result,
            } => {
                let is_active = self.state.config.ai.provider.id() == provider_id;
                match result {
                    Ok(models) => {
                        if is_active
                            && !models.is_empty()
                            && !self.state.config.ai.provider.is_cli()
                            && self.state.config.ai.effective_model().trim().is_empty()
                        {
                            apply_ai_model_change(&mut self.state.config.ai, models[0].clone());
                            self.state.config.save();
                        }
                        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                            if is_active {
                                s.ai_models_loading = false;
                                s.ai_models_error = None;
                            }
                            s.ai_fetched_models.insert(provider_id, models);
                        }
                    }
                    Err(err) => {
                        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                            if is_active {
                                s.ai_models_loading = false;
                                s.ai_models_error = Some(err);
                            }
                        }
                    }
                }
                Task::none()
            }
            AppMsg::ComposerMessageSent {
                room_id,
                generation,
                pending_id,
                original_text,
                result,
            } => {
                let current_composer = generation == self.state.composer_room_generation;
                if pending_id.is_none() && current_composer {
                    self.state.composer.sending = false;
                }
                match result {
                    Ok(maybe_msg) => {
                        if pending_id.is_none() && current_composer {
                            self.state.composer.content = text_editor::Content::new();
                            self.state.composer.editing_message = None;
                            self.state.composer.expanded = false;
                            self.state.composer.pending_attachments.clear();
                            self.state.composer.mention_query = None;
                            self.state.composer.mention_candidates.clear();
                            self.state.composer.drafts_by_room.remove(&room_id);
                            self.persist_draft_async(room_id, String::new());
                        }

                        let mut sent_ts = Local::now().timestamp();
                        let mut sent_preview = String::new();
                        if let Some(ref msg) = maybe_msg {
                            if msg.send_time > 0 {
                                sent_ts = msg.send_time;
                            }
                            let lang = resolved_ui_lang_code(&self.state);
                            sent_preview =
                                resolve_plain_text_for_notification(&self.state, &msg.body, lang);
                        }
                        if maybe_msg.is_some() || pending_id.is_some() {
                            reconcile_optimistic_send_ok(
                                &mut self.state.messages_by_room,
                                room_id,
                                pending_id.as_deref(),
                                maybe_msg,
                            );
                            self.persist_room_messages_async(room_id);
                            self.sync_mcp_snapshot();
                        }
                        if let Some(room) =
                            self.state.rooms.iter_mut().find(|r| r.room_id == room_id)
                        {
                            room.last_update_time = room.last_update_time.max(sent_ts);
                            if !sent_preview.trim().is_empty() {
                                room.last_message_preview = sent_preview;
                            }
                        }
                        if pending_id.is_none() {
                            if self.state.active_room_id == Some(room_id) {
                                self.state.unread_divider_message_id = None;
                            }
                            self.pending_unread_counts.remove(&room_id);
                            if current_composer {
                                self.state.timeline_scrolled_up = false;
                                return snap_timeline_to_latest(&self.state.timeline_scroll_id);
                            }
                        }
                        Task::none()
                    }
                    Err(err) => {
                        let restored_active = reconcile_optimistic_send_err(
                            &mut self.state,
                            room_id,
                            pending_id.as_deref(),
                            &original_text,
                        );
                        if pending_id.is_some() {
                            self.persist_room_messages_async(room_id);
                            self.sync_mcp_snapshot();
                        }
                        if restored_active {
                            self.sync_active_draft();
                            return Task::batch([
                                operation::focus(self.state.composer.editor_id.clone()),
                                self.toast(format!("Gửi tin nhắn thất bại: {err}"), ToastKind::Error),
                            ]);
                        }
                        self.toast(format!("Gửi tin nhắn thất bại: {err}"), ToastKind::Error)
                    }
                }
            }
            AppMsg::ThemePluginFilePicked(picked) => match picked {
                None => Task::none(),
                Some(Err(err)) => {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.theme_import_status = Some(Err(err.clone()));
                    }
                    self.toast(err, ToastKind::Error)
                }
                Some(Ok((filename, raw))) => {
                    match domain_themes::import_theme_plugin_json(&raw, Some(&filename)) {
                        Ok(plugin) => {
                            let (plugins, errs) = domain_themes::load_custom_theme_plugins();
                            self.state.custom_themes = plugins;
                            self.state.theme_plugin_errors = errs;
                            self.state.config.active_theme_id = plugin.id.clone();
                            self.state.config.theme_mode = if plugin.is_dark {
                                ThemeMode::Dark
                            } else {
                                ThemeMode::Light
                            };
                            self.sync_active_theme();
                            self.state.config.save();
                            let msg = format!("Đã import & áp dụng theme \"{}\".", plugin.name);
                            if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                                s.theme_import_status = Some(Ok(msg.clone()));
                            }
                            self.toast(msg, ToastKind::Success)
                        }
                        Err(err) => {
                            if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                                s.theme_import_status = Some(Err(err.clone()));
                            }
                            self.toast(format!("Import theme thất bại: {err}"), ToastKind::Error)
                        }
                    }
                }
            },
            AppMsg::ThemeTemplateExported(res) => match res {
                None => Task::none(),
                Some(Ok(path)) => {
                    let msg = format!("Đã xuất file mẫu theme: {}", path.display());
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.theme_import_status = Some(Ok(msg.clone()));
                    }
                    self.toast(msg, ToastKind::Success)
                }
                Some(Err(err)) => {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.theme_import_status = Some(Err(err.clone()));
                    }
                    self.toast(format!("Xuất mẫu theme thất bại: {err}"), ToastKind::Error)
                }
            },
            AppMsg::PluginManifestPicked(picked) => match picked {
                None => Task::none(),
                Some(Err(err)) => {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.plugin_status = Some(Err(err.clone()));
                    }
                    self.toast(err, ToastKind::Error)
                }
                Some(Ok((filename, raw))) => {
                    match domain_plugins::import_plugin_manifest_json(&raw, Some(&filename)) {
                        Ok(plugin) => {
                            self.state.config.disabled_plugins.remove(&plugin.id);
                            self.state.config.save();
                            self.reload_all_plugins();
                            let msg = format!(
                                "Đã cài đặt plugin \"{}\" (v{}).",
                                plugin.name, plugin.version
                            );
                            if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                                s.plugin_status = Some(Ok(msg.clone()));
                            }
                            self.toast(msg, ToastKind::Success)
                        }
                        Err(err) => {
                            if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                                s.plugin_status = Some(Err(err.clone()));
                            }
                            self.toast(format!("Cài plugin thất bại: {err}"), ToastKind::Error)
                        }
                    }
                }
            },
            AppMsg::PluginFolderPicked(picked) => {
                let Some(dir) = picked else {
                    return Task::none();
                };
                match domain_plugins::import_plugin_directory(&dir) {
                    Ok(plugin) => {
                        self.state.config.disabled_plugins.remove(&plugin.id);
                        self.state.config.save();
                        self.reload_all_plugins();
                        let msg = format!(
                            "Đã cài thư mục plugin \"{}\" (v{}).",
                            plugin.name, plugin.version
                        );
                        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                            s.plugin_status = Some(Ok(msg.clone()));
                        }
                        self.toast(msg, ToastKind::Success)
                    }
                    Err(err) => {
                        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                            s.plugin_status = Some(Err(err.clone()));
                        }
                        self.toast(format!("Cài thư mục plugin thất bại: {err}"), ToastKind::Error)
                    }
                }
            }
            AppMsg::PluginActionFinished {
                plugin_name,
                slash_token,
                result,
            } => match result {
                Ok(outcome) => {
                    let mut tasks: Vec<Task<AppMsg>> = Vec::new();
                    if let Some(insert_text) = outcome.insert_text {
                        if !insert_text.is_empty() {
                            let cur = self.state.composer.content.text();
                            let cur_trimmed = cur.trim();
                            let should_replace = outcome.replace_draft
                                || cur_trimmed.is_empty()
                                || slash_token.as_deref().is_some_and(|tok| {
                                    cur_trimmed.eq_ignore_ascii_case(tok)
                                });
                            if should_replace {
                                self.replace_composer_text_and_cursor(
                                    &insert_text,
                                    insert_text.len(),
                                );
                            } else {
                                let sep = if cur.ends_with('\n') || cur.ends_with(' ') {
                                    ""
                                } else {
                                    "\n"
                                };
                                let combined = format!("{cur}{sep}{insert_text}");
                                self.replace_composer_text_and_cursor(&combined, combined.len());
                            }
                            tasks.push(operation::focus(self.state.composer.editor_id.clone()));
                        }
                    }
                    if let Some(copy_text) = outcome.copy_text {
                        if !copy_text.is_empty() {
                            tasks.push(iced::clipboard::write(copy_text));
                        }
                    }
                    if let Some(url) = outcome.open_url {
                        match domain_plugins::validate_open_url(&url) {
                            Ok(safe_url) => {
                                if let Err(err) = open::that(&safe_url) {
                                    tasks.push(self.toast(
                                        format!("Không thể mở liên kết từ plugin: {err}"),
                                        ToastKind::Error,
                                    ));
                                }
                            }
                            Err(err) => {
                                tasks.push(self.toast(err, ToastKind::Error));
                            }
                        }
                    }
                    if let Some(toast_msg) = outcome.toast {
                        if !toast_msg.trim().is_empty() {
                            tasks.push(self.toast(toast_msg, ToastKind::Success));
                        }
                    }
                    if tasks.is_empty() {
                        Task::none()
                    } else {
                        Task::batch(tasks)
                    }
                }
                Err(err) => self.toast(format!("[{plugin_name}] {err}"), ToastKind::Error),
            },
            AppMsg::AnimatedEmoticonLoaded { filename, result } => {
                self.animated_emoticons_inflight.remove(&filename);
                match result {
                    Ok(media) => {
                        self.state.animated_emoticons.insert(filename, media);
                    }
                    Err(err) => {
                        debug!("Animated emoticon fetch failed ({filename}): {err}");
                    }
                }
                Task::none()
            }
            AppMsg::AnimationTick => {
                self.state.animation_elapsed_ms = self.state.animation_elapsed_ms.wrapping_add(80);
                Task::none()
            }
            AppMsg::MemberProfileLoaded { account_id, result } => match result {
                Ok(Some(acc)) => {
                    let newly_discovered_avatar = self.upsert_known_account(&acc);
                    let resolved_avatar =
                        resolve_chatwork_asset_url(&self.state.host_url, &acc.avatar_image_url);
                    self.backfill_all_from_known_accounts();
                    if let ActiveModal::MemberAction(ref mut modal) = self.state.active_modal {
                        if modal.account_id == account_id {
                            apply_loaded_account_to_member_modal(modal, &acc, &resolved_avatar);
                        }
                    }
                    let avatar_to_fetch = newly_discovered_avatar
                        .or_else(|| (!resolved_avatar.is_empty()).then_some(resolved_avatar));
                    if let Some(url) = avatar_to_fetch {
                        self.fetch_media_urls(vec![url])
                    } else {
                        Task::none()
                    }
                }
                Ok(None) => {
                    if let ActiveModal::MemberAction(ref mut modal) = self.state.active_modal {
                        if modal.account_id == account_id {
                            modal.loading_profile = false;
                        }
                    }
                    Task::none()
                }
                Err(err) => {
                    if let ActiveModal::MemberAction(ref mut modal) = self.state.active_modal {
                        if modal.account_id == account_id {
                            modal.loading_profile = false;
                            modal.error = Some(err.to_string());
                        }
                    }
                    if err.is_session_expired() {
                        self.transition_session_expired(err.to_string());
                    }
                    Task::none()
                }
            },
        }
    }

    // ========================================================================
    // Host Events (Tray, Menu, SingleInstance, Notification click, Updater)
    // ========================================================================

    fn handle_host_event(&mut self, event: HostEvent) -> Task<AppMsg> {
        match event {
            HostEvent::ShowWindow | HostEvent::SecondInstanceActivated => {
                self.present_main_window()
            }
            HostEvent::HideWindow => {
                self.state.window_focused = false;
                self.window_hidden = true;
                self.trim_memory_for_background();
                if let Some(id) = self.state.window_id {
                    window::set_mode(id, window::Mode::Hidden)
                } else {
                    Task::none()
                }
            }
            HostEvent::MinimizeWindow => {
                self.state.window_focused = false;
                if let Some(id) = self.state.window_id {
                    window::minimize(id, true)
                } else {
                    Task::none()
                }
            }
            HostEvent::ToggleMaximizeWindow => {
                if let Some(id) = self.state.window_id {
                    window::toggle_maximize(id)
                } else {
                    Task::none()
                }
            }
            HostEvent::QuitApp => {
                self.shutdown_cleanly();
                iced::exit()
            }
            HostEvent::ZoomIn => self.adjust_zoom(ZOOM_STEP),
            HostEvent::ZoomOut => self.adjust_zoom(-ZOOM_STEP),
            HostEvent::ZoomReset => self.set_zoom(1.0),
            HostEvent::ReloadApp => self.handle_ui_message(UiMessage::RefreshAllData),
            HostEvent::OpenSettings => {
                let t1 = self.present_main_window();
                let t2 = self.handle_ui_message(UiMessage::OpenSettingsModal(SettingsTab::General));
                Task::batch([t1, t2])
            }
            HostEvent::CheckForUpdates => {
                let t1 = self.present_main_window();
                let t2 = self.handle_ui_message(UiMessage::OpenUpdateModal);
                let t3 = self.handle_ui_message(UiMessage::UpdaterCheckNow);
                Task::batch([t1, t2, t3])
            }
            HostEvent::OpenSupport => {
                let _ = open::that("https://github.com/mrbinh008/chatwork-rust/issues");
                Task::none()
            }
            HostEvent::OpenAbout => {
                let t1 = self.present_main_window();
                let t2 = self.handle_ui_message(UiMessage::OpenAboutModal);
                Task::batch([t1, t2])
            }
            HostEvent::NavigateTarget(target) => {
                let present = self.present_main_window();
                if let Some((room_id, msg_id)) = parse_chatwork_target(&target) {
                    if self.state.auth == AuthState::Authenticated {
                        let jump = match msg_id {
                            Some(mid) => self.select_room(room_id, Some(mid)),
                            None => self.select_room(room_id, None),
                        };
                        return Task::batch([present, jump]);
                    } else {
                        self.pending_jump_target = Some((room_id, msg_id));
                    }
                }
                present
            }
            HostEvent::UpdaterEvent(ev) => {
                let was_open = self.updater.status.open;
                self.updater.handle(ev);
                self.state.updater_status = self.updater.status.clone();
                if self.updater.status.phase == "available" && !was_open {
                    let ver = self
                        .updater
                        .status
                        .version
                        .clone()
                        .unwrap_or_default();
                    return self.toast(
                        format!("Có bản cập nhật mới THK-Chat v{ver}! Mở Cài đặt → Cập nhật để tải."),
                        ToastKind::Info,
                    );
                }
                Task::none()
            }
            HostEvent::AppIconChanged(variant_str) => {
                let variant = AppIconVariant::from_str_lossy(&variant_str);
                self.apply_app_icon_variant(variant)
            }
        }
    }

    // ========================================================================
    // Realtime Sync Event Handler
    // ========================================================================

    fn handle_sync_event(&mut self, event: SyncEvent) -> Task<AppMsg> {
        match event {
            SyncEvent::Connected => {
                self.state.sync_status = SyncStatus::Connected;
                Task::none()
            }
            SyncEvent::Disconnected {
                reason,
                attempt,
                ..
            } => {
                warn!("Realtime sync disconnected (attempt={attempt}): {reason}");
                self.state.sync_status = if attempt == 1 && reason.trim().is_empty() {
                    SyncStatus::Reconnecting { attempt }
                } else if attempt > 0 && !reason.trim().is_empty() {
                    SyncStatus::Error(format!("#{attempt}: {reason}"))
                } else if attempt > 0 {
                    SyncStatus::Reconnecting { attempt }
                } else {
                    SyncStatus::Error(reason)
                };
                Task::none()
            }
            SyncEvent::SessionExpired { reason } => {
                self.transition_session_expired(reason);
                Task::none()
            }
            SyncEvent::NewMessages { room_id, messages } => {
                if messages.is_empty() {
                    return Task::none();
                }
                let my_id = self.state.my_account_id();
                let mut ui_msgs: Vec<ChatMessage> = messages
                    .into_iter()
                    .map(|m| self.api_message_to_ui(m))
                    .collect();

                let mut added: Vec<ChatMessage> = Vec::new();
                let list = self.state.messages_by_room.entry(room_id).or_default();
                for msg in ui_msgs.drain(..) {
                    if let Some(existing) = list.iter_mut().find(|m| m.message_id == msg.message_id)
                    {
                        *existing = msg;
                    } else if msg.account_id == my_id
                        && !is_pending_message_id(&msg.message_id)
                        && list.iter().any(|m| {
                            is_pending_message_id(&m.message_id)
                                && m.account_id == my_id
                                && m.body == msg.body
                        })
                    {
                        if let Some(pending) = list.iter_mut().find(|m| {
                            is_pending_message_id(&m.message_id)
                                && m.account_id == my_id
                                && m.body == msg.body
                        }) {
                            *pending = msg.clone();
                        }
                        added.push(msg);
                    } else {
                        added.push(msg.clone());
                        list.push(msg);
                    }
                }
                sort_room_messages(list);

                // Update room preview, unread counters & fire desktop notification when appropriate.
                let mut deferred_noti_task: Option<Task<AppMsg>> = None;
                if let Some(latest_any) = added.last() {
                    let lang = resolved_ui_lang_code(&self.state);
                    let latest_preview =
                        resolve_plain_text_for_notification(&self.state, &latest_any.body, lang);
                    let is_active_focused = self.is_room_active_and_focused(room_id);
                    let latest_from_other = added.iter().rev().find(|m| m.account_id != my_id);
                    let mut should_notify = false;
                    let mut room_name = String::new();

                    if let Some(room) = self.state.rooms.iter_mut().find(|r| r.room_id == room_id) {
                        let activity_ts = if latest_any.send_time > 0 {
                            latest_any.send_time
                        } else {
                            Local::now().timestamp()
                        };
                        room.last_update_time = room.last_update_time.max(activity_ts);
                        if !latest_preview.trim().is_empty() {
                            room.last_message_preview = latest_preview;
                        }
                        room_name = room.name.clone();
                        if !is_active_focused {
                            let new_from_others = added
                                .iter()
                                .filter(|m| m.account_id != my_id)
                                .count() as u32;
                            if new_from_others > 0 {
                                room.unread_num = room.unread_num.saturating_add(new_from_others);
                                let new_mentions = added
                                    .iter()
                                    .filter(|m| m.account_id != my_id && m.mentions_me)
                                    .count() as u32;
                                room.mention_num = room.mention_num.saturating_add(new_mentions);
                                should_notify = !room.is_muted;
                            }
                        }
                    } else if !is_active_focused && latest_from_other.is_some() {
                        room_name = format!("Chat #{room_id}");
                        should_notify = !self.state.config.muted_room_ids.contains(&room_id);
                    }

                    self.state.recompute_badge_counts();
                    self.sync_os_badges();

                    if should_notify {
                        if let Some(other_msg) = latest_from_other {
                            let mut needed_ids: Vec<u64> = Vec::new();
                            if other_msg.account_id > 0 {
                                needed_ids.push(other_msg.account_id);
                            }
                            collect_account_ids_from_bbnodes(
                                &other_msg.parsed_nodes,
                                &mut needed_ids,
                            );
                            let mut unresolved: Vec<u64> = Vec::new();
                            for aid in needed_ids {
                                if aid > 0
                                    && self.state.resolve_known_account_name(aid).is_none()
                                    && !unresolved.contains(&aid)
                                {
                                    unresolved.push(aid);
                                }
                            }
                            if !unresolved.is_empty() {
                                if let Some(client) = self.client.clone() {
                                    // Mark room notification in-flight immediately so a concurrent
                                    // `UnreadChanged` / `RoomUpdated` never spawns a duplicate `load_chat`.
                                    self.last_notified_room_at.insert(room_id, Instant::now());
                                    let mid = other_msg.message_id.clone();
                                    let sender_aid = other_msg.account_id;
                                    let body_raw = other_msg.body.clone();
                                    let rname = room_name.clone();
                                    deferred_noti_task = Some(Task::perform(
                                        async move {
                                            tokio::time::timeout(
                                                Duration::from_millis(1200),
                                                client.load_account_info(&unresolved),
                                            )
                                            .await
                                            .ok()
                                            .and_then(|res| res.ok())
                                            .unwrap_or_default()
                                        },
                                        move |accounts| AppMsg::PendingNotificationHydrated {
                                            room_id,
                                            room_name: rname,
                                            message_id: mid,
                                            sender_account_id: sender_aid,
                                            body: body_raw,
                                            accounts,
                                        },
                                    ));
                                }
                            }
                            if deferred_noti_task.is_none() {
                                let body_text = resolve_plain_text_for_notification(
                                    &self.state,
                                    &other_msg.body,
                                    lang,
                                );
                                let title =
                                    format_notification_title(&other_msg.sender_name, &room_name);
                                self.fire_desktop_notification(
                                    room_id,
                                    Some(&other_msg.message_id),
                                    &title,
                                    &body_text,
                                    &other_msg.sender_avatar_url,
                                );
                            }
                        }
                    }
                }

                // Persist latest room messages to local cache
                self.persist_room_messages_async(room_id);
                self.sync_mcp_snapshot();

                let mut tasks: Vec<Task<AppMsg>> = Vec::new();
                if let Some(noti_task) = deferred_noti_task {
                    tasks.push(noti_task);
                }
                // Fetch sender avatars AND inline media ([preview]/[download]) for newly arrived messages
                tasks.push(self.fetch_messages_media(room_id, &added));
                // Hydrate any non-contact sender or mentioned account IDs via `load_account_info`
                let missing_accounts = self.collect_missing_account_ids_for_room(room_id, &added);
                if !missing_accounts.is_empty() {
                    tasks.push(self.fetch_missing_accounts(missing_accounts));
                }

                // Auto-scroll active room to BOTTOM (latest) if user has not scrolled up
                if self.state.active_room_id == Some(room_id) && !self.state.timeline_scrolled_up {
                    tasks.push(snap_timeline_to_latest(&self.state.timeline_scroll_id));
                }

                // Auto-translate newly arrived messages if Full-Page Translate is enabled
                if self.state.active_room_id == Some(room_id)
                    && self.state.full_page_translate.active
                {
                    tasks.push(self.spawn_full_page_translate_for(&added));
                }

                Task::batch(tasks)
            }
            SyncEvent::EditedMessage { room_id, message } => {
                let ui_msg = self.api_message_to_ui(message);
                if let Some(list) = self.state.messages_by_room.get_mut(&room_id) {
                    if let Some(existing) =
                        list.iter_mut().find(|m| m.message_id == ui_msg.message_id)
                    {
                        existing.body = ui_msg.body;
                        existing.update_time = ui_msg.update_time;
                        existing.is_edited = true;
                        existing.mentions_me = ui_msg.mentions_me;
                        existing.refresh_parsed_bbcode();
                    }
                }
                self.persist_room_messages_async(room_id);
                self.sync_mcp_snapshot();
                Task::none()
            }
            SyncEvent::DeletedMessage {
                room_id,
                message_id,
            } => {
                if let Some(list) = self.state.messages_by_room.get_mut(&room_id) {
                    if let Some(existing) = list.iter_mut().find(|m| m.message_id == message_id) {
                        existing.is_deleted = true;
                        existing.body = "[deleted]".to_string();
                        existing.refresh_parsed_bbcode();
                    }
                }
                self.persist_room_messages_async(room_id);
                self.sync_mcp_snapshot();
                Task::none()
            }
            SyncEvent::ReactionUpdated {
                room_id,
                message_id,
                reactions,
            } => {
                let my_id = self.state.my_account_id();
                let ui_r = api_reactions_to_ui(reactions, my_id);
                let anim_filenames: Vec<&'static str> = ui_r
                    .iter()
                    .filter_map(|r| bbcode::emoticon_asset_filename_for_reaction(&r.reaction_type))
                    .collect();
                if let Some(list) = self.state.messages_by_room.get_mut(&room_id) {
                    if let Some(existing) = list.iter_mut().find(|m| m.message_id == message_id) {
                        existing.reactions = ui_r;
                    }
                }
                self.persist_room_messages_async(room_id);
                self.sync_mcp_snapshot();
                if anim_filenames.is_empty() {
                    Task::none()
                } else {
                    self.fetch_animated_emoticons_by_filenames(anim_filenames)
                }
            }
            SyncEvent::RoomUpdated { room } => {
                let room_id = room.room_id;
                let idx = self
                    .state
                    .rooms
                    .iter()
                    .position(|r| r.room_id == room_id);
                let prev_unread = idx.map(|i| self.state.rooms[i].unread_num).unwrap_or(0);
                let prev_mention = idx.map(|i| self.state.rooms[i].mention_num).unwrap_or(0);
                let server_index = idx.unwrap_or(self.state.rooms.len());
                let raw_has_name = !room.name.trim().is_empty();
                let raw_has_icon = !room.icon_path.trim().is_empty();
                let raw_has_desc = !room.description.trim().is_empty();
                let raw_has_type = room.room_type != ApiRoomType::Unknown;
                let ui_room = self.api_room_to_ui(room, server_index);
                let new_unread = ui_room.unread_num;
                let new_mention = ui_room.mention_num;
                let new_icon = ui_room.icon_url.clone();
                let is_group = ui_room.room_type == RoomType::Group;
                match idx {
                    Some(i) => {
                        // Merge partial sync deltas without clobbering existing room metadata.
                        let existing = &mut self.state.rooms[i];
                        if raw_has_name {
                            existing.name = ui_room.name;
                        }
                        if raw_has_type {
                            existing.room_type = ui_room.room_type;
                        }
                        if raw_has_icon {
                            existing.icon_url = ui_room.icon_url;
                        }
                        if raw_has_desc {
                            existing.description = ui_room.description;
                        }
                        if !ui_room.member_ids.is_empty() {
                            existing.member_ids = ui_room.member_ids;
                        }
                        if !ui_room.member_roles.is_empty() {
                            existing.member_roles = ui_room.member_roles;
                        }
                        if ui_room.direct_partner_id.is_some() {
                            existing.direct_partner_id = ui_room.direct_partner_id;
                        }
                        existing.sticky = ui_room.sticky;
                        existing.unread_num = ui_room.unread_num;
                        existing.mention_num = ui_room.mention_num;
                        existing.mytask_num = ui_room.mytask_num;
                        if ui_room.message_num > 0 {
                            existing.message_num = ui_room.message_num;
                        }
                        if ui_room.file_num > 0 {
                            existing.file_num = ui_room.file_num;
                        }
                        if ui_room.task_num > 0 {
                            existing.task_num = ui_room.task_num;
                        }
                        if ui_room.last_update_time > 0 {
                            existing.last_update_time = ui_room.last_update_time;
                        }
                    }
                    None => self.state.rooms.push(ui_room),
                }
                self.seed_room_members_for_room(room_id);
                self.state.rebuild_folder_tree();
                self.state.recompute_badge_counts();
                self.sync_os_badges();
                let mut tasks = Vec::new();
                if !new_icon.is_empty() {
                    tasks.push(self.fetch_room_avatar_candidates(vec![(new_icon, is_group)]));
                }
                tasks.push(self.maybe_notify_on_unread_increase(
                    room_id,
                    prev_unread,
                    new_unread,
                    prev_mention,
                    new_mention,
                ));
                Task::batch(tasks)
            }
            SyncEvent::RoomRemoved { room_id } => {
                self.state.rooms.retain(|r| r.room_id != room_id);
                if self.state.active_room_id == Some(room_id) {
                    self.state.set_composer_room(self.state.rooms.first().map(|r| r.room_id));
                    self.state.last_timeline_scroll_at = None;
                    self.state.last_timeline_scroll_y = None;
                }
                self.state.recompute_badge_counts();
                self.sync_os_badges();
                Task::none()
            }
            SyncEvent::TaskUpdated { room_id, tasks } => {
                let ui_tasks: Vec<TaskItem> =
                    tasks.into_iter().map(|t| self.api_task_to_ui(t)).collect();
                let entry = self.state.tasks_by_room.entry(room_id).or_default();
                for t in ui_tasks {
                    if let Some(ex) = entry.iter_mut().find(|x| x.task_id == t.task_id) {
                        *ex = t;
                    } else {
                        entry.push(t);
                    }
                }
                recompute_room_task_counts(&mut self.state, room_id);
                self.sync_os_badges();
                if self.state.authoritative_my_tasks_count.is_some() {
                    return self.fetch_tasks_and_bookmarks();
                }
                Task::none()
            }
            SyncEvent::TaskRemoved { room_id, task_id } => {
                let my_id = self.state.my_account_id();
                let removed_my_open = self
                    .state
                    .tasks_by_room
                    .get(&room_id)
                    .and_then(|list| list.iter().find(|t| t.task_id == task_id))
                    .is_some_and(|t| {
                        t.status == TaskStatus::Open
                            && (my_id == 0 || t.assignee_account_id == my_id)
                    });
                if let Some(list) = self.state.tasks_by_room.get_mut(&room_id) {
                    list.retain(|t| t.task_id != task_id);
                }
                if removed_my_open {
                    adjust_authoritative_my_tasks_count(&mut self.state, -1);
                }
                recompute_room_task_counts(&mut self.state, room_id);
                self.sync_os_badges();
                Task::none()
            }
            SyncEvent::UnreadChanged {
                room_id,
                unread_num,
                mention_num,
                mytask_num,
            } => {
                let (prev_unread, prev_mention, prev_mytask) = self
                    .state
                    .rooms
                    .iter()
                    .find(|r| r.room_id == room_id)
                    .map(|r| (r.unread_num, r.mention_num, r.mytask_num))
                    .unwrap_or((0, 0, 0));
                if let Some(room) = self.state.rooms.iter_mut().find(|r| r.room_id == room_id) {
                    room.unread_num = unread_num;
                    room.mention_num = mention_num;
                    room.mytask_num = mytask_num;
                }
                if prev_mytask != mytask_num {
                    let delta = (mytask_num as i64 - prev_mytask as i64)
                        .clamp(i32::MIN as i64, i32::MAX as i64)
                        as i32;
                    adjust_authoritative_my_tasks_count(&mut self.state, delta);
                }
                self.state.recompute_badge_counts();
                self.sync_os_badges();
                self.maybe_notify_on_unread_increase(
                    room_id,
                    prev_unread,
                    unread_num,
                    prev_mention,
                    mention_num,
                )
            }
            SyncEvent::CategoriesUpdated { categories } => {
                self.state.categories = categories
                    .into_iter()
                    .map(|c| CategoryRecord {
                        id: c.id,
                        name: c.name,
                        room_ids: c.room_ids,
                    })
                    .collect();
                self.state.rebuild_folder_tree();
                self.persist_categories_async();
                Task::none()
            }
            SyncEvent::ContactUpdated { contact } => {
                let base_url = self.state.host_url.clone();
                self.upsert_known_account(&contact);
                let ui_c = api_contact_to_ui(contact, &base_url);
                let avatar = ui_c.avatar_url.clone();
                if let Some(ex) = self
                    .state
                    .contacts
                    .iter_mut()
                    .find(|c| c.account_id == ui_c.account_id)
                {
                    *ex = ui_c;
                } else {
                    self.state.contacts.push(ui_c);
                }
                if !avatar.is_empty() {
                    self.fetch_media_urls(vec![avatar])
                } else {
                    Task::none()
                }
            }
        }
    }

    // ========================================================================
    // UI Message Handler (Every UiMessage Variant)
    // ========================================================================

    fn handle_ui_message(&mut self, msg: UiMessage) -> Task<AppMsg> {
        match msg {
            UiMessage::NoOp => Task::none(),
            UiMessage::Host(ev) => self.handle_host_event(ev),
            UiMessage::WindowOpened(id) => {
                self.state.window_id = Some(id);
                #[cfg(target_os = "macos")]
                if !self.macos_menu_tray_initialized {
                    self.macos_menu_tray_initialized = true;
                    crate::notification::init_macos_notifications(self.host_tx.clone());
                    let menu = crate::menu::build_native_menu_bar();
                    crate::menu::init_menu_for_nsapp(&menu);
                    self.app_menu = Some(menu);
                    let icon_variant = self.state.config.icon_variant().as_str().to_string();
                    crate::taskbar::set_macos_dock_icon_for_variant(&icon_variant);
                    self.tray_icon = crate::tray::build_tray_for_variant(&icon_variant);
                    self.sync_os_badges();
                }
                // Capture native Win32 HWND via `window::run` so menu bar, taskbar badges, and Save As owner attach cleanly.
                window::run(id, |handle| {
                    #[cfg(target_os = "macos")]
                    macos_input::install(handle);
                    extract_hwnd(handle)
                })
                .map(AppMsg::WindowHwndCaptured)
            }
            UiMessage::WindowEvent(id, event) => self.handle_window_event(id, event),
            UiMessage::SystemThemeChanged(mode) => {
                self.state.system_is_dark = mode == iced::theme::Mode::Dark;
                self.sync_active_theme();
                Task::none()
            }
            UiMessage::DismissToast(id) => {
                self.state.toasts.retain(|t| t.id != id);
                Task::none()
            }
            UiMessage::ClearHighlightMessage(mid) => {
                if self.state.highlighted_message_id.as_deref() == Some(mid.as_str()) {
                    self.state.highlighted_message_id = None;
                }
                Task::none()
            }

            // --- Auth & Session ---
            UiMessage::SelectAuthHost(host) => {
                let trimmed = host.trim().to_string();
                if !crate::auth_helper::is_allowed_chatwork_host(&trimmed) {
                    return self.toast(
                        "Host Chatwork không hợp lệ. Chỉ hỗ trợ chatwork.com và kcw.kddi.ne.jp.",
                        ToastKind::Warning,
                    );
                }
                self.state.host_url = trimmed.clone();
                self.state.config.chatwork_host = trimmed;
                self.state.config.save();
                Task::none()
            }
            UiMessage::StartLogin => {
                let host = self.state.host_url.clone();
                self.state.auth = AuthState::LoggingIn { host: host.clone() };
                self.state.active_modal = ActiveModal::None;
                Task::perform(
                    async move {
                        crate::auth_helper::spawn_auth_helper(Some(host))
                            .await
                            .map_err(|e| e.to_string())
                    },
                    AppMsg::AuthBundleCaptured,
                )
            }
            UiMessage::OpenOfflinePreview => {
                self.state.offline_preview_mode = true;
                if self.state.active_room_id.is_none() {
                    if let Some(first_id) = self.state.rooms.first().map(|r| r.room_id) {
                        return self.select_room(first_id, None);
                    }
                }
                Task::none()
            }
            UiMessage::AuthCompleted(_) | UiMessage::InitLoadCompleted(_) => Task::none(),
            UiMessage::LogoutRequested => {
                if let Some(mut handle) = self.sync_handle.take() {
                    handle.stop();
                }
                let _ = crate::session::clear_session();
                self.client = None;
                self.sync_mcp_client();
                self.state.auth = AuthState::LoggedOut { error: None };
                self.state.sync_status = SyncStatus::Disconnected;
                self.state.offline_preview_mode = false;
                self.state.active_modal = ActiveModal::None;
                self.state.show_header_profile_menu = false;
                self.state.open_folder_menu_id = None;
                self.state.composer_plugins_open = false;
                self.state.message_plugin_menu_id = None;
                self.state.my_profile = None;
                self.state.rooms.clear();
                self.state.room_members.clear();
                self.state.messages_by_room.clear();
                self.state.room_messages_error.clear();
                self.state.tasks_by_room.clear();
                self.state.files_by_room.clear();
                self.state.bookmarks.clear();
                self.state.contacts.clear();
                self.state.known_accounts.clear();
                self.state.accounts_inflight.clear();
                self.api_contacts.clear();
                self.accounts_fetched.clear();
                self.members_fetch_inflight.clear();
                self.members_fetched.clear();
                self.state.incoming_requests.clear();
                self.state.categories.clear();
                self.state.folder_tree.clear();
                self.state.avatar_handles.clear();
                self.state.avatar_lru_seq.clear();
                self.state.avatar_lru_clock = 0;
                self.state.media_inflight.clear();
                self.state.media_failed_at.clear();
                self.state.header_search_query.clear();
                self.state.my_profile_intro_editor = text_editor::Content::new();
                self.state.web_sidebar_mode = WebSidebarMode::Chat;
                self.state.web_category_dropdown_open = false;
                self.animated_emoticons_inflight.clear();
                self.last_notified_message_id.clear();
                self.last_notified_room_at.clear();
                self.last_load_older_at = None;
                self.pending_unread_counts.clear();
                self.recent_room_order.clear();
                self.pending_jump_message = None;
                self.clear_message_text_select();
                self.state.unread_divider_message_id = None;
                self.state.last_timeline_scroll_at = None;
                self.state.last_timeline_scroll_y = None;
                self.state.set_composer_room(None);
                self.state.total_unread_count = 0;
                self.state.total_mention_count = 0;
                self.state.total_my_tasks_count = 0;
                self.state.authoritative_my_tasks_count = None;
                self.state.room_info.expanded_task_group_ids.clear();
                self.active_ai_req_id = None;
                self.state.ai.loading = false;
                self.state.ai.active_label.clear();
                self.state.ai.latest_result = None;
                self.state.ai.recent_results.clear();
                self.state.ai.error = None;
                self.sync_os_badges();
                self.sync_mcp_snapshot();
                if let Some(ref store) = self.storage {
                    let store = store.clone();
                    return Task::perform(
                        async move {
                            let _ = store.clear_caches().await;
                        },
                        |_| AppMsg::Ui(UiMessage::NoOp),
                    );
                }
                Task::none()
            }
            UiMessage::RetryReconnect => {
                if let Some(ref handle) = self.sync_handle {
                    handle.trigger_sync_now();
                    self.state.sync_status = SyncStatus::Connecting;
                } else if self.client.is_some() {
                    return self.fetch_init_load();
                }
                Task::none()
            }

            // --- Header & Global Navigation ---
            UiMessage::OpenGlobalSearch => {
                self.state.show_header_profile_menu = false;
                let prefill = self.state.header_search_query.clone();
                let should_submit = !prefill.trim().is_empty();
                self.state.active_modal = ActiveModal::GlobalSearch(GlobalSearchModalState {
                    query: prefill,
                    room_filter_id: None,
                    ..Default::default()
                });
                let focus_task = operation::focus(self.state.global_search_input_id.clone());
                if should_submit {
                    Task::batch([
                        focus_task,
                        self.handle_ui_message(UiMessage::GlobalSearchSubmit),
                    ])
                } else {
                    focus_task
                }
            }
            UiMessage::HeaderSearchQueryChanged(q) => {
                self.state.header_search_query = q;
                Task::none()
            }
            UiMessage::HeaderSearchSubmit => {
                self.state.show_header_profile_menu = false;
                let prefill = self.state.header_search_query.trim().to_string();
                let should_submit = !prefill.is_empty();
                self.state.active_modal = ActiveModal::GlobalSearch(GlobalSearchModalState {
                    query: prefill,
                    room_filter_id: None,
                    ..Default::default()
                });
                let focus_task = operation::focus(self.state.global_search_input_id.clone());
                if should_submit {
                    Task::batch([
                        focus_task,
                        self.handle_ui_message(UiMessage::GlobalSearchSubmit),
                    ])
                } else {
                    focus_task
                }
            }
            UiMessage::OpenMemberActionModal {
                account_id,
                room_id,
            } => {
                if account_id == 0 {
                    return Task::none();
                }
                self.state.show_header_profile_menu = false;
                self.state.open_folder_menu_id = None;
                let modal = build_member_action_modal_state(
                    &self.state,
                    &self.api_contacts,
                    account_id,
                    room_id,
                    self.client.is_some(),
                );
                let avatar_url = modal.avatar_url.clone();
                self.state.active_modal = ActiveModal::MemberAction(modal);
                let mut tasks = Vec::new();
                if !avatar_url.is_empty() {
                    tasks.push(self.fetch_media_urls(vec![avatar_url]));
                }
                if let Some(client) = self.client.clone() {
                    tasks.push(Task::perform(
                        async move { client.get_account_profile(account_id).await },
                        move |result| AppMsg::MemberProfileLoaded { account_id, result },
                    ));
                }
                if tasks.is_empty() {
                    Task::none()
                } else {
                    Task::batch(tasks)
                }
            }
            UiMessage::MemberActionToggleFullProfile(show) => {
                if let ActiveModal::MemberAction(ref mut modal) = self.state.active_modal {
                    modal.show_full_profile = show;
                }
                Task::none()
            }
            UiMessage::OpenDirectChatFromMember(account_id) => {
                let modal_direct_rid = match &self.state.active_modal {
                    ActiveModal::MemberAction(m) if m.account_id == account_id => m.direct_room_id,
                    _ => None,
                };
                self.state.active_modal = ActiveModal::None;
                if account_id == 0 {
                    return Task::none();
                }
                if account_id == self.state.my_account_id() {
                    if let Some(my_rid) = self
                        .state
                        .rooms
                        .iter()
                        .find(|r| r.room_type == RoomType::My)
                        .map(|r| r.room_id)
                    {
                        return self.select_room(my_rid, None);
                    }
                    return self.toast("Không tìm thấy phòng My Chat.", ToastKind::Info);
                }
                if let Some(rid) = modal_direct_rid
                    .filter(|&rid| rid > 0 && self.state.rooms.iter().any(|r| r.room_id == rid))
                {
                    self.state.sidebar_tab = SidebarTab::User;
                    return self.select_room(rid, None);
                }
                self.handle_ui_message(UiMessage::OpenOrStartDirectChat(account_id))
            }
            UiMessage::OpenMemberWebProfile(chatwork_id) => {
                match crate::api::models::chatwork_profile_url(&chatwork_id) {
                    Some(url) => {
                        let _ = open::that(&url);
                        self.toast(
                            "Đã mở trang cá nhân trên Chatwork Web.",
                            ToastKind::Info,
                        )
                    }
                    None => self.toast(
                        "Thành viên này chưa thiết lập Chatwork ID công khai.",
                        ToastKind::Info,
                    ),
                }
            }
            UiMessage::MentionMemberFromModal { account_id, name } => {
                self.state.active_modal = ActiveModal::None;
                if account_id == 0
                    || self.state.active_room().is_none_or(|r| r.is_readonly())
                {
                    return Task::none();
                }
                let clean_name = name.trim();
                let snippet = if clean_name.is_empty() {
                    format!("[To:{account_id}]\n")
                } else {
                    format!("[To:{account_id}] {clean_name}\n")
                };
                self.insert_into_composer(&snippet);
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::ToggleHeaderProfileMenu => {
                self.state.show_header_profile_menu = !self.state.show_header_profile_menu;
                Task::none()
            }
            UiMessage::NextHeaderQuote => {
                self.state.header_quote_index = self.state.header_quote_index.wrapping_add(1);
                Task::none()
            }
            UiMessage::QuickToggleTheme => {
                let currently_dark = self.state.is_dark();
                apply_quick_toggle_theme(&mut self.state.config, currently_dark);
                self.sync_active_theme();
                self.state.config.save();
                Task::none()
            }
            UiMessage::OpenCreateGroupModal => {
                self.state.show_header_profile_menu = false;
                let mut member_roles = HashMap::new();
                let my_id = self.state.my_account_id();
                if my_id > 0 {
                    member_roles.insert(my_id, RoomRole::Admin);
                }
                self.state.active_modal = ActiveModal::RoomSettings(RoomSettingsModalState {
                    mode: RoomSettingsMode::CreateGroup,
                    active_tab: RoomSettingsTab::General,
                    name: String::new(),
                    description_editor: text_editor::Content::new(),
                    member_roles,
                    member_search: String::new(),
                    invite_enabled: false,
                    invite_url: String::new(),
                    invite_need_acceptance: true,
                    confirm_leave_or_delete: false,
                    saving: false,
                    error: None,
                });
                Task::none()
            }
            UiMessage::OpenTasksGlobalModal(tab) => {
                self.state.show_header_profile_menu = false;
                let cached_tasks = self.collect_cached_my_tasks();
                let cached_bookmarks = self.collect_cached_bookmarks();
                self.state.active_modal = ActiveModal::TasksAndBookmarks(TasksGlobalModalState {
                    active_tab: tab,
                    loading: self.client.is_some(),
                    my_tasks: cached_tasks,
                    bookmarks: cached_bookmarks,
                    ..Default::default()
                });
                self.fetch_tasks_and_bookmarks()
            }
            UiMessage::OpenContactsModal => {
                self.state.show_header_profile_menu = false;
                self.state.active_modal = ActiveModal::Contacts(ContactsModalState {
                    loading: self.client.is_some(),
                    ..Default::default()
                });
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        let (contacts, requests) =
                            tokio::join!(client.get_contacts(), client.get_contact_requests());
                        (contacts, requests)
                    },
                    |(contacts, requests)| AppMsg::ContactsRefreshed { contacts, requests },
                )
            }
            UiMessage::OpenSettingsModal(tab) => {
                self.state.show_header_profile_menu = false;
                let detected_ai_clis = api_ai::detect_installed_ai_clis();
                let mut profile_form = MyProfileFormState::default();
                if let Some(ref me) = self.state.my_profile {
                    profile_form.seed_from_user(me);
                }
                self.state.active_modal = ActiveModal::Settings(SettingsModalState {
                    active_tab: tab,
                    toolbar_scope: ToolbarScope::Global,
                    pr_project_input: self.state.config.pr_project_name.clone(),
                    detected_ai_clis,
                    mcp_server_port_input: self.state.config.mcp_server.port.to_string(),
                    profile_form,
                    ..Default::default()
                });
                if tab == SettingsTab::Ai && self.should_auto_fetch_ai_models(false) {
                    return self.spawn_fetch_ai_models();
                }
                if tab == SettingsTab::Account {
                    return self.spawn_load_my_profile_detail();
                }
                Task::none()
            }
            UiMessage::OpenUpdateModal => {
                self.state.show_header_profile_menu = false;
                if self.updater.status.available_versions.is_empty()
                    && self.updater.status.phase == "idle"
                {
                    self.updater.check_host(true, self.host_tx.clone());
                }
                self.state.updater_status = self.updater.status.clone();
                self.state.active_modal = ActiveModal::Update(UpdateModalState {
                    checking_requested: self.updater.status.phase == "checking",
                });
                Task::none()
            }
            UiMessage::OpenAboutModal => {
                self.state.show_header_profile_menu = false;
                self.state.active_modal = ActiveModal::About;
                Task::none()
            }
            UiMessage::OpenShortcutsGuideModal => {
                self.state.show_header_profile_menu = false;
                if matches!(self.state.active_modal, ActiveModal::ShortcutsGuide) {
                    self.state.active_modal = ActiveModal::None;
                } else {
                    self.state.active_modal = ActiveModal::ShortcutsGuide;
                }
                Task::none()
            }
            UiMessage::CloseModal => {
                self.state.active_modal = ActiveModal::None;
                self.state.open_folder_menu_id = None;
                self.state.composer_plugins_open = false;
                self.state.message_plugin_menu_id = None;
                Task::none()
            }
            UiMessage::NavigateBack => {
                if let Some(prev) = self.state.room_history_back.pop() {
                    if let Some(cur) = self.state.active_room_id {
                        self.state.room_history_forward.push(cur);
                    }
                    return self.select_room_internal(prev, None, false);
                }
                Task::none()
            }
            UiMessage::NavigateForward => {
                if let Some(next) = self.state.room_history_forward.pop() {
                    if let Some(cur) = self.state.active_room_id {
                        self.state.room_history_back.push(cur);
                    }
                    return self.select_room_internal(next, None, false);
                }
                Task::none()
            }
            UiMessage::RefreshAllData => {
                if let Some(client) = self.client.clone() {
                    self.members_fetched.clear();
                    let mut tasks = vec![
                        self.fetch_init_load(),
                        Task::perform(
                            async move { client.get_categories().await },
                            AppMsg::CategoriesFallbackLoaded,
                        ),
                    ];
                    if let Some(rid) = self.state.active_room_id {
                        tasks.push(self.fetch_room_data(rid));
                    }
                    return Task::batch(tasks);
                }
                Task::none()
            }

            // --- Layout Splitters & Zoom ---
            UiMessage::StartResizeSidebar => {
                self.state.resizing_sidebar = true;
                self.state.resizing_right_panel = false;
                Task::none()
            }
            UiMessage::StartResizeRightPanel => {
                self.state.resizing_right_panel = true;
                self.state.resizing_sidebar = false;
                Task::none()
            }
            UiMessage::StopResizePanels => {
                if self.state.resizing_sidebar || self.state.resizing_right_panel {
                    self.state.resizing_sidebar = false;
                    self.state.resizing_right_panel = false;
                    self.state.config.save();
                }
                Task::none()
            }
            UiMessage::PointerMoved(x, _y) => {
                let scale = self.scale_factor().max(0.5);
                let logical_x = x;
                let total_w = (self.state.window_size.width / scale).max(900.0);
                if self.state.resizing_sidebar {
                    self.state.config.sidebar_width = logical_x.clamp(200.0, 480.0);
                } else if self.state.resizing_right_panel {
                    self.state.config.right_panel_width =
                        (total_w - logical_x).clamp(240.0, 520.0);
                }
                Task::none()
            }
            UiMessage::ToggleRightPanel => {
                self.state.config.show_right_panel = !self.state.config.show_right_panel;
                self.state.config.save();
                Task::none()
            }
            UiMessage::ZoomIn => self.adjust_zoom(ZOOM_STEP),
            UiMessage::ZoomOut => self.adjust_zoom(-ZOOM_STEP),
            UiMessage::ZoomReset => self.set_zoom(1.0),
            UiMessage::SetZoomFactor(z) => self.set_zoom(z),

            // --- Sidebar, Room Filter & THK Folder Tree ---
            UiMessage::SidebarSearchChanged(q) => {
                self.state.sidebar_search = q;
                self.state.open_folder_menu_id = None;
                Task::none()
            }
            UiMessage::SetRoomFilter(f) => {
                match f {
                    RoomFilter::Group => {
                        self.state.sidebar_tab = SidebarTab::Group;
                        self.state.room_filter = RoomFilter::All;
                    }
                    RoomFilter::Direct | RoomFilter::MyChat => {
                        self.state.sidebar_tab = SidebarTab::User;
                        self.state.room_filter = RoomFilter::All;
                    }
                    other => {
                        self.state.room_filter = other;
                    }
                }
                Task::none()
            }
            UiMessage::SelectCategory(cat_id) => {
                self.state.selected_category_id = cat_id;
                Task::none()
            }
            UiMessage::SelectRoom(room_id) => {
                self.state.open_folder_menu_id = None;
                self.state.composer_plugins_open = false;
                self.state.message_plugin_menu_id = None;
                self.select_room(room_id, None)
            }
            UiMessage::JumpToMessage {
                room_id,
                message_id,
            } => {
                if !is_room_accessible_for_navigation(&self.state.rooms, room_id) {
                    return self.toast(
                        "Liên kết không hợp lệ hoặc phòng chat không tồn tại / bạn không có quyền truy cập.",
                        ToastKind::Error,
                    );
                }
                let target_mid = message_id.trim().to_string();
                if target_mid.is_empty() {
                    self.state.active_modal = ActiveModal::None;
                    self.state.open_folder_menu_id = None;
                    self.state.composer_plugins_open = false;
                    self.state.message_plugin_menu_id = None;
                    return self.select_room(room_id, None);
                }
                let already_cached = self
                    .state
                    .messages_by_room
                    .get(&room_id)
                    .is_some_and(|msgs| msgs.iter().any(|m| m.message_id == target_mid));
                if already_cached {
                    self.state.active_modal = ActiveModal::None;
                    self.state.open_folder_menu_id = None;
                    self.state.composer_plugins_open = false;
                    self.state.message_plugin_menu_id = None;
                    return self.select_room(room_id, Some(target_mid));
                }
                // Message is not in local cache yet: validate via `load_chat_around` BEFORE
                // switching `active_room_id` so broken/deleted links never kick the user out of chat!
                let Some(client) = self.client.clone() else {
                    return self.toast(
                        "Liên kết tin nhắn không tồn tại hoặc không thể xác minh khi ngoại tuyến.",
                        ToastKind::Error,
                    );
                };
                let target_for_msg = target_mid.clone();
                Task::perform(
                    async move { client.load_chat_around(room_id, &target_mid, 40).await },
                    move |result| AppMsg::JumpLinkValidated {
                        room_id,
                        target_message_id: target_for_msg,
                        result,
                    },
                )
            }
            UiMessage::ToggleFolderCollapse(folder_id) => {
                self.state.open_folder_menu_id = None;
                if !self.state.config.folder_prefs.collapsed.remove(&folder_id) {
                    self.state
                        .config
                        .folder_prefs
                        .collapsed
                        .insert(folder_id);
                }
                self.persist_folder_prefs();
                Task::none()
            }
            UiMessage::ToggleFolderMenu(target) => {
                toggle_folder_menu_state(&mut self.state.open_folder_menu_id, target);
                Task::none()
            }
            UiMessage::OpenCreateSubfolder { parent_id } => {
                self.state.open_folder_menu_id = None;
                let sibling_count = self.sibling_ids_for_parent(&parent_id).len();
                self.state.active_modal = ActiveModal::FolderEditor(FolderEditorState {
                    mode: FolderEditorMode::CreateSubfolder {
                        parent_id: parent_id.clone(),
                    },
                    name: String::new(),
                    parent_id,
                    position: sibling_count + 1,
                    selected_room_ids: HashSet::new(),
                    picker_filter: FolderRoomPickerFilter::All,
                    picker_search: String::new(),
                    pending_contact_notice: None,
                    saving: false,
                    error: None,
                });
                Task::none()
            }
            UiMessage::OpenEditFolder { folder_id } => {
                self.state.open_folder_menu_id = None;
                let Some(cat) = self
                    .state
                    .categories
                    .iter()
                    .find(|c| c.id == folder_id)
                    .cloned()
                else {
                    return Task::none();
                };
                let parent_id = self
                    .state
                    .config
                    .folder_prefs
                    .parents
                    .get(&folder_id)
                    .cloned()
                    .unwrap_or_default();
                let siblings = self.sibling_ids_for_parent(&parent_id);
                let position = siblings
                    .iter()
                    .position(|id| id == &folder_id)
                    .map(|i| i + 1)
                    .unwrap_or(1);
                self.state.active_modal = ActiveModal::FolderEditor(FolderEditorState {
                    mode: FolderEditorMode::EditFolder { folder_id },
                    name: cat.name,
                    parent_id,
                    position,
                    selected_room_ids: cat.room_ids.into_iter().collect(),
                    picker_filter: FolderRoomPickerFilter::All,
                    picker_search: String::new(),
                    pending_contact_notice: None,
                    saving: false,
                    error: None,
                });
                Task::none()
            }
            UiMessage::OpenReparentFolder { folder_id } => {
                self.state.open_folder_menu_id = None;
                let Some(cat) = self
                    .state
                    .categories
                    .iter()
                    .find(|c| c.id == folder_id)
                    .cloned()
                else {
                    return Task::none();
                };
                let parent_id = self
                    .state
                    .config
                    .folder_prefs
                    .parents
                    .get(&folder_id)
                    .cloned()
                    .unwrap_or_default();
                let siblings = self.sibling_ids_for_parent(&parent_id);
                let position = siblings
                    .iter()
                    .position(|id| id == &folder_id)
                    .map(|i| i + 1)
                    .unwrap_or(1);
                self.state.active_modal = ActiveModal::FolderEditor(FolderEditorState {
                    mode: FolderEditorMode::Reparent { folder_id },
                    name: cat.name,
                    parent_id,
                    position,
                    selected_room_ids: cat.room_ids.into_iter().collect(),
                    picker_filter: FolderRoomPickerFilter::All,
                    picker_search: String::new(),
                    pending_contact_notice: None,
                    saving: false,
                    error: None,
                });
                Task::none()
            }
            UiMessage::MoveFolderSibling { folder_id, delta } => {
                let parent_id = self
                    .state
                    .config
                    .folder_prefs
                    .parents
                    .get(&folder_id)
                    .cloned()
                    .unwrap_or_default();
                let siblings = self.sibling_ids_for_parent(&parent_id);
                if let Some(idx) = siblings.iter().position(|id| id == &folder_id) {
                    let target = if delta < 0 {
                        idx.saturating_sub((-delta) as usize)
                    } else {
                        (idx + delta as usize).min(siblings.len().saturating_sub(1))
                    };
                    let _ = folders::reparent_and_position(
                        &self.state.categories,
                        &mut self.state.config.folder_prefs,
                        &folder_id,
                        &parent_id,
                        Some(target + 1),
                    );
                    self.state.rebuild_folder_tree();
                    self.persist_folder_prefs();
                }
                Task::none()
            }
            UiMessage::ToggleRoomPin(room_id) => {
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                let Some(room) = self.state.rooms.iter_mut().find(|r| r.room_id == room_id) else {
                    return Task::none();
                };
                let prev_sticky = room.sticky;
                let sticky = !prev_sticky;
                room.sticky = sticky;
                Task::perform(
                    async move {
                        client
                            .toggle_pin(room_id, sticky)
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    },
                    move |result| AppMsg::RoomPinToggled {
                        room_id,
                        sticky,
                        prev_sticky,
                        result,
                    },
                )
            }
            UiMessage::ToggleRoomMute(room_id) => {
                let Some(room) = self.state.rooms.iter_mut().find(|r| r.room_id == room_id) else {
                    return Task::none();
                };
                let prev_muted = room.is_muted;
                let muted = !prev_muted;
                room.is_muted = muted;
                if muted {
                    self.state.config.muted_room_ids.insert(room_id);
                } else {
                    self.state.config.muted_room_ids.remove(&room_id);
                }
                self.state.recompute_badge_counts();
                self.sync_os_badges();
                let Some(client) = self.client.clone() else {
                    self.state.config.save();
                    return Task::none();
                };
                Task::perform(
                    async move {
                        client
                            .toggle_mute(room_id, muted)
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    },
                    move |result| AppMsg::RoomMuteToggled {
                        room_id,
                        muted,
                        prev_muted,
                        result,
                    },
                )
            }
            UiMessage::MarkRoomRead(room_id) => {
                let last_id = self
                    .state
                    .messages_by_room
                    .get(&room_id)
                    .and_then(|v| latest_numeric_message_id(v));
                if let Some(room) = self.state.rooms.iter_mut().find(|r| r.room_id == room_id) {
                    room.unread_num = 0;
                    room.mention_num = 0;
                }
                self.state.recompute_badge_counts();
                self.sync_os_badges();
                let (Some(client), Some(last_id)) = (self.client.clone(), last_id) else {
                    return Task::none();
                };
                Task::perform(
                    async move { client.mark_read(room_id, &last_id).await },
                    move |result| AppMsg::RoomReadSynced { room_id, result },
                )
            }
            UiMessage::MarkRoomUnread(room_id) => {
                let Some(last_id) = self
                    .state
                    .messages_by_room
                    .get(&room_id)
                    .and_then(|v| latest_numeric_message_id(v))
                else {
                    return Task::none();
                };
                if let Some(room) = self.state.rooms.iter_mut().find(|r| r.room_id == room_id) {
                    room.unread_num = room.unread_num.max(1);
                }
                self.state.recompute_badge_counts();
                self.sync_os_badges();
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        client
                            .mark_unread(room_id, &last_id)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    |result| {
                        AppMsg::Ui(UiMessage::ApiActionCompleted {
                            ok_toast: None,
                            result,
                        })
                    },
                )
            }
            UiMessage::SetSidebarTab(tab) => {
                self.state.sidebar_tab = tab;
                self.state.open_folder_menu_id = None;
                Task::none()
            }
            UiMessage::ToggleSidebarOtherUsers => {
                self.state.sidebar_other_users_collapsed =
                    !self.state.sidebar_other_users_collapsed;
                Task::none()
            }
            UiMessage::WebSetSidebarMode(mode) => {
                self.state.web_sidebar_mode = mode;
                self.state.web_category_dropdown_open = false;
                if mode == WebSidebarMode::Bookmark
                    && self.state.bookmarks.is_empty()
                    && self.client.is_some()
                {
                    return self.fetch_tasks_and_bookmarks();
                }
                Task::none()
            }
            UiMessage::WebToggleSidebarCollapsed => {
                toggle_left_sidebar_collapsed(&mut self.state);
                Task::none()
            }
            UiMessage::WebToggleAiPanelCollapsed => {
                self.state.web_ai_panel_collapsed = !self.state.web_ai_panel_collapsed;
                Task::none()
            }
            UiMessage::WebToggleCategoryDropdown => {
                self.state.web_category_dropdown_open = !self.state.web_category_dropdown_open;
                Task::none()
            }
            UiMessage::OpenOrStartDirectChat(account_id) => {
                let existing_rid = self
                    .state
                    .rooms
                    .iter()
                    .find(|r| {
                        r.direct_partner_id == Some(account_id)
                            || (r.room_type == RoomType::Direct
                                && r.member_ids.contains(&account_id))
                    })
                    .map(|r| r.room_id)
                    .or_else(|| {
                        self.state
                            .contacts
                            .iter()
                            .find(|c| c.account_id == account_id)
                            .and_then(|c| c.room_id)
                    })
                    .or_else(|| {
                        self.state
                            .known_accounts
                            .get(&account_id)
                            .and_then(|c| c.room_id)
                    })
                    .or_else(|| self.api_contacts.get(&account_id).and_then(|c| c.room_id))
                    .filter(|&rid| rid > 0);

                if let Some(rid) = existing_rid {
                    self.state.sidebar_tab = SidebarTab::User;
                    return self.select_room(rid, None);
                }

                if account_id > 0 && account_id != self.state.my_account_id() {
                    if let Some(client) = self.client.clone() {
                        return Task::perform(
                            async move {
                                client
                                    .start_direct_chat(account_id)
                                    .await
                                    .map_err(|e| e.to_string())
                            },
                            move |result| AppMsg::DirectChatStarted { account_id, result },
                        );
                    }
                }

                let resolved = self.state.resolve_account_name(account_id);
                let search_prefill = if resolved.starts_with("User #") {
                    String::new()
                } else {
                    resolved.clone()
                };
                self.state.active_modal = ActiveModal::Contacts(ContactsModalState {
                    search_query: search_prefill,
                    loading: false,
                    ..Default::default()
                });
                self.toast(
                    format!("Chưa có phòng chat trực tiếp với {resolved}. Mở Danh bạ để kết nối."),
                    ToastKind::Info,
                )
            }

            // --- Timeline & Message Interactions ---
            UiMessage::RoomMessagesLoaded { .. }
            | UiMessage::RoomMembersLoaded { .. }
            | UiMessage::RoomTasksLoaded { .. }
            | UiMessage::RoomFilesLoaded { .. } => Task::none(),
            UiMessage::LoadOlderMessages => {
                let Some(room_id) = self.state.active_room_id else {
                    return Task::none();
                };
                let loaded_len = self.state.active_messages().len();
                let hidden_local = loaded_len.saturating_sub(self.state.timeline_visible_window);
                // Only do a local-only reveal when plenty (>15) of already-loaded older messages remain;
                // otherwise reveal the remaining local tail AND immediately fetch older history in the same action.
                if hidden_local > 15 {
                    self.state.timeline_visible_window =
                        (self.state.timeline_visible_window + 40).min(loaded_len);
                    return Task::none();
                }
                if hidden_local > 0 {
                    self.state.timeline_visible_window =
                        self.state.timeline_visible_window.max(loaded_len);
                }
                if self.state.loading_older_messages {
                    return Task::none();
                }
                let oldest = self
                    .state
                    .messages_by_room
                    .get(&room_id)
                    .and_then(|v| v.first())
                    .map(|m| m.message_id.clone());
                let Some(first_id) = oldest else {
                    return Task::none();
                };
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                self.state.loading_older_messages = true;
                self.last_load_older_at = Some(Instant::now());
                Task::perform(
                    async move { client.load_chat(room_id, Some(&first_id), None, 40).await },
                    move |result| AppMsg::RoomMessagesRaw {
                        room_id,
                        older: true,
                        result,
                    },
                )
            }
            UiMessage::RetryLoadRoomMessages(room_id) => {
                self.state.room_messages_error.remove(&room_id);
                self.fetch_room_data(room_id)
            }
            UiMessage::TimelineScrolled(vp) => {
                // `timeline.rs` uses `theme::thin_scrollbar_bottom()` (`Anchor::End`):
                // `abs_y == 0.0` / `rel_y == 0.0` is BOTTOM (latest messages);
                // `rel_y -> 1.0` is TOP (oldest messages).
                let scroll_y = vp.absolute_offset().y;
                apply_timeline_scroll_hover_guard(&mut self.state, scroll_y, Instant::now());
                let eval = evaluate_bottom_anchored_scroll(
                    scroll_y,
                    vp.relative_offset().y,
                    vp.bounds().height,
                    vp.content_bounds().height,
                    self.state.timeline_scrolled_up,
                );
                self.state.timeline_scrolled_up = eval.scrolled_up;
                // Expand virtualized window automatically when scrolling near TOP (oldest messages)
                if eval.near_top_expand {
                    let loaded_len = self.state.active_messages().len();
                    if self.state.timeline_visible_window < loaded_len {
                        self.state.timeline_visible_window =
                            (self.state.timeline_visible_window + 40).min(loaded_len);
                        return Task::none();
                    }
                    // Already showing all locally loaded messages and scrolled to the very top -> fetch older page
                    if eval.at_top_load_older && loaded_len > 0 && !self.state.loading_older_messages
                    {
                        let cooldown_ok = self
                            .last_load_older_at
                            .is_none_or(|at| at.elapsed() >= LOAD_OLDER_COOLDOWN);
                        let server_has_more = self
                            .state
                            .active_room_id
                            .and_then(|rid| self.state.has_more_older.get(&rid).copied())
                            .unwrap_or(true);
                        if cooldown_ok && server_has_more {
                            return self.handle_ui_message(UiMessage::LoadOlderMessages);
                        }
                    }
                }
                Task::none()
            }
            UiMessage::JumpToLatestMessages => {
                self.state.timeline_scrolled_up = false;
                self.state.highlighted_message_id = None;
                self.state.timeline_visible_window = 35;
                snap_timeline_to_latest(&self.state.timeline_scroll_id)
            }
            UiMessage::MessageHovered(mid) => {
                // Suppress hover churn while actively wheel-scrolling to prevent toolbar flicker & redraw storms.
                if mid.is_some()
                    && self
                        .state
                        .last_timeline_scroll_at
                        .is_some_and(|at| at.elapsed() < TIMELINE_SCROLL_HOVER_SUPPRESS)
                {
                    return Task::none();
                }
                if self.state.hovered_message_id == mid {
                    return Task::none();
                }
                self.state.hovered_message_id = mid;
                Task::none()
            }
            UiMessage::ToggleReactionPicker(mid) => {
                if self.state.reaction_picker_message_id == mid {
                    self.state.reaction_picker_message_id = None;
                    Task::none()
                } else {
                    let opened = mid.is_some();
                    self.state.reaction_picker_message_id = mid;
                    if opened {
                        self.fetch_all_official_animated_emoticons()
                    } else {
                        Task::none()
                    }
                }
            }
            UiMessage::ToggleReaction {
                room_id,
                message_id,
                reaction_type,
            } => {
                self.state.reaction_picker_message_id = None;
                if !can_toggle_reaction_for_message_id(&message_id) {
                    return Task::none();
                }
                let Some(client) = self.client.clone() else {
                    return self.toast(
                        "Chưa kết nối Chatwork nên không thể cập nhật reaction.",
                        ToastKind::Error,
                    );
                };
                let my_id = self.state.my_account_id();
                let mut add = true;
                let mut prev_reactions = Vec::new();
                if let Some(msgs) = self.state.messages_by_room.get_mut(&room_id) {
                    if let Some(m) = msgs.iter_mut().find(|m| m.message_id == message_id) {
                        if m.is_deleted {
                            return Task::none();
                        }
                        let (next_add, prev) =
                            apply_optimistic_reaction_toggle(&mut m.reactions, &reaction_type, my_id);
                        add = next_add;
                        prev_reactions = prev;
                    }
                }
                let anim_task = bbcode::emoticon_asset_filename_for_reaction(&reaction_type)
                    .map(|f| self.fetch_animated_emoticons_by_filenames([f]))
                    .unwrap_or_else(Task::none);
                let mid = message_id.clone();
                let api_task = Task::perform(
                    async move {
                        client
                            .toggle_reaction(room_id, &mid, &reaction_type, add)
                            .await
                    },
                    move |result| AppMsg::ReactionToggled {
                        room_id,
                        message_id,
                        add,
                        prev_reactions,
                        result,
                    },
                );
                Task::batch([api_task, anim_task])
            }
            UiMessage::ReplyToMessage {
                room_id,
                message_id,
                account_id,
                sender_name,
            } => {
                let snippet =
                    formatting::format_reply_tag(account_id, room_id, &message_id, &sender_name);
                self.insert_into_composer(&snippet);
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::QuoteMessage {
                account_id,
                send_time,
                body,
                ..
            } => {
                let snippet = formatting::format_quote_block(account_id, send_time, &body);
                self.insert_into_composer(&snippet);
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::StartEditMessage {
                room_id,
                message_id,
                body,
            } => {
                self.state.composer.editing_message = Some((room_id, message_id));
                self.state.composer.content = text_editor::Content::with_text(&body);
                self.refresh_mention_candidates();
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::CancelEditMessage => {
                self.state.composer.editing_message = None;
                let draft = self
                    .state
                    .active_room_id
                    .and_then(|rid| self.state.composer.drafts_by_room.get(&rid))
                    .cloned()
                    .unwrap_or_default();
                self.state.composer.content = text_editor::Content::with_text(&draft);
                self.refresh_mention_candidates();
                if self.state.composer.mention_query.is_some() {
                    if let Some(rid) = self.state.active_room_id {
                        if self.state.members_for_room(rid).is_empty() {
                            return self.ensure_room_members_loaded(rid);
                        }
                    }
                }
                Task::none()
            }
            UiMessage::RequestDeleteMessage {
                room_id,
                message_id,
                snippet,
            } => {
                self.state.active_modal = ActiveModal::ConfirmDeleteMessage {
                    room_id,
                    message_id,
                    snippet,
                };
                Task::none()
            }
            UiMessage::ConfirmDeleteMessage => {
                let ActiveModal::ConfirmDeleteMessage {
                    room_id,
                    message_id,
                    ..
                } = std::mem::take(&mut self.state.active_modal)
                else {
                    return Task::none();
                };
                if let Some(msgs) = self.state.messages_by_room.get_mut(&room_id) {
                    if let Some(m) = msgs.iter_mut().find(|m| m.message_id == message_id) {
                        m.is_deleted = true;
                        m.body = "[deleted]".to_string();
                        m.refresh_parsed_bbcode();
                    }
                }
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        client
                            .delete_chat(room_id, &message_id)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    |result| {
                        AppMsg::Ui(UiMessage::ApiActionCompleted {
                            ok_toast: Some("Đã xóa tin nhắn.".into()),
                            result,
                        })
                    },
                )
            }
            UiMessage::CopyMessageLink {
                room_id,
                message_id,
            } => {
                let base = self.state.host_url.trim_end_matches('/');
                let link = format!("{base}/#!rid{room_id}-{message_id}");
                let copy_task = iced::clipboard::write(link);
                let toast_task = self.toast("Đã sao chép liên kết tin nhắn.", ToastKind::Success);
                Task::batch([copy_task, toast_task])
            }
            UiMessage::CopyCodeBlock(code) => {
                let copy_task = iced::clipboard::write(code);
                let toast_task = self.toast("Đã sao chép nội dung [code].", ToastKind::Success);
                Task::batch([copy_task, toast_task])
            }
            UiMessage::CopyPlainText(text_val) => {
                let copy_task = iced::clipboard::write(text_val);
                let toast_task = self.toast("Đã sao chép vào clipboard.", ToastKind::Success);
                Task::batch([copy_task, toast_task])
            }
            UiMessage::StartMessageTextSelect {
                room_id,
                message_id,
                text,
            } => {
                self.state.text_select_room_id = Some(room_id);
                self.state.text_select_message_id = Some(message_id);
                self.state.text_select_content = text_editor::Content::with_text(&text);
                self.state.text_select_snippet.clear();
                operation::focus(self.state.text_select_editor_id.clone())
            }
            UiMessage::MessageTextSelectAction(action) => {
                apply_readonly_text_select_action(
                    &mut self.state.text_select_content,
                    &mut self.state.text_select_snippet,
                    action,
                );
                Task::none()
            }
            UiMessage::MessageTextSelectAll => {
                apply_readonly_text_select_action(
                    &mut self.state.text_select_content,
                    &mut self.state.text_select_snippet,
                    text_editor::Action::SelectAll,
                );
                Task::none()
            }
            UiMessage::ClearMessageTextSelect => {
                self.clear_message_text_select();
                Task::none()
            }
            UiMessage::CopySelectedMessageText => {
                let text_to_copy = if !self.state.text_select_snippet.is_empty() {
                    self.state.text_select_snippet.clone()
                } else {
                    self.state.text_select_content.text().trim().to_string()
                };
                if text_to_copy.is_empty() {
                    return Task::none();
                }
                let copy_task = iced::clipboard::write(text_to_copy);
                let toast_task =
                    self.toast("Đã sao chép đoạn văn bản đã chọn!", ToastKind::Success);
                Task::batch([copy_task, toast_task])
            }
            UiMessage::TranslateSelectedMessageText { inline } => {
                let text_to_translate = if !self.state.text_select_snippet.is_empty() {
                    self.state.text_select_snippet.clone()
                } else {
                    self.state.text_select_content.text().trim().to_string()
                };
                if text_to_translate.is_empty() {
                    return Task::none();
                }
                if inline {
                    if let Some(message_id) = self.state.text_select_message_id.clone() {
                        return self.handle_ui_message(UiMessage::TranslateMessageInline {
                            message_id,
                            text: text_to_translate,
                        });
                    }
                }
                let target_room_id = self
                    .state
                    .text_select_room_id
                    .or(self.state.active_room_id);
                self.handle_ui_message(UiMessage::OpenTranslatePopover {
                    text: text_to_translate,
                    target_room_id,
                })
            }
            UiMessage::ToggleBookmark {
                room_id,
                message_id,
            } => {
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                let prev_bookmarks = self.state.bookmarks.clone();
                let mut prev_bookmarked = self
                    .state
                    .bookmarks
                    .iter()
                    .any(|b| b.room_id == room_id && b.message_id == message_id);
                let mut toggled_msg: Option<ChatMessage> = None;
                if let Some(msgs) = self.state.messages_by_room.get_mut(&room_id) {
                    if let Some(m) = msgs.iter_mut().find(|m| m.message_id == message_id) {
                        prev_bookmarked = m.is_bookmarked;
                        m.is_bookmarked = !prev_bookmarked;
                        toggled_msg = Some(m.clone());
                    }
                }
                let add = !prev_bookmarked;
                if add {
                    if let Some(m) = toggled_msg {
                        let room_name = self
                            .state
                            .rooms
                            .iter()
                            .find(|r| r.room_id == room_id)
                            .map(|r| r.name.clone())
                            .unwrap_or_else(|| format!("Room #{room_id}"));
                        self.state
                            .bookmarks
                            .retain(|b| !(b.room_id == room_id && b.message_id == message_id));
                        self.state.bookmarks.insert(
                            0,
                            BookmarkItem {
                                bookmark_id: format!("{room_id}-{message_id}"),
                                room_id,
                                room_name,
                                message_id: m.message_id,
                                account_id: m.account_id,
                                sender_name: m.sender_name,
                                body: m.body,
                                send_time: m.send_time,
                            },
                        );
                    }
                } else {
                    self.state
                        .bookmarks
                        .retain(|b| !(b.room_id == room_id && b.message_id == message_id));
                }
                let refreshed_bookmarks = self.collect_cached_bookmarks();
                if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
                    tm.bookmarks = refreshed_bookmarks;
                }
                let mid = message_id.clone();
                Task::perform(
                    async move {
                        client
                            .toggle_bookmark(room_id, &mid, add)
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    },
                    move |result| AppMsg::MessageBookmarkToggled {
                        room_id,
                        message_id,
                        add,
                        prev_bookmarked,
                        prev_bookmarks,
                        result,
                    },
                )
            }
            UiMessage::CreateTaskFromMessage {
                room_id,
                account_id,
                send_time,
                body,
            } => {
                let quoted = formatting::format_task_quote(account_id, send_time, &body);
                let my_id = self.state.my_account_id();
                let mut editor = TaskEditorModalState::new_for_room(
                    room_id,
                    &quoted,
                    (my_id > 0).then_some(my_id),
                );
                editor.body.move_to(text_editor::Cursor {
                    position: byte_offset_to_position(&quoted, quoted.len()),
                    selection: None,
                });
                self.state.active_modal = ActiveModal::TaskEditor(editor);
                Task::batch([
                    self.ensure_room_members_loaded(room_id),
                    operation::focus(task_editor_body_id()),
                ])
            }
            UiMessage::OpenExternalUrl(url) => {
                let lower = url.trim().to_ascii_lowercase();
                if let Some((room_id, msg_id)) = parse_chatwork_target(&url) {
                    if lower.starts_with("#!rid")
                        || lower.contains("chatwork.com")
                        || lower.contains("kcw.kddi")
                    {
                        return match msg_id {
                            Some(mid) if !mid.trim().is_empty() => {
                                self.handle_ui_message(UiMessage::JumpToMessage {
                                    room_id,
                                    message_id: mid,
                                })
                            }
                            _ => self.select_room(room_id, None),
                        };
                    }
                }
                if lower.starts_with("https://")
                    || lower.starts_with("http://")
                    || lower.starts_with("mailto:")
                {
                    let _ = open::that(&url);
                }
                Task::none()
            }
            UiMessage::OpenChatworkLive(room_id) => {
                let safe_host = if crate::auth_helper::is_allowed_chatwork_host(&self.state.host_url)
                {
                    self.state.host_url.as_str()
                } else {
                    crate::app::CHATWORK_URL
                };
                let base = safe_host.trim_end_matches('/');
                let url = format!("{base}/#!rid{room_id}");
                let _ = open::that(&url);
                self.toast("Đã mở Chatwork Live trong trình duyệt mặc định.", ToastKind::Info)
            }
            UiMessage::OpenQuickLeaveMiniApp => {
                let url = self.state.config.quick_leave_url.clone();
                let icon = self.state.config.icon_variant().as_str().to_string();
                match crate::mini_app_helper::spawn_mini_app(
                    &url,
                    Some(ATTENDANCE_MINI_APP_TITLE),
                    Some(&icon),
                ) {
                    Ok(()) => Task::none(),
                    Err(err) => self.toast(err, ToastKind::Error),
                }
            }
            UiMessage::OpenInlineFilePreview { room_id, file_id } => {
                let file_item = self
                    .state
                    .files_for_room(room_id)
                    .iter()
                    .find(|f| f.file_id == file_id)
                    .cloned()
                    .unwrap_or_else(|| FileItem {
                        file_id,
                        room_id,
                        filename: format!("file_{file_id}"),
                        download_url: self
                            .client
                            .as_ref()
                            .map(|c| api_files::build_download_url(c.base_url(), file_id)),
                        ..Default::default()
                    });
                let open_task = self.handle_ui_message(UiMessage::OpenFileManager(room_id));
                let preview_task =
                    self.handle_ui_message(UiMessage::FileManagerSelectPreview(file_item));
                Task::batch([open_task, preview_task])
            }
            UiMessage::DownloadFile {
                room_id,
                file_id,
                filename,
            } => {
                let existing = self
                    .state
                    .files_for_room(room_id)
                    .iter()
                    .find(|f| f.file_id == file_id)
                    .cloned()
                    .unwrap_or_else(|| FileItem {
                        file_id,
                        room_id,
                        filename: filename.clone(),
                        download_url: self
                            .client
                            .as_ref()
                            .map(|c| api_files::build_download_url(c.base_url(), file_id)),
                        ..Default::default()
                    });
                let suggested = self
                    .download_manager
                    .destination(&PathBuf::from(crate::downloads::sanitize_filename(&existing.filename)))
                    .unwrap_or_else(|_| {
                        crate::downloads::default_download_dir(
                            self.state.config.download_dir.as_deref(),
                        )
                        .join(crate::downloads::sanitize_filename(&existing.filename))
                    });
                let hwnd = self.window_hwnd;
                Task::perform(
                    async move {
                        let chosen = tokio::task::spawn_blocking(move || {
                            SaveDialog::from_hwnd(hwnd).choose(&suggested).ok().flatten()
                        })
                        .await
                        .ok()
                        .flatten();
                        (existing, chosen)
                    },
                    |(file, path)| AppMsg::DownloadSavePathChosen { file, path },
                )
            }

            // --- Composer, Formatting Toolbar, Mentions & Attachments ---
            #[cfg(target_os = "macos")]
            UiMessage::MacImeReplacement(replacement) => {
                let result = match &mut self.state.active_modal {
                    ActiveModal::TaskEditor(task) => replacement
                        .prepare(macos_input::Editor::Task, &mut task.body)
                        .map(UiMessage::TaskEditorBodyAction),
                    ActiveModal::None => self.state.active_room_id.and_then(|room_id| {
                        replacement
                            .prepare(
                                macos_input::Editor::Composer(room_id),
                                &mut self.state.composer.content,
                            )
                            .map(UiMessage::ComposerAction)
                    }),
                    _ => None,
                };
                result.map_or_else(Task::none, |action| self.handle_ui_message(action))
            }
            UiMessage::ComposerAction(action) => {
                let is_edit = action.is_edit();
                self.state.composer.content.perform(action);
                if is_edit {
                    let current_text = self.state.composer.content.text();
                    if self.state.composer.editing_message.is_none() {
                        if let Some(rid) = self.state.active_room_id {
                            if current_text.is_empty() {
                                self.state.composer.drafts_by_room.remove(&rid);
                            } else {
                                self.state
                                    .composer
                                    .drafts_by_room
                                    .insert(rid, current_text.clone());
                            }
                            self.persist_draft_async(rid, current_text.clone());
                        }
                    }
                    if let Some(proj) = formatting::extract_pr_project_name(&current_text) {
                        if proj != self.state.config.pr_project_name {
                            self.state.config.pr_project_name = proj;
                            self.state.config.save();
                        }
                    }
                }
                self.refresh_mention_candidates();
                let is_mention_open = self.state.composer.mention_query.is_some();
                let mut tasks: Vec<Task<AppMsg>> = Vec::new();
                if is_mention_open {
                    if let Some(rid) = self.state.active_room_id {
                        let members = self.state.members_for_room(rid);
                        let needs_members = members.is_empty()
                            || members.iter().any(|m| {
                                m.name.trim().is_empty() || m.name.starts_with("User #")
                            });
                        if needs_members {
                            if !self.members_fetch_inflight.contains(&rid)
                                && !self.members_fetched.contains(&rid)
                            {
                                tasks.push(self.ensure_room_members_loaded(rid));
                            }
                            let missing_ids = self.collect_missing_account_ids_for_room(rid, &[]);
                            if !missing_ids.is_empty() {
                                tasks.push(self.fetch_missing_accounts(missing_ids));
                            }
                        }
                    }
                }
                if tasks.is_empty() {
                    Task::none()
                } else {
                    Task::batch(tasks)
                }
            }
            UiMessage::ComposerSubmit => self.submit_composer(),
            UiMessage::ComposerMessageSent { room_id, result } => {
                self.state.composer.sending = false;
                match result {
                    Ok(maybe_msg) => {
                        self.state.composer.content = text_editor::Content::new();
                        self.state.composer.editing_message = None;
                        self.state.composer.expanded = false;
                        self.state.composer.pending_attachments.clear();
                        self.state.composer.mention_query = None;
                        self.state.composer.mention_candidates.clear();
                        self.state.composer.drafts_by_room.remove(&room_id);
                        self.persist_draft_async(room_id, String::new());

                        let mut sent_ts = Local::now().timestamp();
                        let mut sent_preview = String::new();
                        if let Some(mut msg) = maybe_msg {
                            if msg.send_time > 0 {
                                sent_ts = msg.send_time;
                            }
                            let lang = resolved_ui_lang_code(&self.state);
                            sent_preview =
                                resolve_plain_text_for_notification(&self.state, &msg.body, lang);
                            let list = self.state.messages_by_room.entry(room_id).or_default();
                            if let Some(ex) =
                                list.iter_mut().find(|m| m.message_id == msg.message_id)
                            {
                                if msg.reactions.is_empty() && !ex.reactions.is_empty() {
                                    msg.reactions = std::mem::take(&mut ex.reactions);
                                }
                                *ex = msg;
                            } else {
                                list.push(msg);
                            }
                            self.persist_room_messages_async(room_id);
                            self.sync_mcp_snapshot();
                        }
                        if let Some(room) =
                            self.state.rooms.iter_mut().find(|r| r.room_id == room_id)
                        {
                            room.last_update_time = room.last_update_time.max(sent_ts);
                            if !sent_preview.trim().is_empty() {
                                room.last_message_preview = sent_preview;
                            }
                        }
                        if self.state.active_room_id == Some(room_id) {
                            self.state.unread_divider_message_id = None;
                        }
                        self.pending_unread_counts.remove(&room_id);
                        self.state.timeline_scrolled_up = false;
                        snap_timeline_to_latest(&self.state.timeline_scroll_id)
                    }
                    Err(err) => self.toast(format!("Gửi tin nhắn thất bại: {err}"), ToastKind::Error),
                }
            }
            UiMessage::ToggleSendOnEnter(enabled) => {
                self.state.config.send_on_enter = enabled;
                self.state.config.save();
                Task::none()
            }
            UiMessage::ToggleComposerExpanded => {
                if self.state.active_room().is_none_or(|r| r.is_readonly()) {
                    self.state.composer.expanded = false;
                    return Task::none();
                }
                self.state.composer.expanded = !self.state.composer.expanded;
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::SetComposerExpanded(expanded) => {
                if expanded && self.state.active_room().is_none_or(|r| r.is_readonly()) {
                    self.state.composer.expanded = false;
                    return Task::none();
                }
                self.state.composer.expanded = expanded;
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::ToggleEmojiPicker => {
                self.state.composer.show_emoji_picker = !self.state.composer.show_emoji_picker;
                if self.state.composer.show_emoji_picker {
                    self.state.composer.emoji_picker_recents =
                        self.state.config.recent_emojis.clone();
                    self.state.composer.show_to_picker = false;
                    self.state.composer_plugins_open = false;
                    return Task::batch([
                        self.fetch_all_official_animated_emoticons(),
                        operation::focus(self.state.composer.editor_id.clone()),
                    ]);
                }
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::InsertEmoticon(code) => {
                self.state.config.push_recent_emoji(&code);
                self.state.config.save();
                self.insert_into_composer(&code);
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::ToggleToPicker => {
                self.state.composer.show_to_picker = !self.state.composer.show_to_picker;
                if self.state.composer.show_to_picker {
                    self.state.composer.show_emoji_picker = false;
                    self.state.composer_plugins_open = false;
                }
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::InsertToMention { account_id, name } => {
                self.state.composer.show_to_picker = false;
                let snippet = match account_id {
                    None => "[toall]\n".to_string(),
                    Some(aid) => format!("[To:{aid}]{name}\n"),
                };
                self.insert_into_composer(&snippet);
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::MentionSelectNext => {
                let len = self.state.composer.mention_candidates.len();
                if len > 0 {
                    self.state.composer.mention_selected_index =
                        (self.state.composer.mention_selected_index + 1) % len;
                }
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::MentionSelectPrev => {
                let len = self.state.composer.mention_candidates.len();
                if len > 0 {
                    self.state.composer.mention_selected_index =
                        if self.state.composer.mention_selected_index == 0 {
                            len - 1
                        } else {
                            self.state.composer.mention_selected_index - 1
                        };
                }
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::MentionConfirm(idx) => {
                let candidate = self.state.composer.mention_candidates.get(idx).cloned();
                let query = self.state.composer.mention_query.clone();
                if let (Some(cand), Some(q)) = (candidate, query) {
                    let text_val = self.state.composer.content.text();
                    let (new_text, new_cursor_byte) =
                        mention::apply_mention(&text_val, &q, &cand);
                    self.replace_composer_text_and_cursor(&new_text, new_cursor_byte);
                }
                self.state.composer.mention_query = None;
                self.state.composer.mention_candidates.clear();
                self.state.composer.mention_selected_index = 0;
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::MentionDismiss => {
                self.state.composer.mention_query = None;
                self.state.composer.mention_candidates.clear();
                self.state.composer.mention_selected_index = 0;
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::ApplyToolbarTool(tool) => self.apply_composer_toolbar_tool(tool),
            UiMessage::PickFilesToAttach => {
                let generation = self.state.composer_room_generation;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(|| {
                            crate::save_dialog::pick_open_files("THK-Chat — Chọn file đính kèm", &[])
                        })
                        .await
                        .unwrap_or_default()
                    },
                    move |paths| AppMsg::FilesPickedForAttach(generation, paths),
                )
            }
            UiMessage::PasteClipboardImage => {
                if self.state.active_room().is_none_or(|room| room.is_readonly()) {
                    return Task::none();
                }
                let generation = self.state.composer_room_generation;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(read_clipboard_image_to_temp)
                            .await
                            .unwrap_or_else(|e| Err(format!("Clipboard task lỗi: {e}")))
                    },
                    move |result| AppMsg::ClipboardImageSaved(generation, result),
                )
            }
            UiMessage::FilesDropped(paths) => {
                for path in paths {
                    self.push_pending_attachment(path);
                }
                Task::none()
            }
            UiMessage::RemovePendingAttachment(idx) => {
                if idx < self.state.composer.pending_attachments.len() {
                    self.state.composer.pending_attachments.remove(idx);
                }
                Task::none()
            }
            UiMessage::InsertTextIntoComposer(snippet) => {
                self.insert_into_composer(&snippet);
                operation::focus(self.state.composer.editor_id.clone())
            }

            // --- Right Panel (Room Info) ---
            UiMessage::ToggleRoomDescriptionExpanded => {
                self.state.room_info.description_expanded =
                    !self.state.room_info.description_expanded;
                Task::none()
            }
            UiMessage::StartEditRoomDescription => {
                let desc = self
                    .state
                    .active_room()
                    .map(|r| r.description.clone())
                    .unwrap_or_default();
                self.state.room_info.description_editor = text_editor::Content::with_text(&desc);
                self.state.room_info.editing_description = true;
                Task::none()
            }
            UiMessage::CancelEditRoomDescription => {
                self.state.room_info.editing_description = false;
                self.state.room_info.saving_description = false;
                Task::none()
            }
            UiMessage::RoomDescriptionAction(action) => {
                self.state.room_info.description_editor.perform(action);
                Task::none()
            }
            UiMessage::RoomDescriptionFormat(tool) => {
                if tool == ToolbarButtonKind::Preview {
                    let body = self.state.room_info.description_editor.text();
                    self.state.active_modal = ActiveModal::MessagePreview(MessagePreviewState {
                        body,
                        show_raw: false,
                        target: PreviewTarget::RoomDescription,
                    });
                    return Task::none();
                }
                apply_format_to_editor(&mut self.state.room_info.description_editor, tool);
                Task::none()
            }
            UiMessage::SaveRoomDescription => {
                let Some(room_id) = self.state.active_room_id else {
                    return Task::none();
                };
                let desc = self.state.room_info.description_editor.text();
                let Some(client) = self.client.clone() else {
                    return self.toast("Chưa đăng nhập.", ToastKind::Warning);
                };
                self.state.room_info.saving_description = true;
                Task::perform(
                    async move {
                        client
                            .update_room_description(room_id, &desc)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    move |result| {
                        AppMsg::Ui(UiMessage::RoomDescriptionSaved { room_id, result })
                    },
                )
            }
            UiMessage::RoomDescriptionSaved { room_id, result } => {
                self.state.room_info.saving_description = false;
                match result {
                    Ok(saved) => {
                        if let Some(room) =
                            self.state.rooms.iter_mut().find(|r| r.room_id == room_id)
                        {
                            room.description = saved;
                        }
                        self.state.room_info.editing_description = false;
                        self.toast("Đã lưu mô tả phòng.", ToastKind::Success)
                    }
                    Err(err) => {
                        self.toast(format!("Lưu mô tả thất bại: {err}"), ToastKind::Error)
                    }
                }
            }
            UiMessage::SetRoomTaskFilter(filter) => {
                self.state.room_info.task_filter = filter;
                self.state.room_info.tasks_visible_limit = 20;
                Task::none()
            }
            UiMessage::ShowMoreRoomTasks => {
                self.state.room_info.tasks_visible_limit =
                    self.state.room_info.tasks_visible_limit.saturating_add(20);
                Task::none()
            }
            UiMessage::RefreshRoomTasks(room_id) => {
                let Some(client) = self.client.clone() else {
                    self.state.room_info.tasks_loading = false;
                    return Task::none();
                };
                if self.state.active_room_id == Some(room_id) {
                    self.state.room_info.tasks_loading = true;
                }
                Task::perform(
                    async move { client.get_room_tasks(room_id).await },
                    move |result| AppMsg::RoomTasksRaw { room_id, result },
                )
            }
            UiMessage::FocusRoomTasks => {
                apply_focus_room_tasks_state(&mut self.state);
                self.state.config.save();
                if let Some(rid) = self.state.active_room_id {
                    if !self.state.room_info.tasks_loading {
                        return self.handle_ui_message(UiMessage::RefreshRoomTasks(rid));
                    }
                }
                Task::none()
            }
            UiMessage::ToggleRoomSection { section } => {
                match section {
                    RoomInfoSection::Tasks => {
                        self.state.room_info.tasks_section_open =
                            !self.state.room_info.tasks_section_open;
                    }
                    RoomInfoSection::Files => {
                        self.state.room_info.files_section_open =
                            !self.state.room_info.files_section_open;
                    }
                    RoomInfoSection::Members => {
                        self.state.room_info.members_section_open =
                            !self.state.room_info.members_section_open;
                    }
                }
                Task::none()
            }
            UiMessage::RoomMemberSearchChanged(q) => {
                self.state.room_info.member_search = q;
                Task::none()
            }
            UiMessage::OpenDirectChatWith(account_id) => {
                self.state.active_modal = ActiveModal::None;
                if let Some(room) = self.state.rooms.iter().find(|r| {
                    r.room_type == RoomType::Direct && r.direct_partner_id == Some(account_id)
                }) {
                    let rid = room.room_id;
                    self.state.sidebar_tab = SidebarTab::User;
                    return self.select_room(rid, None);
                }
                if let Some(rid) = self
                    .state
                    .contacts
                    .iter()
                    .find(|c| c.account_id == account_id)
                    .and_then(|c| c.room_id)
                {
                    self.state.sidebar_tab = SidebarTab::User;
                    return self.select_room(rid, None);
                }
                if account_id > 0 && account_id != self.state.my_account_id() {
                    if let Some(client) = self.client.clone() {
                        return Task::perform(
                            async move {
                                client
                                    .start_direct_chat(account_id)
                                    .await
                                    .map_err(|e| e.to_string())
                            },
                            move |result| AppMsg::DirectChatStarted { account_id, result },
                        );
                    }
                }
                self.toast("Chưa có phòng chat trực tiếp với người dùng này.", ToastKind::Info)
            }
            UiMessage::ToggleTaskDone {
                room_id,
                task_id,
                done,
            } => {
                let new_status = if done {
                    TaskStatus::Done
                } else {
                    TaskStatus::Open
                };
                let my_id = self.state.my_account_id();
                let prev_match = self
                    .state
                    .tasks_by_room
                    .get(&room_id)
                    .and_then(|list| list.iter().find(|t| t.task_id == task_id))
                    .map(|t| (t.status, t.assignee_account_id))
                    .or_else(|| {
                        if let ActiveModal::TasksAndBookmarks(ref tm) = self.state.active_modal {
                            tm.my_tasks
                                .iter()
                                .find(|t| t.task_id == task_id)
                                .map(|t| (t.status, t.assignee_account_id))
                        } else {
                            None
                        }
                    });
                if let Some((prev_status, assignee_id)) = prev_match {
                    if prev_status != new_status && (my_id == 0 || assignee_id == my_id) {
                        adjust_authoritative_my_tasks_count(
                            &mut self.state,
                            if done { -1 } else { 1 },
                        );
                    }
                }
                if let Some(list) = self.state.tasks_by_room.get_mut(&room_id) {
                    if let Some(t) = list.iter_mut().find(|t| t.task_id == task_id) {
                        t.status = new_status;
                    }
                }
                recompute_room_task_counts(&mut self.state, room_id);
                self.sync_os_badges();
                if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
                    if let Some(t) = tm.my_tasks.iter_mut().find(|t| t.task_id == task_id) {
                        t.status = new_status;
                    }
                }
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                let api_status = if done {
                    ApiTaskStatus::Done
                } else {
                    ApiTaskStatus::Open
                };
                Task::perform(
                    async move {
                        client
                            .update_task_status(room_id, task_id, api_status)
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    },
                    |result| {
                        AppMsg::Ui(UiMessage::ApiActionCompleted {
                            ok_toast: None,
                            result,
                        })
                    },
                )
            }
            UiMessage::DeleteTask { room_id, task_id } => {
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                let my_id = self.state.my_account_id();
                let prev_authoritative_my_tasks_count = self.state.authoritative_my_tasks_count;
                let prev_room_tasks = self
                    .state
                    .tasks_by_room
                    .get(&room_id)
                    .cloned()
                    .unwrap_or_default();
                let deleted_was_my_open = prev_room_tasks
                    .iter()
                    .find(|t| t.task_id == task_id)
                    .or_else(|| {
                        if let ActiveModal::TasksAndBookmarks(ref tm) = self.state.active_modal {
                            tm.my_tasks.iter().find(|t| t.task_id == task_id)
                        } else {
                            None
                        }
                    })
                    .is_some_and(|t| {
                        t.status == TaskStatus::Open
                            && (my_id == 0 || t.assignee_account_id == my_id)
                    });
                if let Some(list) = self.state.tasks_by_room.get_mut(&room_id) {
                    list.retain(|t| t.task_id != task_id);
                }
                if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
                    tm.my_tasks.retain(|t| t.task_id != task_id);
                }
                if deleted_was_my_open {
                    adjust_authoritative_my_tasks_count(&mut self.state, -1);
                }
                recompute_room_task_counts(&mut self.state, room_id);
                self.sync_os_badges();
                Task::perform(
                    async move {
                        client
                            .delete_task(room_id, task_id)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    move |result| AppMsg::TaskDeleted {
                        room_id,
                        prev_room_tasks,
                        prev_authoritative_my_tasks_count,
                        result,
                    },
                )
            }
            UiMessage::OpenCreateTaskModal(room_id) => {
                let my_id = self.state.my_account_id();
                self.state.active_modal = ActiveModal::TaskEditor(
                    TaskEditorModalState::new_for_room(room_id, "", (my_id > 0).then_some(my_id)),
                );
                self.ensure_room_members_loaded(room_id)
            }
            UiMessage::OpenEditTaskModal { room_id, task_id } => {
                let maybe_task = self
                    .state
                    .tasks_by_room
                    .get(&room_id)
                    .and_then(|list| list.iter().find(|t| t.task_id == task_id))
                    .cloned()
                    .or_else(|| {
                        if let ActiveModal::TasksAndBookmarks(ref tm) = self.state.active_modal {
                            tm.my_tasks.iter().find(|t| t.task_id == task_id).cloned()
                        } else {
                            None
                        }
                    });
                let Some(task) = maybe_task else {
                    return self.toast("Không tìm thấy thông tin Task để sửa.", ToastKind::Warning);
                };
                let target_room_id = if task.room_id > 0 {
                    task.room_id
                } else {
                    room_id
                };
                self.state.active_modal =
                    ActiveModal::TaskEditor(TaskEditorModalState::new_for_edit(&task));
                self.ensure_room_members_loaded(target_room_id)
            }
            UiMessage::OpenCreateTaskForDate { room_id, date_ymd } => {
                let target_room_id = if room_id > 0 {
                    room_id
                } else {
                    self.state
                        .active_room_id
                        .or_else(|| self.state.rooms.first().map(|r| r.room_id))
                        .unwrap_or(0)
                };
                if target_room_id == 0 {
                    return self.toast("Vui lòng chọn một phòng chat để tạo Task.", ToastKind::Warning);
                }
                let my_id = self.state.my_account_id();
                self.state.active_modal = ActiveModal::TaskEditor(
                    TaskEditorModalState::new_for_room_with_date(
                        target_room_id,
                        &date_ymd,
                        (my_id > 0).then_some(my_id),
                    ),
                );
                self.ensure_room_members_loaded(target_room_id)
            }
            UiMessage::ToggleTaskAssigneeList(task_id) => {
                if !self.state.room_info.expanded_task_group_ids.remove(&task_id) {
                    self.state.room_info.expanded_task_group_ids.insert(task_id);
                }
                Task::none()
            }

            // --- AI Chat Assistant ---
            UiMessage::ToggleRoomAiSection => {
                self.state.room_info.ai_section_open = !self.state.room_info.ai_section_open;
                Task::none()
            }
            UiMessage::AiToggleDraftBox => {
                self.state.room_info.ai_show_draft_box = !self.state.room_info.ai_show_draft_box;
                Task::none()
            }
            UiMessage::AiDraftPromptChanged(prompt) => {
                self.state.room_info.ai_draft_prompt = prompt;
                Task::none()
            }
            UiMessage::AiDraftToneChanged(tone) => {
                self.state.room_info.ai_draft_tone = tone;
                Task::none()
            }
            UiMessage::AiSummarizeActiveRoom => {
                if !self.state.config.ai.enabled {
                    return self.toast("Trợ lý AI đang tắt trong Cài đặt.", ToastKind::Warning);
                }
                let Some(room) = self.state.active_room().cloned() else {
                    return self.toast("Vui lòng chọn một phòng chat để tóm tắt.", ToastKind::Warning);
                };
                if !self.state.ai_has_credentials() {
                    let msg = self.ai_missing_credentials_message();
                    self.state.ai.error = Some(msg.clone());
                    return self.toast(msg, ToastKind::Warning);
                }
                let max_ctx = self.state.config.ai.max_context_messages.clamp(5, 80);
                let context = self.build_ai_context_messages(room.room_id, max_ctx);
                if context.is_empty() {
                    return self.toast("Phòng này chưa có tin nhắn nào để tóm tắt.", ToastKind::Info);
                }
                let req = AiRequest {
                    config: self.state.config.ai.clone(),
                    api_key: self.active_ai_api_key(),
                    action: AiActionKind::SummarizeRoom,
                    user_prompt: String::new(),
                    tone_hint: String::new(),
                    room_name: room.name.clone(),
                    room_context: context,
                    reply_target: None,
                    target_language: None,
                    app_language_code: resolved_ui_lang_code(&self.state).to_string(),
                };
                self.spawn_ai_task(
                    room.room_id,
                    room.name,
                    "Tóm tắt phòng chat".to_string(),
                    "Đang tóm tắt cuộc hội thoại...".to_string(),
                    false,
                    None,
                    req,
                )
            }
            UiMessage::AiRunDraftMessage => {
                if !self.state.config.ai.enabled {
                    return self.toast("Trợ lý AI đang tắt trong Cài đặt.", ToastKind::Warning);
                }
                let Some(room) = self.state.active_room().cloned() else {
                    return self.toast("Vui lòng chọn một phòng chat trước.", ToastKind::Warning);
                };
                let prompt = self.state.room_info.ai_draft_prompt.trim().to_string();
                if prompt.is_empty() {
                    self.state.ai.error = Some("Vui lòng nhập yêu cầu soạn tin nhắn.".into());
                    return Task::none();
                }
                if !self.state.ai_has_credentials() {
                    let msg = self.ai_missing_credentials_message();
                    self.state.ai.error = Some(msg.clone());
                    return self.toast(msg, ToastKind::Warning);
                }
                let tone = self.state.room_info.ai_draft_tone;
                let max_ctx = self.state.config.ai.max_context_messages.clamp(5, 25);
                let context = self.build_ai_context_messages(room.room_id, max_ctx);
                let req = AiRequest {
                    config: self.state.config.ai.clone(),
                    api_key: self.active_ai_api_key(),
                    action: AiActionKind::DraftMessage,
                    user_prompt: prompt,
                    tone_hint: tone.prompt_hint().to_string(),
                    room_name: room.name.clone(),
                    room_context: context,
                    reply_target: None,
                    target_language: None,
                    app_language_code: resolved_ui_lang_code(&self.state).to_string(),
                };
                self.spawn_ai_task(
                    room.room_id,
                    room.name,
                    format!("Soạn tin ({})", tone.label(resolved_ui_language(&self.state))),
                    "Đang soạn bản nháp tin nhắn...".to_string(),
                    true,
                    None,
                    req,
                )
            }
            UiMessage::AiDraftReplyToMessage {
                room_id,
                message_id,
            } => {
                if !self.state.config.ai.enabled {
                    return self.toast("Trợ lý AI đang tắt trong Cài đặt.", ToastKind::Warning);
                }
                self.state.config.show_right_panel = true;
                self.state.room_info.ai_section_open = true;
                if !self.state.ai_has_credentials() {
                    let msg = self.ai_missing_credentials_message();
                    self.state.ai.error = Some(msg.clone());
                    return self.toast(msg, ToastKind::Warning);
                }
                let Some(target_msg) = self
                    .state
                    .messages_by_room
                    .get(&room_id)
                    .and_then(|list| list.iter().find(|m| m.message_id == message_id))
                    .cloned()
                else {
                    return self.toast("Không tìm thấy tin nhắn để soạn phản hồi.", ToastKind::Warning);
                };
                let room_name = self
                    .state
                    .rooms
                    .iter()
                    .find(|r| r.room_id == room_id)
                    .map(|r| r.name.clone())
                    .unwrap_or_else(|| format!("Room #{room_id}"));
                let tone = self.state.room_info.ai_draft_tone;
                let max_ctx = self.state.config.ai.max_context_messages.clamp(5, 20);
                let context = self.build_ai_context_messages(room_id, max_ctx);
                let reply_target = self.chat_message_to_ai_context(&target_msg);
                let reply_prefix = if target_msg.account_id > 0 && !target_msg.message_id.is_empty()
                {
                    Some(formatting::format_reply_tag(
                        target_msg.account_id,
                        room_id,
                        &target_msg.message_id,
                        &target_msg.sender_name,
                    ))
                } else {
                    None
                };
                let req = AiRequest {
                    config: self.state.config.ai.clone(),
                    api_key: self.active_ai_api_key(),
                    action: AiActionKind::DraftReply,
                    user_prompt: String::new(),
                    tone_hint: tone.prompt_hint().to_string(),
                    room_name: room_name.clone(),
                    room_context: context,
                    reply_target: Some(reply_target),
                    target_language: None,
                    app_language_code: resolved_ui_lang_code(&self.state).to_string(),
                };
                self.spawn_ai_task(
                    room_id,
                    room_name,
                    format!("Phản hồi {}", target_msg.sender_name),
                    "Đang soạn phản hồi AI...".to_string(),
                    true,
                    reply_prefix,
                    req,
                )
            }
            UiMessage::AiImproveComposerDraft => {
                if !self.state.config.ai.enabled {
                    return self.toast("Trợ lý AI đang tắt trong Cài đặt.", ToastKind::Warning);
                }
                self.state.config.show_right_panel = true;
                self.state.room_info.ai_section_open = true;
                let draft = self.state.composer.content.text();
                if draft.trim().is_empty() {
                    self.state.room_info.ai_show_draft_box = true;
                    return self.toast(
                        "Nhập nội dung vào ô chat để AI cải thiện, hoặc dùng hộp Soạn tin AI bên phải.",
                        ToastKind::Info,
                    );
                }
                if !self.state.ai_has_credentials() {
                    let msg = self.ai_missing_credentials_message();
                    self.state.ai.error = Some(msg.clone());
                    return self.toast(msg, ToastKind::Warning);
                }
                let (room_id, room_name) = self
                    .state
                    .active_room()
                    .map(|r| (r.room_id, r.name.clone()))
                    .unwrap_or((0, String::new()));
                let context = if room_id > 0 {
                    self.build_ai_context_messages(room_id, 15)
                } else {
                    Vec::new()
                };
                let tone = self.state.room_info.ai_draft_tone;
                let req = AiRequest {
                    config: self.state.config.ai.clone(),
                    api_key: self.active_ai_api_key(),
                    action: AiActionKind::ImproveDraft,
                    user_prompt: draft,
                    tone_hint: tone.prompt_hint().to_string(),
                    room_name: room_name.clone(),
                    room_context: context,
                    reply_target: None,
                    target_language: None,
                    app_language_code: resolved_ui_lang_code(&self.state).to_string(),
                };
                self.spawn_ai_task(
                    room_id,
                    room_name,
                    "Cải thiện bản nháp".to_string(),
                    "Đang tối ưu nội dung tin nhắn...".to_string(),
                    true,
                    None,
                    req,
                )
            }
            UiMessage::AiTranslateComposerDraft(target_lang) => {
                if !self.state.config.ai.enabled {
                    return self.toast("Trợ lý AI đang tắt trong Cài đặt.", ToastKind::Warning);
                }
                self.state.config.show_right_panel = true;
                self.state.room_info.ai_section_open = true;
                let draft = self.state.composer.content.text();
                if draft.trim().is_empty() {
                    return self.toast("Ô soạn tin đang trống.", ToastKind::Warning);
                }
                if !self.state.ai_has_credentials() {
                    let msg = self.ai_missing_credentials_message();
                    self.state.ai.error = Some(msg.clone());
                    return self.toast(msg, ToastKind::Warning);
                }
                let (room_id, room_name) = self
                    .state
                    .active_room()
                    .map(|r| (r.room_id, r.name.clone()))
                    .unwrap_or((0, String::new()));
                let req = AiRequest {
                    config: self.state.config.ai.clone(),
                    api_key: self.active_ai_api_key(),
                    action: AiActionKind::TranslateDraft,
                    user_prompt: draft,
                    tone_hint: String::new(),
                    room_name: room_name.clone(),
                    room_context: Vec::new(),
                    reply_target: None,
                    target_language: Some(target_lang.clone()),
                    app_language_code: resolved_ui_lang_code(&self.state).to_string(),
                };
                self.spawn_ai_task(
                    room_id,
                    room_name,
                    format!("Dịch AI ({target_lang})"),
                    "Đang dịch bản nháp bằng AI...".to_string(),
                    true,
                    None,
                    req,
                )
            }
            UiMessage::AiInsertResultToComposer(text_val) => {
                let clean = text_val.trim();
                if clean.is_empty() {
                    return Task::none();
                }
                if self.state.composer.content.text().trim().is_empty() {
                    self.replace_composer_text_and_cursor(clean, clean.len());
                } else {
                    self.insert_into_composer(clean);
                }
                Task::batch([
                    operation::focus(self.state.composer.editor_id.clone()),
                    self.toast("Đã chèn nội dung AI vào ô soạn tin.", ToastKind::Success),
                ])
            }
            UiMessage::AiCopyResult(text_val) => Task::batch([
                iced::clipboard::write(text_val),
                self.toast("Đã sao chép kết quả AI vào clipboard.", ToastKind::Success),
            ]),
            UiMessage::AiSelectRecentResult(id) => {
                if let Some(entry) = self
                    .state
                    .ai
                    .recent_results
                    .iter()
                    .find(|e| e.id == id)
                    .cloned()
                {
                    self.state.ai.latest_result = Some(entry);
                    self.state.ai.error = None;
                }
                Task::none()
            }
            UiMessage::AiDeleteRecentResult(id) => {
                delete_ai_recent_result_state(&mut self.state, id);
                Task::none()
            }
            UiMessage::AiClearRecentResults => {
                clear_ai_recent_results_state(&mut self.state);
                self.toast("Đã xóa lịch sử kết quả AI.", ToastKind::Info)
            }
            UiMessage::AiToggleRecentResults => {
                self.state.room_info.ai_show_recent = !self.state.room_info.ai_show_recent;
                Task::none()
            }
            UiMessage::AiClearResult => {
                self.state.ai.latest_result = None;
                self.state.ai.error = None;
                Task::none()
            }

            // --- Scheduled Messages ---
            UiMessage::OpenScheduleMessageModal => {
                let Some(room) = self.state.active_room().cloned() else {
                    return self.toast("Vui lòng chọn một phòng chat trước.", ToastKind::Warning);
                };
                if room.is_readonly() {
                    return self.toast("Phòng này ở chế độ chỉ đọc.", ToastKind::Warning);
                }
                let default_ts = scheduled::preset_in_minutes(30);
                let (date_str, time_str) = scheduled::format_local_date_time(default_ts);
                let draft = self.state.composer.content.text();
                self.state.active_modal = ActiveModal::ScheduleMessage(ScheduleMessageModalState {
                    editing_id: None,
                    room_id: room.room_id,
                    room_name: room.name,
                    body: text_editor::Content::with_text(&draft),
                    date_str,
                    time_str,
                    error: None,
                });
                Task::none()
            }
            UiMessage::OpenEditScheduledMessage(id) => {
                let Some(item) = self
                    .state
                    .scheduled_messages
                    .iter()
                    .find(|m| m.id == id)
                    .cloned()
                else {
                    return self.toast("Không tìm thấy tin nhắn hẹn giờ.", ToastKind::Warning);
                };
                let (date_str, time_str) = scheduled::format_local_date_time(item.scheduled_at);
                self.state.active_modal = ActiveModal::ScheduleMessage(ScheduleMessageModalState {
                    editing_id: Some(item.id),
                    room_id: item.room_id,
                    room_name: item.room_name,
                    body: text_editor::Content::with_text(&item.body),
                    date_str,
                    time_str,
                    error: None,
                });
                Task::none()
            }
            UiMessage::OpenScheduledListModal => {
                self.state.show_header_profile_menu = false;
                self.state.active_modal = ActiveModal::ScheduledList(ScheduledListModalState {
                    filter_current_room_only: false,
                });
                Task::none()
            }
            UiMessage::ScheduleModalBodyAction(action) => {
                if let ActiveModal::ScheduleMessage(ref mut sm) = self.state.active_modal {
                    sm.body.perform(action);
                    sm.error = None;
                }
                Task::none()
            }
            UiMessage::ScheduleModalDateChanged(date_str) => {
                if let ActiveModal::ScheduleMessage(ref mut sm) = self.state.active_modal {
                    sm.date_str = date_str;
                    sm.error = None;
                }
                Task::none()
            }
            UiMessage::ScheduleModalTimeChanged(time_str) => {
                if let ActiveModal::ScheduleMessage(ref mut sm) = self.state.active_modal {
                    sm.time_str = time_str;
                    sm.error = None;
                }
                Task::none()
            }
            UiMessage::ScheduleModalApplyPreset(ts) => {
                if let ActiveModal::ScheduleMessage(ref mut sm) = self.state.active_modal {
                    let (date_str, time_str) = scheduled::format_local_date_time(ts);
                    sm.date_str = date_str;
                    sm.time_str = time_str;
                    sm.error = None;
                }
                Task::none()
            }
            UiMessage::ScheduleModalSubmit => {
                let ActiveModal::ScheduleMessage(ref mut sm) = self.state.active_modal else {
                    return Task::none();
                };
                let body = sm.body.text();
                if body.trim().is_empty() {
                    sm.error = Some("Vui lòng nhập nội dung tin nhắn cần hẹn giờ.".into());
                    return Task::none();
                }
                let scheduled_at = match scheduled::parse_local_date_time(&sm.date_str, &sm.time_str)
                {
                    Ok(ts) => ts,
                    Err(err) => {
                        sm.error = Some(err);
                        return Task::none();
                    }
                };
                let now_ts = Local::now().timestamp();
                if scheduled_at <= now_ts + 10 {
                    sm.error = Some("Thời gian hẹn giờ phải ở tương lai.".into());
                    return Task::none();
                }
                let editing_id = sm.editing_id.clone();
                let room_id = sm.room_id;
                let room_name = sm.room_name.clone();
                if let Some(edit_id) = editing_id {
                    if let Some(existing) = self
                        .state
                        .scheduled_messages
                        .iter_mut()
                        .find(|m| m.id == edit_id)
                    {
                        existing.body = body;
                        existing.scheduled_at = scheduled_at;
                        existing.status = ScheduledMessageStatus::Pending;
                    }
                    let _ = scheduled::save_scheduled_messages(&self.state.scheduled_messages);
                    self.state.active_modal = ActiveModal::None;
                    return self.toast(
                        format!(
                            "Đã cập nhật tin nhắn hẹn giờ lúc {}.",
                            scheduled::format_scheduled_display(scheduled_at)
                        ),
                        ToastKind::Success,
                    );
                }
                let entry = ScheduledMessage {
                    id: scheduled::new_scheduled_id(),
                    room_id,
                    room_name,
                    body: body.clone(),
                    scheduled_at,
                    created_at: now_ts,
                    status: ScheduledMessageStatus::Pending,
                };
                self.state.scheduled_messages.push(entry);
                let _ = scheduled::save_scheduled_messages(&self.state.scheduled_messages);
                if self.state.active_room_id == Some(room_id)
                    && self.state.composer.editing_message.is_none()
                    && self.state.composer.content.text().trim() == body.trim()
                {
                    self.state.composer.content = text_editor::Content::new();
                    self.sync_active_draft();
                }
                self.state.active_modal = ActiveModal::None;
                self.toast(
                    format!(
                        "Đã hẹn giờ gửi lúc {}.",
                        scheduled::format_scheduled_display(scheduled_at)
                    ),
                    ToastKind::Success,
                )
            }
            UiMessage::ScheduledListFilterToggled(only_current) => {
                if let ActiveModal::ScheduledList(ref mut sl) = self.state.active_modal {
                    sl.filter_current_room_only = only_current;
                }
                Task::none()
            }
            UiMessage::ScheduledSendNow(id) => {
                if self.client.is_none() {
                    return self.toast("Chưa đăng nhập.", ToastKind::Warning);
                }
                let maybe_item = self
                    .state
                    .scheduled_messages
                    .iter_mut()
                    .find(|m| m.id == id && m.status != ScheduledMessageStatus::Sending)
                    .map(|m| {
                        m.status = ScheduledMessageStatus::Sending;
                        m.clone()
                    });
                let Some(item) = maybe_item else {
                    return Task::none();
                };
                self.dispatch_scheduled_item(item)
            }
            UiMessage::ScheduledCancel(id) => {
                let before = self.state.scheduled_messages.len();
                self.state.scheduled_messages.retain(|m| m.id != id);
                if self.state.scheduled_messages.len() != before {
                    let _ = scheduled::save_scheduled_messages(&self.state.scheduled_messages);
                    return self.toast("Đã hủy tin nhắn hẹn giờ.", ToastKind::Info);
                }
                Task::none()
            }
            UiMessage::OpenRoomSettingsModal(room_id) => {
                let Some(room) = self.state.rooms.iter().find(|r| r.room_id == room_id).cloned()
                else {
                    return Task::none();
                };
                let loaded_members = self.state.members_for_room(room_id);
                let needs_member_fetch = loaded_members.is_empty();
                let member_roles = seed_room_settings_member_roles(loaded_members, &room);
                let should_prefetch_invite =
                    room.room_type == RoomType::Group && room.role == RoomRole::Admin;
                self.state.active_modal = ActiveModal::RoomSettings(RoomSettingsModalState {
                    mode: RoomSettingsMode::EditRoom(room_id),
                    active_tab: RoomSettingsTab::General,
                    name: room.name,
                    description_editor: text_editor::Content::with_text(&room.description),
                    member_roles,
                    member_search: String::new(),
                    invite_enabled: room.invite_enabled,
                    invite_url: room.invite_url.unwrap_or_default(),
                    invite_need_acceptance: room.invite_need_acceptance,
                    confirm_leave_or_delete: false,
                    saving: false,
                    error: None,
                });
                let mut tasks: Vec<Task<AppMsg>> = Vec::new();
                if needs_member_fetch {
                    tasks.push(self.ensure_room_members_loaded(room_id));
                }
                if should_prefetch_invite {
                    if let Some(client) = self.client.clone() {
                        tasks.push(Task::perform(
                            async move { client.get_invite_link(room_id).await },
                            move |result| AppMsg::InviteLinkLoaded {
                                room_id,
                                silent: true,
                                result,
                            },
                        ));
                    }
                }
                if tasks.is_empty() {
                    Task::none()
                } else {
                    Task::batch(tasks)
                }
            }

            // --- Translation (Inline, Selection Popover & Full-Page) ---
            UiMessage::TranslateMessageInline { message_id, text } => {
                let plain = bbcode::to_plain_text(&text);
                if plain.trim().is_empty() {
                    return Task::none();
                }
                self.state.message_translations.insert(
                    message_id.clone(),
                    InlineTranslation {
                        loading: true,
                        ..Default::default()
                    },
                );
                let translator = self.translator.clone();
                translator.invalidate(&plain, "vi");
                Task::perform(
                    async move {
                        translator
                            .translate_to_vi(&plain, false)
                            .await
                            .map(|r| (r.detected_lang, r.translated))
                            .map_err(|e| {
                                e.provider_errors()
                                    .iter()
                                    .map(|pe| ProviderErrorDetail {
                                        provider: pe.provider_name.clone(),
                                        message: pe.message.clone(),
                                    })
                                    .collect::<Vec<_>>()
                            })
                    },
                    move |result| {
                        AppMsg::Ui(UiMessage::TranslationCompleted {
                            message_id: Some(message_id),
                            result,
                        })
                    },
                )
            }
            UiMessage::OpenTranslatePopover {
                text,
                target_room_id,
            } => {
                let plain = bbcode::to_plain_text(&text);
                self.state.active_modal = ActiveModal::TranslatePopover(TranslatePopoverState {
                    source_text: plain.clone(),
                    source_lang: None,
                    translated_text: None,
                    loading: true,
                    provider_errors: Vec::new(),
                    target_room_id: target_room_id.or(self.state.active_room_id),
                });
                let translator = self.translator.clone();
                Task::perform(
                    async move {
                        translator
                            .translate_to_vi(&plain, false)
                            .await
                            .map(|r| (r.detected_lang, r.translated))
                            .map_err(|e| {
                                e.provider_errors()
                                    .iter()
                                    .map(|pe| ProviderErrorDetail {
                                        provider: pe.provider_name.clone(),
                                        message: pe.message.clone(),
                                    })
                                    .collect::<Vec<_>>()
                            })
                    },
                    |result| {
                        AppMsg::Ui(UiMessage::TranslationCompleted {
                            message_id: None,
                            result,
                        })
                    },
                )
            }
            UiMessage::RetryTranslatePopover => {
                let ActiveModal::TranslatePopover(ref mut pop) = self.state.active_modal else {
                    return Task::none();
                };
                let text = pop.source_text.clone();
                pop.loading = true;
                pop.provider_errors.clear();
                let translator = self.translator.clone();
                translator.invalidate(&text, "vi");
                Task::perform(
                    async move {
                        translator
                            .translate_to_vi(&text, false)
                            .await
                            .map(|r| (r.detected_lang, r.translated))
                            .map_err(|e| {
                                e.provider_errors()
                                    .iter()
                                    .map(|pe| ProviderErrorDetail {
                                        provider: pe.provider_name.clone(),
                                        message: pe.message.clone(),
                                    })
                                    .collect::<Vec<_>>()
                            })
                    },
                    |result| {
                        AppMsg::Ui(UiMessage::TranslationCompleted {
                            message_id: None,
                            result,
                        })
                    },
                )
            }
            UiMessage::QuoteTranslationToChat(translated) => {
                self.state.active_modal = ActiveModal::None;
                let quote = formatting::format_translation_quote(&translated);
                self.insert_into_composer(&quote);
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::TranslationCompleted { message_id, result } => {
                match message_id {
                    Some(mid) => match result {
                        Ok((lang, translated)) => {
                            self.state.message_translations.insert(
                                mid,
                                InlineTranslation {
                                    source_lang: lang,
                                    translated_text: translated,
                                    loading: false,
                                    error: None,
                                    provider_errors: Vec::new(),
                                },
                            );
                        }
                        Err(errs) => {
                            self.state.message_translations.insert(
                                mid,
                                InlineTranslation {
                                    source_lang: String::new(),
                                    translated_text: String::new(),
                                    loading: false,
                                    error: Some("Tất cả API dịch đều thất bại.".into()),
                                    provider_errors: errs,
                                },
                            );
                        }
                    },
                    None => {
                        if let ActiveModal::TranslatePopover(ref mut pop) = self.state.active_modal
                        {
                            pop.loading = false;
                            match result {
                                Ok((lang, translated)) => {
                                    pop.source_lang = Some(lang);
                                    pop.translated_text = Some(translated);
                                    pop.provider_errors.clear();
                                }
                                Err(errs) => {
                                    pop.translated_text = None;
                                    pop.provider_errors = errs;
                                }
                            }
                        }
                    }
                }
                Task::none()
            }
            UiMessage::ToggleFullPageTranslate => {
                if self.state.full_page_translate.active {
                    return self.handle_ui_message(UiMessage::StopFullPageTranslate);
                }
                self.full_page_translate_gen = self.full_page_translate_gen.saturating_add(1);
                self.state.full_page_translate = state::FullPageTranslateState {
                    active: true,
                    hide_original: false,
                    in_progress: 0,
                    translated_count: 0,
                    skipped_vi_count: 0,
                    error_count: 0,
                };
                let msgs = self.state.active_messages().to_vec();
                self.spawn_full_page_translate_for(&msgs)
            }
            UiMessage::ToggleFullPageHideOriginal => {
                self.state.full_page_translate.hide_original =
                    !self.state.full_page_translate.hide_original;
                Task::none()
            }
            UiMessage::StopFullPageTranslate => {
                self.full_page_translate_gen = self.full_page_translate_gen.saturating_add(1);
                self.state.full_page_translate = state::FullPageTranslateState::default();
                self.state.message_translations.clear();
                Task::none()
            }

            // --- Modal: Global Search ---
            UiMessage::GlobalSearchQueryChanged(q) => {
                if let ActiveModal::GlobalSearch(ref mut gs) = self.state.active_modal {
                    gs.query = q;
                }
                Task::none()
            }
            UiMessage::GlobalSearchRoomFilterChanged(rid) => {
                let mut should_submit = false;
                if let ActiveModal::GlobalSearch(ref mut gs) = self.state.active_modal {
                    gs.room_filter_id = rid;
                    should_submit = !gs.query.trim().is_empty();
                }
                if should_submit {
                    self.handle_ui_message(UiMessage::GlobalSearchSubmit)
                } else {
                    Task::none()
                }
            }
            UiMessage::OpenChatworkAiSearch => {
                if let ActiveModal::GlobalSearch(search) = &mut self.state.active_modal {
                    search.chatwork_ai.get_or_insert_with(|| state::ChatworkAiSearch {
                        question: search.query.clone(),
                        status: state::ChatworkAiStatus::Idle,
                    });
                }
                operation::focus(self.state.global_search_input_id.clone())
            }
            UiMessage::CloseChatworkAiSearch => {
                if let ActiveModal::GlobalSearch(search) = &mut self.state.active_modal {
                    search.chatwork_ai = None;
                }
                operation::focus(self.state.global_search_input_id.clone())
            }
            UiMessage::ChatworkAiQuestionChanged(question) => {
                let ActiveModal::GlobalSearch(search) = &mut self.state.active_modal else {
                    return Task::none();
                };
                if let Some(ai) = search.chatwork_ai.as_mut().filter(|ai| {
                    !matches!(ai.status, state::ChatworkAiStatus::Loading { .. })
                }) {
                    ai.question = question;
                }
                Task::none()
            }
            UiMessage::SubmitChatworkAiSearch => {
                let ActiveModal::GlobalSearch(search) = &mut self.state.active_modal else {
                    return Task::none();
                };
                let Some(ai) = &mut search.chatwork_ai else {
                    return Task::none();
                };
                let question = ai.question.trim().to_owned();
                if question.is_empty() || matches!(ai.status, state::ChatworkAiStatus::Loading { .. }) {
                    return Task::none();
                }
                let Some(client) = self.client.clone() else {
                    ai.status = state::ChatworkAiStatus::Failed("Chưa đăng nhập Chatwork.".into());
                    return Task::none();
                };
                let request_id = iced::widget::Id::unique();
                let completion_id = request_id.clone();
                let (task, handle) = Task::perform(
                    async move { client.search_with_chatwork_ai(&question).await },
                    move |result| AppMsg::ChatworkAiSearchCompleted {
                        request_id: completion_id.clone(),
                        result,
                    },
                )
                .abortable();
                ai.status = state::ChatworkAiStatus::Loading {
                    request_id,
                    _task: handle.abort_on_drop(),
                };
                task
            }
            UiMessage::GlobalSearchSubmit => {
                let ActiveModal::GlobalSearch(ref mut gs) = self.state.active_modal else {
                    return Task::none();
                };
                let q = gs.query.trim().to_string();
                if q.is_empty() {
                    return Task::none();
                }
                let room_filter = gs.room_filter_id;
                let sender_filter = gs.sender_filter_id;
                let Some(client) = self.client.clone() else {
                    gs.error = Some("Chưa đăng nhập.".into());
                    return Task::none();
                };
                gs.loading = true;
                gs.error = None;
                Task::perform(
                    async move {
                        client
                            .search_messages(&q, room_filter, sender_filter, 1)
                            .await
                            .map(|r| r.results)
                    },
                    AppMsg::GlobalSearchRaw,
                )
            }
            UiMessage::GlobalSearchCompleted(res) => {
                if let ActiveModal::GlobalSearch(ref mut gs) = self.state.active_modal {
                    gs.loading = false;
                    match res {
                        Ok(hits) => {
                            gs.results = hits;
                            gs.error = None;
                        }
                        Err(err) => gs.error = Some(err),
                    }
                }
                Task::none()
            }

            // --- Modal: THK File Manager & Pure-Rust Previewer ---
            UiMessage::OpenFileManager(room_id) => {
                let room_name = self
                    .state
                    .rooms
                    .iter()
                    .find(|r| r.room_id == room_id)
                    .map(|r| r.name.clone())
                    .unwrap_or_default();
                let cached = self.state.files_for_room(room_id).to_vec();
                self.state.active_modal = ActiveModal::FileManager(FileManagerState {
                    room_id,
                    room_name,
                    files: cached,
                    loading: self.client.is_some(),
                    ..Default::default()
                });
                self.fetch_room_files(room_id)
            }
            UiMessage::FileManagerCategoryChanged(cat) => {
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    fm.category = cat;
                }
                Task::none()
            }
            UiMessage::FileManagerSearchChanged(q) => {
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    fm.search_query = q;
                }
                Task::none()
            }
            UiMessage::FileManagerUploaderChanged(uid) => {
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    fm.uploader_filter = uid;
                }
                Task::none()
            }
            UiMessage::FileManagerMonthChanged(m) => {
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    fm.month_filter = m;
                }
                Task::none()
            }
            UiMessage::FileManagerRefresh => {
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    fm.loading = true;
                    fm.error = None;
                    let rid = fm.room_id;
                    return self.fetch_room_files(rid);
                }
                Task::none()
            }
            UiMessage::FileManagerSelectPreview(file) => {
                let file_id = file.file_id;
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    fm.previewing_file = Some(file.clone());
                    fm.preview_content = Some(FilePreviewContent::Loading);
                }
                let kind = file_preview::detect_preview_kind(&file.filename, &file.mime_type);
                let max_bytes = match kind {
                    PreviewKind::Text => MAX_TEXT_PREVIEW_BYTES,
                    PreviewKind::Docx | PreviewKind::Xlsx | PreviewKind::Pptx => {
                        MAX_OFFICE_PREVIEW_BYTES
                    }
                    PreviewKind::Image | PreviewKind::Pdf | PreviewKind::Video => {
                        MAX_MEDIA_PREVIEW_BYTES
                    }
                    PreviewKind::Unsupported => {
                        return Task::done(AppMsg::Ui(UiMessage::FilePreviewLoaded {
                            file_id,
                            content: FilePreviewContent::ExternalOnly {
                                kind_label: file_preview::file_extension(&file.filename)
                                    .to_uppercase(),
                                note: "Định dạng này chưa hỗ trợ xem trực tiếp. Hãy mở bằng ứng dụng hệ thống hoặc tải xuống.".into(),
                            },
                        }));
                    }
                };
                if matches!(kind, PreviewKind::Pdf | PreviewKind::Video) {
                    let label = if kind == PreviewKind::Pdf { "PDF" } else { "Video" };
                    return Task::done(AppMsg::Ui(UiMessage::FilePreviewLoaded {
                        file_id,
                        content: FilePreviewContent::ExternalOnly {
                            kind_label: label.to_string(),
                            note: "Bấm \"Mở bằng ứng dụng hệ thống\" để xem mượt bằng trình xem mặc định hoặc tải xuống máy.".into(),
                        },
                    }));
                }
                let Some(client) = self.client.clone() else {
                    return Task::done(AppMsg::Ui(UiMessage::FilePreviewLoaded {
                        file_id,
                        content: FilePreviewContent::Error("Chưa đăng nhập.".into()),
                    }));
                };
                let attachment = FileAttachment {
                    file_id: file.file_id,
                    room_id: file.room_id,
                    filename: file.filename.clone(),
                    mime_type: file.mime_type.clone(),
                    filesize: file.filesize,
                    download_url: file.download_url.clone().unwrap_or_default(),
                    ..Default::default()
                };
                let reject_html = !matches!(kind, PreviewKind::Text);
                Task::perform(
                    async move {
                        let bytes = match client
                            .download_attachment_bytes(&attachment, max_bytes, reject_html)
                            .await
                        {
                            Ok(b) => b,
                            Err(err) => return FilePreviewContent::Error(err.to_string()),
                        };
                        let fname = attachment.filename.clone();
                        let mime = attachment.mime_type.clone();
                        tokio::task::spawn_blocking(move || {
                            match file_preview::extract_preview(&fname, &mime, &bytes) {
                                Ok(PreviewData::Image {
                                    bytes,
                                    width,
                                    height,
                                    ..
                                }) => {
                                    let (handle, dec_w, dec_h) =
                                        match decode_image_to_rgba_handle_with_max_dim(
                                            &bytes,
                                            FILE_PREVIEW_MAX_DECODED_DIMENSION,
                                        ) {
                                            Ok((h, w, hh)) => (h, w, hh),
                                            Err(_) => (
                                                iced::widget::image::Handle::from_bytes(bytes),
                                                width.unwrap_or(0),
                                                height.unwrap_or(0),
                                            ),
                                        };
                                    FilePreviewContent::Image {
                                        handle,
                                        width: if dec_w > 0 { dec_w } else { width.unwrap_or(0) },
                                        height: if dec_h > 0 { dec_h } else { height.unwrap_or(0) },
                                        zoom: 1.0,
                                        rotation_deg: 0,
                                    }
                                }
                                Ok(PreviewData::Text {
                                    content,
                                    line_count,
                                    ..
                                }) => FilePreviewContent::Text {
                                    text: content,
                                    line_count,
                                    truncated: false,
                                },
                                Ok(PreviewData::Docx { paragraphs, .. }) => {
                                    FilePreviewContent::Docx { paragraphs }
                                }
                                Ok(PreviewData::Pptx { slides, .. }) => {
                                    FilePreviewContent::Pptx {
                                        slides: slides
                                            .into_iter()
                                            .map(|s| (s.index, s.text))
                                            .collect(),
                                        current_slide: 0,
                                    }
                                }
                                Ok(PreviewData::Xlsx { sheets }) => FilePreviewContent::Xlsx {
                                    sheets: sheets
                                        .into_iter()
                                        .map(|s| XlsxSheetData {
                                            truncated: s.is_truncated(),
                                            name: s.name,
                                            rows: s.rows,
                                        })
                                        .collect(),
                                    active_sheet: 0,
                                },
                                Ok(PreviewData::Pdf { .. }) => FilePreviewContent::ExternalOnly {
                                    kind_label: "PDF".into(),
                                    note: "Mở bằng ứng dụng hệ thống hoặc tải xuống.".into(),
                                },
                                Ok(PreviewData::Video { .. }) => FilePreviewContent::ExternalOnly {
                                    kind_label: "Video".into(),
                                    note: "Mở bằng ứng dụng hệ thống hoặc tải xuống.".into(),
                                },
                                Err(err) => FilePreviewContent::Error(err.to_string()),
                            }
                        })
                        .await
                        .unwrap_or_else(|e| FilePreviewContent::Error(e.to_string()))
                    },
                    move |content| AppMsg::Ui(UiMessage::FilePreviewLoaded { file_id, content }),
                )
            }
            UiMessage::FileManagerBackToList => {
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    fm.previewing_file = None;
                    fm.preview_content = None;
                }
                Task::none()
            }
            UiMessage::FilePreviewLoaded { file_id, content } => {
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    if fm
                        .previewing_file
                        .as_ref()
                        .is_some_and(|f| f.file_id == file_id)
                    {
                        fm.preview_content = Some(content);
                    }
                }
                Task::none()
            }
            UiMessage::FilePreviewZoom(zoom) => {
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    if let Some(FilePreviewContent::Image {
                        zoom: ref mut cur, ..
                    }) = fm.preview_content
                    {
                        *cur = zoom.clamp(0.25, 4.0);
                    }
                }
                Task::none()
            }
            UiMessage::FilePreviewRotate => {
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    if let Some(FilePreviewContent::Image {
                        rotation_deg: ref mut deg,
                        ..
                    }) = fm.preview_content
                    {
                        *deg = (*deg + 90) % 360;
                    }
                }
                Task::none()
            }
            UiMessage::FilePreviewPptxSlide(idx) => {
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    if let Some(FilePreviewContent::Pptx {
                        slides,
                        current_slide,
                    }) = &mut fm.preview_content
                    {
                        if !slides.is_empty() {
                            *current_slide = idx.min(slides.len() - 1);
                        }
                    }
                }
                Task::none()
            }
            UiMessage::FilePreviewXlsxSheet(idx) => {
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    if let Some(FilePreviewContent::Xlsx {
                        sheets,
                        active_sheet,
                    }) = &mut fm.preview_content
                    {
                        if !sheets.is_empty() {
                            *active_sheet = idx.min(sheets.len() - 1);
                        }
                    }
                }
                Task::none()
            }
            UiMessage::FileOpenInSystem(file) => {
                if !is_safe_system_open_extension(&file.filename) {
                    return self.toast(
                        "Vì lý do bảo mật, không mở trực tiếp định dạng file này. Vui lòng dùng Lưu xuống (Save As).",
                        ToastKind::Warning,
                    );
                }
                let Some(client) = self.client.clone() else {
                    return self.toast("Chưa đăng nhập.", ToastKind::Warning);
                };
                let url = file
                    .download_url
                    .clone()
                    .filter(|u| !u.is_empty())
                    .unwrap_or_else(|| api_files::build_download_url(client.base_url(), file.file_id));
                let dest = match crate::downloads::temp_preview_path(&file.filename) {
                    Ok(p) => p,
                    Err(e) => return self.toast(format!("Không thể tạo file tạm: {e}"), ToastKind::Error),
                };
                Task::perform(
                    async move {
                        client
                            .stream_download_to_path(&url, &dest, |_, _| {})
                            .await
                            .map(|_| dest)
                            .map_err(|e| format!("Không thể tải file tạm: {e}"))
                    },
                    AppMsg::OpenTempFileFinished,
                )
            }
            UiMessage::FileDownloadProgress { file_id, progress } => {
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    if fm.downloading_file_id == Some(file_id) {
                        fm.download_progress = progress.clamp(0.0, 1.0);
                    }
                }
                Task::none()
            }
            UiMessage::FileDownloadFinished { file_id, result } => {
                if let ActiveModal::FileManager(ref mut fm) = self.state.active_modal {
                    if fm.downloading_file_id == Some(file_id) {
                        fm.downloading_file_id = None;
                        fm.download_progress = 0.0;
                    }
                }
                match result {
                    Ok(path) => {
                        self.toast(format!("Đã lưu file: {}", path.display()), ToastKind::Success)
                    }
                    Err(err) => self.toast(format!("Tải file thất bại: {err}"), ToastKind::Error),
                }
            }

            // --- Modal: Folder Editor ---
            UiMessage::FolderEditorNameChanged(n) => {
                if let ActiveModal::FolderEditor(ref mut fe) = self.state.active_modal {
                    fe.name = n;
                }
                Task::none()
            }
            UiMessage::FolderEditorParentChanged(p) => {
                if let ActiveModal::FolderEditor(ref mut fe) = self.state.active_modal {
                    fe.parent_id = p;
                }
                Task::none()
            }
            UiMessage::FolderEditorPositionChanged(pos) => {
                if let ActiveModal::FolderEditor(ref mut fe) = self.state.active_modal {
                    fe.position = pos.max(1);
                }
                Task::none()
            }
            UiMessage::FolderEditorFilterChanged(f) => {
                if let ActiveModal::FolderEditor(ref mut fe) = self.state.active_modal {
                    fe.picker_filter = f;
                }
                Task::none()
            }
            UiMessage::FolderEditorSearchChanged(q) => {
                if let ActiveModal::FolderEditor(ref mut fe) = self.state.active_modal {
                    fe.picker_search = q;
                }
                Task::none()
            }
            UiMessage::FolderEditorToggleRoom(rid) => {
                if let ActiveModal::FolderEditor(ref mut fe) = self.state.active_modal {
                    if !fe.selected_room_ids.remove(&rid) {
                        fe.selected_room_ids.insert(rid);
                    }
                }
                Task::none()
            }
            UiMessage::FolderEditorSelectFiltered => {
                let matching: Vec<u64> =
                    if let ActiveModal::FolderEditor(ref fe) = self.state.active_modal {
                        let q = mention::normalize_search(&fe.picker_search);
                        self.state
                            .rooms
                            .iter()
                            .filter(|r| match fe.picker_filter {
                                FolderRoomPickerFilter::All => true,
                                FolderRoomPickerFilter::Groups => r.room_type == RoomType::Group,
                                FolderRoomPickerFilter::People => r.room_type == RoomType::Direct,
                                FolderRoomPickerFilter::MyChat => r.room_type == RoomType::My,
                            })
                            .filter(|r| {
                                q.is_empty() || mention::normalize_search(&r.name).contains(&q)
                            })
                            .map(|r| r.room_id)
                            .collect()
                    } else {
                        Vec::new()
                    };
                if let ActiveModal::FolderEditor(ref mut fe) = self.state.active_modal {
                    for rid in matching {
                        fe.selected_room_ids.insert(rid);
                    }
                }
                Task::none()
            }
            UiMessage::FolderEditorClearSelection => {
                if let ActiveModal::FolderEditor(ref mut fe) = self.state.active_modal {
                    fe.selected_room_ids.clear();
                }
                Task::none()
            }
            UiMessage::FolderEditorReloadRooms => self.fetch_init_load(),
            UiMessage::FolderEditorSave => self.save_folder_editor(),
            UiMessage::FolderEditorDelete(folder_id) => {
                let Some(client) = self.client.clone() else {
                    return self.toast("Chưa đăng nhập.", ToastKind::Warning);
                };
                if let ActiveModal::FolderEditor(ref mut fe) = self.state.active_modal {
                    fe.saving = true;
                }
                let fid = folder_id.clone();
                Task::perform(
                    async move { client.delete_category(&fid).await },
                    move |res| AppMsg::CategoryMutationDone {
                        new_category: None,
                        deleted_id: Some(folder_id),
                        parent_id: String::new(),
                        position: None,
                        result: res.map(|_| "Đã xóa thư mục.".to_string()),
                    },
                )
            }
            UiMessage::FolderSaved(_) => Task::none(),

            // --- Modal: Message Preview ---
            UiMessage::OpenMessagePreview(target) => {
                let body = match target {
                    PreviewTarget::Composer => self.state.composer.content.text(),
                    PreviewTarget::RoomDescription => {
                        self.state.room_info.description_editor.text()
                    }
                    PreviewTarget::RoomSettingsDescription => {
                        if let ActiveModal::RoomSettings(ref rs) = self.state.active_modal {
                            rs.description_editor.text()
                        } else {
                            String::new()
                        }
                    }
                };
                self.state.active_modal = ActiveModal::MessagePreview(MessagePreviewState {
                    body,
                    show_raw: false,
                    target,
                });
                Task::none()
            }
            UiMessage::MessagePreviewToggleRaw => {
                if let ActiveModal::MessagePreview(ref mut mp) = self.state.active_modal {
                    mp.show_raw = !mp.show_raw;
                }
                Task::none()
            }
            UiMessage::MessagePreviewSendNow => {
                let target = if let ActiveModal::MessagePreview(ref mp) = self.state.active_modal {
                    Some(mp.target)
                } else {
                    None
                };
                self.state.active_modal = ActiveModal::None;
                match target {
                    Some(PreviewTarget::Composer) => self.submit_composer(),
                    Some(PreviewTarget::RoomDescription) => {
                        self.handle_ui_message(UiMessage::SaveRoomDescription)
                    }
                    _ => Task::none(),
                }
            }

            // --- Modal: Global Tasks & Bookmarks ---
            UiMessage::TasksGlobalTabChanged(tab) => {
                let mut should_refetch = false;
                if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
                    tm.active_tab = tab;
                    let tab_empty = match tab {
                        state::TasksGlobalTab::Bookmarks => tm.bookmarks.is_empty(),
                        _ => tm.my_tasks.is_empty(),
                    };
                    if tab_empty && !tm.loading && tm.error.is_some() && self.client.is_some() {
                        tm.loading = true;
                        tm.error = None;
                        should_refetch = true;
                    }
                }
                if should_refetch {
                    self.fetch_tasks_and_bookmarks()
                } else {
                    Task::none()
                }
            }
            UiMessage::TasksGlobalViewModeChanged(mode) => {
                if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
                    tm.view_mode = mode;
                }
                Task::none()
            }
            UiMessage::TasksCalendarPrevMonth => {
                if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
                    let (y, m) = step_calendar_month(tm.calendar_year, tm.calendar_month, -1);
                    tm.calendar_year = y;
                    tm.calendar_month = m;
                }
                Task::none()
            }
            UiMessage::TasksCalendarNextMonth => {
                if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
                    let (y, m) = step_calendar_month(tm.calendar_year, tm.calendar_month, 1);
                    tm.calendar_year = y;
                    tm.calendar_month = m;
                }
                Task::none()
            }
            UiMessage::TasksCalendarToday => {
                if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
                    let today = Local::now().date_naive();
                    tm.calendar_year = today.year();
                    tm.calendar_month = today.month();
                    tm.calendar_selected_day = Some((today.year(), today.month(), today.day()));
                }
                Task::none()
            }
            UiMessage::TasksCalendarSelectDay(y, m, d) => {
                if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
                    tm.calendar_year = y;
                    tm.calendar_month = m;
                    tm.calendar_selected_day = Some((y, m, d));
                }
                Task::none()
            }
            UiMessage::TasksCalendarToggleUndated => {
                if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
                    tm.show_undated_in_calendar = !tm.show_undated_in_calendar;
                }
                Task::none()
            }
            UiMessage::TasksGlobalSearchChanged(q) => {
                if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
                    tm.search_query = q;
                }
                Task::none()
            }
            UiMessage::TasksGlobalLoaded { tasks, bookmarks } => {
                let mut errors: Vec<String> = Vec::new();
                let mut account_ids: Vec<u64> = Vec::new();
                let mut avatar_urls: Vec<String> = Vec::new();

                match tasks {
                    Ok(list) => {
                        let my_id = self.state.my_account_id();
                        let open_assigned_count = count_authoritative_open_my_tasks(&list, my_id);
                        self.state.authoritative_my_tasks_count = Some(open_assigned_count);
                        for t in &list {
                            if t.assignee_account_id > 0 {
                                account_ids.push(t.assignee_account_id);
                                if !t.assignee_avatar_url.is_empty() {
                                    avatar_urls.push(t.assignee_avatar_url.clone());
                                }
                            }
                            if t.assigned_by_account_id > 0 {
                                account_ids.push(t.assigned_by_account_id);
                            }
                            for gm in &t.group_assignments {
                                if gm.account_id > 0 {
                                    account_ids.push(gm.account_id);
                                    if !gm.avatar_url.is_empty() {
                                        avatar_urls.push(gm.avatar_url.clone());
                                    }
                                }
                            }
                        }
                        self.merge_tasks_into_room_cache(&list);
                        self.state.recompute_badge_counts();
                        self.sync_os_badges();
                    }
                    Err(e) => {
                        warn!("get_my_tasks failed: {e}");
                        errors.push(format!("Task: {e}"));
                    }
                }

                match bookmarks {
                    Ok(bms) => {
                        self.state.bookmarks = bms;
                    }
                    Err(e) => {
                        warn!("get_bookmarks failed: {e}");
                        errors.push(format!("Bookmark: {e}"));
                    }
                }

                let merged_tasks = self.collect_cached_my_tasks();
                let merged_bookmarks = self.collect_cached_bookmarks();
                self.state.bookmarks = merged_bookmarks.clone();

                if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
                    tm.loading = false;
                    tm.my_tasks = merged_tasks;
                    tm.bookmarks = merged_bookmarks;
                    tm.error = if errors.is_empty() {
                        None
                    } else {
                        Some(errors.join(" | "))
                    };
                }
                self.sync_mcp_snapshot();
                let mut tasks_out: Vec<Task<AppMsg>> = Vec::new();
                if !account_ids.is_empty() {
                    tasks_out.push(self.fetch_missing_accounts(account_ids));
                }
                if !avatar_urls.is_empty() {
                    tasks_out.push(self.fetch_media_urls(avatar_urls));
                }
                if !tasks_out.is_empty() {
                    return Task::batch(tasks_out);
                }
                Task::none()
            }

            // --- Modal: Task Editor ---
            UiMessage::TaskEditorBodyAction(action) => {
                if let ActiveModal::TaskEditor(ref mut te) = self.state.active_modal {
                    te.body.perform(action);
                }
                Task::none()
            }
            UiMessage::TaskEditorAssigneeSearchChanged(q) => {
                if let ActiveModal::TaskEditor(ref mut te) = self.state.active_modal {
                    te.assignee_search = q;
                }
                Task::none()
            }
            UiMessage::TaskEditorToggleAssignee(aid) => {
                if let ActiveModal::TaskEditor(ref mut te) = self.state.active_modal {
                    if !te.assignee_ids.remove(&aid) {
                        te.assignee_ids.insert(aid);
                    }
                }
                Task::none()
            }
            UiMessage::TaskEditorLimitDateChanged(d) => {
                if let ActiveModal::TaskEditor(ref mut te) = self.state.active_modal {
                    te.limit_date = d;
                    if !te.limit_date.trim().is_empty() && te.limit_type == TaskLimitType::None {
                        te.limit_type = TaskLimitType::Date;
                    }
                }
                Task::none()
            }
            UiMessage::TaskEditorLimitTimeChanged(t) => {
                if let ActiveModal::TaskEditor(ref mut te) = self.state.active_modal {
                    te.limit_time_hm = t;
                    if !te.limit_time_hm.trim().is_empty() {
                        te.limit_type = TaskLimitType::Time;
                    }
                }
                Task::none()
            }
            UiMessage::TaskEditorLimitTypeChanged(lt) => {
                if let ActiveModal::TaskEditor(ref mut te) = self.state.active_modal {
                    te.limit_type = lt;
                }
                Task::none()
            }
            UiMessage::TaskEditorSubmit => {
                let ActiveModal::TaskEditor(ref mut te) = self.state.active_modal else {
                    return Task::none();
                };
                let body = formatting::task_body_to_chatwork(&te.body.text());
                if body.trim().is_empty() {
                    te.error = Some("Vui lòng nhập nội dung Task.".into());
                    return Task::none();
                }
                if te.assignee_ids.is_empty() {
                    te.error = Some("Vui lòng chọn ít nhất một người thực hiện.".into());
                    return Task::none();
                }
                let room_id = te.room_id;
                let edited_task_id = te.task_id;
                let assignees: Vec<u64> = te.assignee_ids.iter().copied().collect();
                let limit_time = parse_task_limit_unix(&te.limit_date, &te.limit_time_hm, te.limit_type);
                let api_limit_type = match te.limit_type {
                    TaskLimitType::None => ApiTaskLimitType::None,
                    TaskLimitType::Date => ApiTaskLimitType::Date,
                    TaskLimitType::Time => ApiTaskLimitType::Time,
                };
                let Some(client) = self.client.clone() else {
                    te.error = Some("Chưa đăng nhập.".into());
                    return Task::none();
                };
                te.saving = true;
                te.error = None;
                Task::perform(
                    async move {
                        if let Some(tid) = edited_task_id {
                            client
                                .update_task(room_id, tid, &body, &assignees, limit_time, api_limit_type)
                                .await
                        } else {
                            client
                                .create_task(room_id, &body, &assignees, limit_time, api_limit_type)
                                .await
                        }
                    },
                    move |result| AppMsg::TaskCreatedRaw {
                        room_id,
                        edited_task_id,
                        result,
                    },
                )
            }
            UiMessage::TaskEditorSaved(_) => Task::none(),

            // --- Modal: Contacts ---
            UiMessage::ContactsTabChanged(tab) => {
                if let ActiveModal::Contacts(ref mut cm) = self.state.active_modal {
                    cm.active_tab = tab;
                }
                Task::none()
            }
            UiMessage::ContactsSearchChanged(q) => {
                if let ActiveModal::Contacts(ref mut cm) = self.state.active_modal {
                    cm.search_query = q;
                }
                Task::none()
            }
            UiMessage::ContactsUserSearchQueryChanged(q) => {
                if let ActiveModal::Contacts(ref mut cm) = self.state.active_modal {
                    cm.user_search_query = q;
                }
                Task::none()
            }
            UiMessage::ContactsUserSearchSubmit => {
                let ActiveModal::Contacts(ref mut cm) = self.state.active_modal else {
                    return Task::none();
                };
                let q = cm.user_search_query.trim().to_string();
                if q.is_empty() {
                    return Task::none();
                }
                let Some(client) = self.client.clone() else {
                    cm.error = Some("Chưa đăng nhập.".into());
                    return Task::none();
                };
                cm.loading = true;
                cm.error = None;
                Task::perform(
                    async move { client.search_users(&q).await },
                    AppMsg::UserSearchRaw,
                )
            }
            UiMessage::ContactsUserSearchCompleted(res) => {
                if let ActiveModal::Contacts(ref mut cm) = self.state.active_modal {
                    cm.loading = false;
                    match res {
                        Ok(list) => {
                            cm.user_search_results = list;
                            cm.error = None;
                        }
                        Err(e) => cm.error = Some(e),
                    }
                }
                Task::none()
            }
            UiMessage::ContactsRequestMessageChanged(m) => {
                if let ActiveModal::Contacts(ref mut cm) = self.state.active_modal {
                    cm.request_message = m;
                }
                Task::none()
            }
            UiMessage::ContactsSendRequest(account_id) => {
                let message = if let ActiveModal::Contacts(ref cm) = self.state.active_modal {
                    cm.request_message.clone()
                } else {
                    String::new()
                };
                let Some(client) = self.client.clone() else {
                    return self.toast("Chưa đăng nhập.", ToastKind::Warning);
                };
                Task::perform(
                    async move {
                        client
                            .send_contact_request(account_id, &message)
                            .await
                            .map(|_| "Đã gửi lời mời kết bạn.".to_string())
                            .map_err(|e| e.to_string())
                    },
                    |res| AppMsg::Ui(UiMessage::ContactsActionCompleted(res)),
                )
            }
            UiMessage::ContactsApproveRequest(req_id) => {
                let target_aid =
                    resolve_contact_request_account_id(&self.state.incoming_requests, req_id);
                self.state
                    .incoming_requests
                    .retain(|r| r.request_id != req_id && r.account_id != target_aid);
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        client
                            .approve_contact_request(target_aid)
                            .await
                            .map(|_| "Đã chấp nhận lời mời kết bạn.".to_string())
                            .map_err(|e| e.to_string())
                    },
                    |res| AppMsg::Ui(UiMessage::ContactsActionCompleted(res)),
                )
            }
            UiMessage::ContactsRejectRequest(req_id) => {
                let target_aid =
                    resolve_contact_request_account_id(&self.state.incoming_requests, req_id);
                self.state
                    .incoming_requests
                    .retain(|r| r.request_id != req_id && r.account_id != target_aid);
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        client
                            .reject_contact_request(target_aid)
                            .await
                            .map(|_| "Đã từ chối lời mời kết bạn.".to_string())
                            .map_err(|e| e.to_string())
                    },
                    |res| AppMsg::Ui(UiMessage::ContactsActionCompleted(res)),
                )
            }
            UiMessage::ContactsActionCompleted(res) => match res {
                Ok(msg) => {
                    let t1 = self.toast(msg, ToastKind::Success);
                    if let Some(client) = self.client.clone() {
                        let t2 = Task::perform(
                            async move {
                                tokio::join!(client.get_contacts(), client.get_contact_requests())
                            },
                            |(contacts, requests)| AppMsg::ContactsRefreshed { contacts, requests },
                        );
                        return Task::batch([t1, t2]);
                    }
                    t1
                }
                Err(err) => self.toast(err, ToastKind::Error),
            },

            // --- Modal: Room Settings / Create Group ---
            UiMessage::RoomSettingsTabChanged(tab) => {
                if let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal {
                    rs.active_tab = tab;
                    rs.error = None;
                }
                Task::none()
            }
            UiMessage::RoomSettingsNameChanged(n) => {
                if let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal {
                    rs.name = n;
                }
                Task::none()
            }
            UiMessage::RoomSettingsDescAction(action) => {
                if let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal {
                    rs.description_editor.perform(action);
                }
                Task::none()
            }
            UiMessage::RoomSettingsDescFormat(tool) => {
                if tool == ToolbarButtonKind::Preview {
                    return self.handle_ui_message(UiMessage::OpenMessagePreview(
                        PreviewTarget::RoomSettingsDescription,
                    ));
                }
                if let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal {
                    apply_format_to_editor(&mut rs.description_editor, tool);
                }
                Task::none()
            }
            UiMessage::RoomSettingsMemberSearchChanged(q) => {
                if let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal {
                    rs.member_search = q;
                }
                Task::none()
            }
            UiMessage::RoomSettingsToggleMember(aid) => {
                if let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal {
                    if rs.member_roles.contains_key(&aid) {
                        rs.member_roles.remove(&aid);
                    } else {
                        rs.member_roles.insert(aid, RoomRole::Member);
                    }
                }
                Task::none()
            }
            UiMessage::RoomSettingsSetMemberRole(aid, role) => {
                if let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal {
                    rs.member_roles.insert(aid, role);
                }
                Task::none()
            }
            UiMessage::RoomSettingsToggleInviteEnabled(enabled) => {
                let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal else {
                    return Task::none();
                };
                let RoomSettingsMode::EditRoom(room_id) = rs.mode else {
                    return Task::none();
                };
                let need_acceptance = rs.invite_need_acceptance;
                rs.invite_enabled = enabled;
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                rs.saving = true;
                rs.error = None;
                Task::perform(
                    async move {
                        if enabled {
                            client
                                .create_invite_link(room_id, need_acceptance, None, None)
                                .await
                        } else {
                            client.delete_invite_link(room_id).await.map(|_| {
                                InviteLinkInfo {
                                    enabled: false,
                                    ..Default::default()
                                }
                            })
                        }
                    },
                    move |result| AppMsg::InviteLinkLoaded {
                        room_id,
                        silent: false,
                        result,
                    },
                )
            }
            UiMessage::RoomSettingsToggleInviteNeedAcceptance(need) => {
                let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal else {
                    return Task::none();
                };
                rs.invite_need_acceptance = need;
                let RoomSettingsMode::EditRoom(room_id) = rs.mode else {
                    return Task::none();
                };
                if !rs.invite_enabled {
                    return Task::none();
                }
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                rs.saving = true;
                rs.error = None;
                Task::perform(
                    async move {
                        client
                            .update_invite_link(room_id, need, None, None)
                            .await
                    },
                    move |result| AppMsg::InviteLinkLoaded {
                        room_id,
                        silent: false,
                        result,
                    },
                )
            }
            UiMessage::RoomSettingsCopyInviteLink => {
                if let ActiveModal::RoomSettings(ref rs) = self.state.active_modal {
                    if !rs.invite_url.is_empty() {
                        let c = iced::clipboard::write(rs.invite_url.clone());
                        let t = self.toast("Đã sao chép link mời nhóm.", ToastKind::Success);
                        return Task::batch([c, t]);
                    }
                }
                Task::none()
            }
            UiMessage::RoomSettingsSave => self.save_room_settings(),
            UiMessage::RoomSettingsRequestLeaveOrDelete => {
                if let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal {
                    rs.confirm_leave_or_delete = true;
                }
                Task::none()
            }
            UiMessage::RoomSettingsConfirmLeaveOrDelete => {
                let room_id = match &self.state.active_modal {
                    ActiveModal::RoomSettings(rs) => match rs.mode {
                        RoomSettingsMode::EditRoom(rid) => rid,
                        RoomSettingsMode::CreateGroup => return Task::none(),
                    },
                    _ => return Task::none(),
                };
                let is_admin = self
                    .state
                    .rooms
                    .iter()
                    .find(|r| r.room_id == room_id)
                    .is_some_and(|r| r.role == RoomRole::Admin);
                let action = if is_admin && self.state.members_for_room(room_id).len() <= 1 {
                    LeaveOrDeleteAction::Delete
                } else {
                    LeaveOrDeleteAction::Leave
                };
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                if let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal {
                    rs.saving = true;
                }
                Task::perform(
                    async move { client.leave_or_delete_room(room_id, action).await },
                    move |result| AppMsg::RoomLeftOrDeleted { room_id, result },
                )
            }
            UiMessage::RoomSettingsCompleted(_) => Task::none(),

            // --- Modal: THK Settings ---
            UiMessage::SettingsApiOperationToggled(operation) => {
                if let ActiveModal::Settings(ref mut settings) = self.state.active_modal {
                    settings.expanded_api_operation =
                        (settings.expanded_api_operation.as_deref() != Some(operation.as_str()))
                            .then_some(operation);
                }
                Task::none()
            }
            UiMessage::CopyOpenApiSpec => {
                let specification = crate::api::openapi::export(
                    &self.state.host_url,
                    self.state.mcp_server_bound_port.unwrap_or(self.state.config.mcp_server.port),
                );
                self.handle_ui_message(UiMessage::CopyPlainText(specification))
            }
            UiMessage::SettingsTabChanged(tab) => {
                let mut should_load_profile = false;
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.active_tab = tab;
                    s.recording_shortcut = None;
                    if tab == SettingsTab::Ai {
                        s.detected_ai_clis = api_ai::detect_installed_ai_clis();
                    }
                    if tab == SettingsTab::Account {
                        if let Some(ref me) = self.state.my_profile {
                            s.profile_form.seed_from_user(me);
                        }
                        should_load_profile = !s.profile_form.loaded && !s.profile_form.loading;
                    }
                }
                if tab == SettingsTab::Ai && self.should_auto_fetch_ai_models(false) {
                    return self.spawn_fetch_ai_models();
                }
                if should_load_profile {
                    return self.spawn_load_my_profile_detail();
                }
                Task::none()
            }
            UiMessage::SetThemeMode(mode) => {
                apply_legacy_theme_mode(&mut self.state.config, mode);
                self.sync_active_theme();
                self.state.config.save();
                Task::none()
            }
            UiMessage::SelectThemePreset(id) => {
                let all_custom = self.state.all_available_custom_themes();
                let display_name = apply_select_theme_preset(
                    &mut self.state.config,
                    &id,
                    self.state.system_is_dark,
                    &all_custom,
                );
                self.sync_active_theme();
                self.state.config.save();
                let notice = format!("Đã áp dụng giao diện: {display_name}");
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.status_notice = Some(notice.clone());
                }
                self.toast(notice, ToastKind::Success)
            }
            UiMessage::ImportThemePluginFile => Task::perform(
                async move {
                    let Some(handle) = rfd::AsyncFileDialog::new()
                        .add_filter("THK-Chat Theme Plugin (*.json)", &["json"])
                        .set_title("Import Theme Plugin (.json)")
                        .pick_file()
                        .await
                    else {
                        return None;
                    };
                    let path = handle.path().to_path_buf();
                    let filename = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("custom-theme.json")
                        .to_string();
                    let meta = match tokio::fs::metadata(&path).await {
                        Ok(m) => m,
                        Err(e) => return Some(Err(format!("Không đọc được file: {e}"))),
                    };
                    if meta.len() > domain_themes::MAX_THEME_PLUGIN_BYTES as u64 {
                        return Some(Err(format!(
                            "File theme quá lớn (tối đa {} KiB).",
                            domain_themes::MAX_THEME_PLUGIN_BYTES / 1024
                        )));
                    }
                    match tokio::fs::read(&path).await {
                        Ok(bytes) => match String::from_utf8(bytes) {
                            Ok(raw) => Some(Ok((filename, raw))),
                            Err(_) => Some(Err("File theme không phải UTF-8 hợp lệ.".to_string())),
                        },
                        Err(e) => Some(Err(format!("Không đọc được file: {e}"))),
                    }
                },
                AppMsg::ThemePluginFilePicked,
            ),
            UiMessage::ExportActiveThemeTemplate => {
                let all_custom = self.state.all_available_custom_themes();
                let (eff_id, name, pal) = theme::resolve_theme_palette(
                    &self.state.config.active_theme_id,
                    self.state.config.theme_mode,
                    self.state.system_is_dark,
                    &all_custom,
                );
                let clean_slug = build_theme_export_slug(&eff_id);
                let json = domain_themes::export_theme_plugin_json(
                    &clean_slug,
                    &format!("{name} Custom"),
                    pal.is_dark,
                    pal.to_hex_map(),
                );
                let suggested_name = format!("{clean_slug}.json");
                Task::perform(
                    async move {
                        let Some(handle) = rfd::AsyncFileDialog::new()
                            .set_file_name(&suggested_name)
                            .add_filter("JSON", &["json"])
                            .save_file()
                            .await
                        else {
                            return None;
                        };
                        let path = handle.path().to_path_buf();
                        match tokio::fs::write(&path, json.as_bytes()).await {
                            Ok(()) => Some(Ok(path)),
                            Err(e) => Some(Err(format!("Không thể ghi file: {e}"))),
                        }
                    },
                    AppMsg::ThemeTemplateExported,
                )
            }
            UiMessage::ReloadThemePlugins => {
                let (plugins, errs) = domain_themes::load_custom_theme_plugins();
                let count = plugins.len();
                let err_count = errs.len();
                self.state.custom_themes = plugins;
                self.state.theme_plugin_errors = errs;
                self.sync_active_theme();
                let msg = if err_count > 0 {
                    format!("Đã tải {count} theme plugin ({err_count} file lỗi).")
                } else {
                    format!("Đã tải {count} theme plugin.")
                };
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.theme_import_status = Some(Ok(msg.clone()));
                }
                self.toast(
                    msg,
                    if err_count > 0 {
                        ToastKind::Warning
                    } else {
                        ToastKind::Info
                    },
                )
            }
            UiMessage::OpenThemesFolder => {
                let dir = domain_themes::themes_dir();
                let _ = std::fs::create_dir_all(&dir);
                if let Err(err) = open::that(&dir) {
                    return self.toast(
                        format!("Không mở được thư mục themes: {err}"),
                        ToastKind::Error,
                    );
                }
                Task::none()
            }
            UiMessage::DeleteThemePlugin(id) => match domain_themes::delete_custom_theme_plugin(&id)
            {
                Ok(()) => {
                    let (plugins, errs) = domain_themes::load_custom_theme_plugins();
                    self.state.custom_themes = plugins;
                    self.state.theme_plugin_errors = errs;
                    let prefixed = if id.starts_with(domain_themes::PLUGIN_ID_PREFIX) {
                        id.clone()
                    } else {
                        format!("{}{id}", domain_themes::PLUGIN_ID_PREFIX)
                    };
                    if self.state.config.active_theme_id == id
                        || self.state.config.active_theme_id == prefixed
                    {
                        self.state.config.active_theme_id =
                            domain_themes::SYSTEM_THEME_ID.to_string();
                        self.state.config.theme_mode = ThemeMode::System;
                        self.state.config.save();
                    }
                    self.sync_active_theme();
                    let msg = "Đã xóa theme plugin.".to_string();
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.theme_import_status = Some(Ok(msg.clone()));
                    }
                    self.toast(msg, ToastKind::Info)
                }
                Err(err) => {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.theme_import_status = Some(Err(err.clone()));
                    }
                    self.toast(format!("Xóa theme plugin thất bại: {err}"), ToastKind::Error)
                }
            },

            // --- Extensibility: Plugins & Native Modules ---
            UiMessage::TogglePluginEnabled(plugin_id) => {
                let now_enabled = if self.state.config.disabled_plugins.remove(&plugin_id) {
                    true
                } else {
                    self.state.config.disabled_plugins.insert(plugin_id.clone());
                    false
                };
                self.state.config.save();
                self.sync_active_theme();
                let plugin_name = self
                    .state
                    .loaded_plugins
                    .iter()
                    .find(|p| p.id == plugin_id)
                    .map(|p| p.name.clone())
                    .unwrap_or(plugin_id);
                let msg = if now_enabled {
                    format!("Đã bật plugin \"{plugin_name}\".")
                } else {
                    format!("Đã tắt plugin \"{plugin_name}\".")
                };
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.plugin_status = Some(Ok(msg.clone()));
                }
                self.toast(msg, ToastKind::Info)
            }
            UiMessage::ToggleAllowPluginScripts(allow) => {
                self.state.config.allow_plugin_scripts = allow;
                self.state.config.save();
                let msg = if allow {
                    "Đã bật quyền chạy Script ngoài cho Plugin (có sandbox thư mục plugin)."
                } else {
                    "Đã tắt quyền chạy Script ngoài cho Plugin."
                };
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.plugin_status = Some(Ok(msg.to_string()));
                }
                self.toast(msg, ToastKind::Info)
            }
            UiMessage::ImportPluginFile => Task::perform(
                async move {
                    let Some(handle) = rfd::AsyncFileDialog::new()
                        .add_filter("THK-Chat Plugin Manifest (*.json)", &["json"])
                        .set_title("Cài đặt Plugin từ file plugin.json")
                        .pick_file()
                        .await
                    else {
                        return None;
                    };
                    let path = handle.path().to_path_buf();
                    let filename = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("plugin.json")
                        .to_string();
                    let meta = match tokio::fs::metadata(&path).await {
                        Ok(m) => m,
                        Err(e) => return Some(Err(format!("Không đọc được file: {e}"))),
                    };
                    if meta.len() > domain_plugins::MAX_PLUGIN_MANIFEST_BYTES as u64 {
                        return Some(Err(format!(
                            "File plugin.json quá lớn (tối đa {} KiB).",
                            domain_plugins::MAX_PLUGIN_MANIFEST_BYTES / 1024
                        )));
                    }
                    match tokio::fs::read(&path).await {
                        Ok(bytes) => match String::from_utf8(bytes) {
                            Ok(raw) => Some(Ok((filename, raw))),
                            Err(_) => Some(Err("File plugin.json không phải UTF-8 hợp lệ.".to_string())),
                        },
                        Err(e) => Some(Err(format!("Không đọc được file: {e}"))),
                    }
                },
                AppMsg::PluginManifestPicked,
            ),
            UiMessage::ImportPluginFolder => Task::perform(
                async move {
                    rfd::AsyncFileDialog::new()
                        .set_title("Chọn thư mục Plugin chứa plugin.json")
                        .pick_folder()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                AppMsg::PluginFolderPicked,
            ),
            UiMessage::ScaffoldSamplePlugin => match domain_plugins::scaffold_sample_plugin() {
                Ok(plugin) => {
                    self.state.config.disabled_plugins.remove(&plugin.id);
                    self.state.config.save();
                    self.reload_all_plugins();
                    let msg = format!(
                        "Đã tạo Plugin mẫu \"{}\" — thử gõ /daily hoặc /meeting trong khung chat!",
                        plugin.name
                    );
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.plugin_status = Some(Ok(msg.clone()));
                    }
                    self.toast(msg, ToastKind::Success)
                }
                Err(err) => {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.plugin_status = Some(Err(err.clone()));
                    }
                    self.toast(format!("Tạo plugin mẫu thất bại: {err}"), ToastKind::Error)
                }
            },
            UiMessage::ReloadPlugins => {
                self.reload_all_plugins();
                let count = self.state.loaded_plugins.len();
                let err_count = self.state.plugin_errors.len();
                let msg = if err_count > 0 {
                    format!("Đã tải {count} plugin/module ({err_count} lỗi).")
                } else {
                    format!("Đã tải {count} plugin/module.")
                };
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.plugin_status = Some(Ok(msg.clone()));
                }
                self.toast(
                    msg,
                    if err_count > 0 {
                        ToastKind::Warning
                    } else {
                        ToastKind::Info
                    },
                )
            }
            UiMessage::OpenPluginsFolder => {
                let dir = domain_plugins::plugins_dir();
                let _ = std::fs::create_dir_all(&dir);
                if let Err(err) = open::that(&dir) {
                    return self.toast(
                        format!("Không mở được thư mục plugins: {err}"),
                        ToastKind::Error,
                    );
                }
                Task::none()
            }
            UiMessage::DeletePlugin(plugin_id) => {
                let deleted_theme_id = self
                    .state
                    .loaded_plugins
                    .iter()
                    .find(|p| p.id == plugin_id)
                    .and_then(|p| p.theme.as_ref().map(|t| t.id.clone()));
                match domain_plugins::delete_external_plugin(&plugin_id) {
                    Ok(()) => {
                        self.state.config.disabled_plugins.remove(&plugin_id);
                        if let Some(tid) = deleted_theme_id {
                            if self.state.config.active_theme_id == tid {
                                self.state.config.active_theme_id =
                                    domain_themes::SYSTEM_THEME_ID.to_string();
                                self.state.config.theme_mode = ThemeMode::System;
                            }
                        }
                        self.state.config.save();
                        self.reload_all_plugins();
                        let msg = "Đã gỡ cài đặt plugin.".to_string();
                        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                            s.plugin_status = Some(Ok(msg.clone()));
                        }
                        self.toast(msg, ToastKind::Info)
                    }
                    Err(err) => {
                        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                            s.plugin_status = Some(Err(err.clone()));
                        }
                        self.toast(format!("Xóa plugin thất bại: {err}"), ToastKind::Error)
                    }
                }
            }
            UiMessage::ToggleComposerPluginsMenu => {
                self.state.composer_plugins_open = !self.state.composer_plugins_open;
                if self.state.composer_plugins_open {
                    self.state.composer.show_emoji_picker = false;
                    self.state.composer.show_to_picker = false;
                    self.state.composer.mention_query = None;
                    self.state.composer.mention_candidates.clear();
                }
                operation::focus(self.state.composer.editor_id.clone())
            }
            UiMessage::RunComposerPluginAction {
                plugin_id,
                action_id,
            } => {
                self.state.composer_plugins_open = false;
                self.spawn_composer_plugin_action(&plugin_id, &action_id, None)
            }
            UiMessage::ToggleMessagePluginsMenu(target) => {
                toggle_message_plugin_menu_state(&mut self.state.message_plugin_menu_id, target);
                if self.state.message_plugin_menu_id.is_some() {
                    self.state.reaction_picker_message_id = None;
                }
                Task::none()
            }
            UiMessage::RunMessagePluginAction {
                plugin_id,
                action_id,
                room_id,
                message_id,
            } => {
                self.state.message_plugin_menu_id = None;
                self.spawn_message_plugin_action(&plugin_id, &action_id, room_id, &message_id)
            }
            UiMessage::SetLanguage(lang) => {
                self.state.config.language = lang;
                self.state.config.local_language = Some(lang.code().to_string());
                self.state.config.save();
                Task::none()
            }
            UiMessage::SetCompactMode(compact) => {
                self.state.config.compact_mode = compact;
                self.state.config.save();
                Task::none()
            }
            UiMessage::SetAppIcon(variant) => self.apply_app_icon_variant(variant),
            UiMessage::SelectFontPreset(preset) => {
                let normalized = crate::config::normalize_font_preset(&preset).to_string();
                self.state.config.font_preset = normalized.clone();
                self.state.config.save();
                theme::set_active_font_preset(&normalized);
                self.toast(
                    format!("Đã áp dụng font \"{normalized}\". Khởi động lại THK-Chat để đồng bộ hoàn toàn."),
                    ToastKind::Info,
                )
            }
            UiMessage::SettingsToolbarScopeChanged(scope) => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.toolbar_scope = scope;
                }
                Task::none()
            }
            UiMessage::SettingsToggleToolbarButton(btn) => {
                let scope = if let ActiveModal::Settings(ref s) = self.state.active_modal {
                    s.toolbar_scope
                } else {
                    ToolbarScope::Global
                };
                match scope {
                    ToolbarScope::Global => {
                        let cur = self.state.config.toolbar_global.is_visible(btn);
                        self.state.config.toolbar_global.set_visible(btn, !cur);
                    }
                    ToolbarScope::CurrentRoom => {
                        if let Some(rid) = self.state.active_room_id {
                            let base = self.state.config.toolbar_global.clone();
                            let entry = self
                                .state
                                .config
                                .toolbar_room_overrides
                                .entry(rid)
                                .or_insert(base);
                            let cur = entry.is_visible(btn);
                            entry.set_visible(btn, !cur);
                        }
                    }
                }
                self.state.config.save();
                Task::none()
            }
            UiMessage::SettingsResetRoomToolbarToGlobal => {
                if let Some(rid) = self.state.active_room_id {
                    self.state.config.toolbar_room_overrides.remove(&rid);
                    self.state.config.save();
                }
                self.toast("Đã khôi phục thanh công cụ theo thiết lập chung.", ToastKind::Info)
            }
            UiMessage::SettingsStartRecordShortcut(action_id) => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.recording_shortcut = Some(action_id);
                }
                Task::none()
            }
            UiMessage::SettingsCancelRecordShortcut => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.recording_shortcut = None;
                }
                Task::none()
            }
            UiMessage::SettingsResetShortcut(action_id) => {
                let mut map = ShortcutMap::from_legacy_map(&self.state.config.custom_shortcuts);
                if let Some(act) = ShortcutAction::from_key_id(&action_id) {
                    map.reset_action(act);
                    self.state.config.custom_shortcuts = map.to_legacy_map();
                } else {
                    self.state.config.custom_shortcuts.remove(&action_id);
                }
                self.state.config.save();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.recording_shortcut = None;
                    s.status_notice = None;
                }
                Task::none()
            }
            UiMessage::SettingsPrProjectChanged(proj) => {
                self.state.config.pr_project_name = proj.clone();
                self.state.config.save();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.pr_project_input = proj;
                }
                Task::none()
            }
            UiMessage::SettingsToggleMergeUncategorized(merge) => {
                self.state.config.folder_prefs.merge_uncategorized = merge;
                self.persist_folder_prefs();
                Task::none()
            }
            UiMessage::SettingsExportFoldersJson => {
                let account_id = self.state.my_account_id().to_string();
                let export = folders::export_tree(
                    &account_id,
                    &self.state.categories,
                    &self.state.config.folder_prefs,
                );
                let json = match serde_json::to_string_pretty(&export) {
                    Ok(j) => j,
                    Err(e) => return self.toast(format!("Lỗi xuất JSON: {e}"), ToastKind::Error),
                };
                let suggested = crate::downloads::default_download_dir(
                    self.state.config.download_dir.as_deref(),
                )
                .join(format!("thk-folders-{account_id}.json"));
                let hwnd = self.window_hwnd;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            match SaveDialog::from_hwnd(hwnd).choose_with_filter(
                                &suggested,
                                "JSON Files",
                                &["json"],
                            ) {
                                Ok(Some(path)) => std::fs::write(&path, json)
                                    .map(|_| format!("Đã xuất cây thư mục: {}", path.display()))
                                    .map_err(|e| e.to_string()),
                                Ok(None) => Ok(String::new()),
                                Err(e) => Err(e.to_string()),
                            }
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |res| match res {
                        Ok(msg) if !msg.is_empty() => AppMsg::Ui(UiMessage::ApiActionCompleted {
                            ok_toast: Some(msg),
                            result: Ok(()),
                        }),
                        Ok(_) => AppMsg::Ui(UiMessage::NoOp),
                        Err(e) => AppMsg::Ui(UiMessage::ApiActionCompleted {
                            ok_toast: None,
                            result: Err(e),
                        }),
                    },
                )
            }
            UiMessage::SettingsImportFoldersPickFile => Task::perform(
                async move {
                    tokio::task::spawn_blocking(|| {
                        let Some(path) = crate::save_dialog::pick_open_file(
                            "THK-Chat — Chọn file cây thư mục JSON",
                            &[("JSON Files", &["json"])],
                        ) else {
                            return Ok(String::new());
                        };
                        std::fs::read_to_string(&path).map_err(|e| e.to_string())
                    })
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
                },
                AppMsg::FolderImportFileRead,
            ),
            UiMessage::SettingsImportFoldersJsonChanged(raw) => {
                let account_id = self.state.my_account_id().to_string();
                let preview_res = if raw.trim().is_empty() {
                    Ok(None)
                } else {
                    match serde_json::from_str::<folders::FolderTreeExport>(&raw) {
                        Ok(parsed) => folders::preview_import(
                            &parsed,
                            &account_id,
                            &self.state.categories,
                            &self.state.config.folder_prefs,
                        )
                        .map(Some)
                        .map_err(|e| e.to_string()),
                        Err(err) => Err(format!("JSON không hợp lệ: {err}")),
                    }
                };
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.import_json_text = raw;
                    match preview_res {
                        Ok(p) => {
                            s.import_preview = p;
                            s.import_error = None;
                        }
                        Err(err) => {
                            s.import_preview = None;
                            s.import_error = Some(err);
                        }
                    }
                }
                Task::none()
            }
            UiMessage::SettingsImportFoldersApply => {
                let preview = if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.import_preview.take()
                } else {
                    None
                };
                let Some(preview) = preview else {
                    return Task::none();
                };
                self.state.config.folder_prefs.parents = preview.merged_parents;
                self.state.config.folder_prefs.order = preview.merged_order;
                self.state.rebuild_folder_tree();
                self.persist_folder_prefs();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.import_json_text.clear();
                    s.import_error = None;
                    s.status_notice = Some(format!(
                        "Đã áp dụng cây thư mục ({} mục, {} thay đổi, {} bỏ qua).",
                        preview.count, preview.changes, preview.skipped
                    ));
                }
                self.toast("Đã nhập cây thư mục thành công!", ToastKind::Success)
            }
            UiMessage::SettingsImportFoldersClear => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.import_json_text.clear();
                    s.import_preview = None;
                    s.import_error = None;
                }
                Task::none()
            }
            UiMessage::SettingsAiEnabledToggled(enabled) => {
                self.state.config.ai.enabled = enabled;
                self.state.config.save();
                Task::none()
            }
            UiMessage::SettingsAiProviderChanged(provider) => {
                self.state.config.ai.select_provider(provider);
                self.state.config.save();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.ai_api_key_input.clear();
                    s.ai_show_api_key = false;
                    s.ai_testing = false;
                    s.ai_test_result = None;
                    s.mcp_tools_loading = false;
                    s.mcp_tools_error = None;
                    s.gemini_web_cookie_input.clear();
                    s.gemini_web_import_status = None;
                    s.ai_models_loading = false;
                    s.ai_models_error = None;
                }
                if self.should_auto_fetch_ai_models(false) {
                    return self.spawn_fetch_ai_models();
                }
                Task::none()
            }
            UiMessage::SettingsAiBaseUrlChanged(url) => {
                apply_ai_base_url_change(&mut self.state.config.ai, url);
                self.state.config.save();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.ai_test_result = None;
                }
                Task::none()
            }
            UiMessage::SettingsAiModelChanged(model) => {
                apply_ai_model_change(&mut self.state.config.ai, model);
                self.state.config.save();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.ai_test_result = None;
                }
                Task::none()
            }
            UiMessage::SettingsAiApiKeyInputChanged(val) => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.ai_api_key_input = val;
                    s.ai_test_result = None;
                }
                Task::none()
            }
            UiMessage::SettingsAiToggleShowApiKey => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.ai_show_api_key = !s.ai_show_api_key;
                }
                Task::none()
            }
            UiMessage::SettingsAiSaveApiKey => {
                let raw_key = if let ActiveModal::Settings(ref s) = self.state.active_modal {
                    s.ai_api_key_input.trim().to_string()
                } else {
                    String::new()
                };
                if raw_key.is_empty() {
                    return self.toast("Vui lòng nhập API key trước khi lưu.", ToastKind::Warning);
                }
                let provider = self.state.config.ai.provider;
                match crate::session::save_ai_key(provider.id(), &raw_key) {
                    Ok(()) => {
                        self.state.ai.api_keys = crate::session::load_ai_keys();
                        self.state.ai.error = None;
                        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                            s.ai_api_key_input.clear();
                            s.ai_show_api_key = false;
                            s.ai_test_result = None;
                        }
                        let t_toast = self.toast(
                            format!("Đã lưu API key mã hóa cho {}.", provider.display_name()),
                            ToastKind::Success,
                        );
                        if self.should_auto_fetch_ai_models(true) {
                            return Task::batch([t_toast, self.spawn_fetch_ai_models()]);
                        }
                        t_toast
                    }
                    Err(err) => {
                        self.toast(format!("Lưu API key thất bại: {err}"), ToastKind::Error)
                    }
                }
            }
            UiMessage::SettingsAiClearApiKey => {
                let provider = self.state.config.ai.provider;
                match crate::session::save_ai_key(provider.id(), "") {
                    Ok(()) => {
                        self.state.ai.api_keys = crate::session::load_ai_keys();
                        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                            s.ai_api_key_input.clear();
                            s.ai_test_result = None;
                        }
                        self.toast(
                            format!("Đã xóa API key đã lưu cho {}.", provider.display_name()),
                            ToastKind::Info,
                        )
                    }
                    Err(err) => {
                        self.toast(format!("Xóa API key thất bại: {err}"), ToastKind::Error)
                    }
                }
            }
            UiMessage::SettingsAiResponseLangChanged(rl) => {
                self.state.config.ai.response_language = rl;
                self.state.config.save();
                Task::none()
            }
            UiMessage::SettingsAiSystemPromptChanged(sp) => {
                self.state.config.ai.system_prompt = sp;
                self.state.config.save();
                Task::none()
            }
            UiMessage::SettingsAiTemperatureChanged(temp) => {
                self.state.config.ai.temperature = temp;
                self.state.config.ai.clamp_values();
                self.state.config.save();
                Task::none()
            }
            UiMessage::SettingsAiMaxContextChanged(count) => {
                self.state.config.ai.max_context_messages = count;
                self.state.config.ai.clamp_values();
                self.state.config.save();
                Task::none()
            }
            UiMessage::SettingsAiTestConnection => {
                let is_gemini_web =
                    self.state.config.ai.provider == crate::config::AiProviderKind::GeminiWeb;
                let (unsaved_key, pasted_gemini_cookie) =
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.ai_testing = true;
                        s.ai_test_result = None;
                        (
                            s.ai_api_key_input.trim().to_string(),
                            s.gemini_web_cookie_input.trim().to_string(),
                        )
                    } else {
                        (String::new(), String::new())
                    };
                let api_key = if is_gemini_web {
                    if !pasted_gemini_cookie.is_empty() {
                        match api_ai::parse_gemini_web_cookie_input(&pasted_gemini_cookie) {
                            Ok(parsed) => parsed.to_storage_json(),
                            Err(err) => {
                                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                                    s.ai_testing = false;
                                    s.ai_test_result = Some(Err(err));
                                }
                                return Task::none();
                            }
                        }
                    } else {
                        self.active_ai_api_key()
                    }
                } else if !unsaved_key.is_empty() {
                    unsaved_key
                } else {
                    self.active_ai_api_key()
                };
                let req = AiRequest {
                    config: self.state.config.ai.clone(),
                    api_key,
                    action: AiActionKind::TestConnection,
                    user_prompt: String::new(),
                    tone_hint: String::new(),
                    room_name: String::new(),
                    room_context: Vec::new(),
                    reply_target: None,
                    target_language: None,
                    app_language_code: resolved_ui_lang_code(&self.state).to_string(),
                };
                Task::perform(
                    async move { api_ai::run_ai_request(req).await },
                    |result| AppMsg::AiConnectionTested { result },
                )
            }
            UiMessage::SettingsAiCliCommandChanged(cmd) => {
                apply_ai_cli_command_change(&mut self.state.config.ai, cmd);
                self.state.config.save();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.ai_test_result = None;
                }
                Task::none()
            }
            UiMessage::SettingsAiCliExtraArgsChanged(args) => {
                apply_ai_cli_extra_args_change(&mut self.state.config.ai, args);
                self.state.config.save();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.ai_test_result = None;
                }
                Task::none()
            }
            UiMessage::SettingsAiRefreshDetectedClis => {
                let detected = api_ai::detect_installed_ai_clis();
                let count = detected.len();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.detected_ai_clis = detected;
                }
                self.toast(
                    format!("Đã phát hiện {count} AI CLI trên máy."),
                    ToastKind::Info,
                )
            }
            UiMessage::SettingsAiMcpToolNameChanged(name) => {
                self.state.config.ai.mcp_tool_name = name;
                self.state.config.save();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.ai_test_result = None;
                }
                Task::none()
            }
            UiMessage::SettingsAiMcpPromptArgChanged(arg) => {
                self.state.config.ai.mcp_prompt_arg = arg;
                self.state.config.save();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.ai_test_result = None;
                }
                Task::none()
            }
            UiMessage::SettingsAiMcpFetchTools => {
                let unsaved_token =
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.mcp_tools_loading = true;
                        s.mcp_tools_error = None;
                        s.ai_api_key_input.trim().to_string()
                    } else {
                        String::new()
                    };
                let token = if !unsaved_token.is_empty() {
                    unsaved_token
                } else {
                    self.state
                        .ai
                        .api_keys
                        .get("mcp-http")
                        .cloned()
                        .unwrap_or_default()
                };
                let base_url = self.state.config.ai.effective_base_url();
                Task::perform(
                    async move { api_ai::list_mcp_tools(&base_url, &token).await },
                    AppMsg::AiMcpToolsLoaded,
                )
            }
            UiMessage::SettingsAiMcpSelectTool { name, prompt_arg } => {
                let display_name = name.clone();
                apply_ai_mcp_select_tool(&mut self.state.config.ai, name, prompt_arg);
                self.state.config.save();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.ai_test_result = None;
                }
                self.toast(
                    format!("Đã chọn MCP tool \"{display_name}\"."),
                    ToastKind::Info,
                )
            }
            UiMessage::SettingsAiCloudflareAccountIdChanged(id) => {
                self.state.config.ai.cloudflare_account_id = id.trim().to_string();
                self.state.config.save();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.ai_test_result = None;
                }
                Task::none()
            }
            UiMessage::SettingsAiGeminiWebCookieInputChanged(v) => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.gemini_web_cookie_input = v;
                    s.gemini_web_import_status = None;
                    s.ai_test_result = None;
                }
                Task::none()
            }
            UiMessage::SettingsAiGeminiWebSavePastedCookie => {
                let raw = if let ActiveModal::Settings(ref s) = self.state.active_modal {
                    s.gemini_web_cookie_input.clone()
                } else {
                    String::new()
                };
                self.save_gemini_web_cookie_raw(&raw)
            }
            UiMessage::SettingsAiGeminiWebImportCookieJson => Task::perform(
                async move {
                    let Some(handle) = rfd::AsyncFileDialog::new()
                        .set_title("Chọn file JSON / TXT chứa Cookie Gemini")
                        .add_filter("Cookie JSON / Text", &["json", "txt"])
                        .pick_file()
                        .await
                    else {
                        return None;
                    };
                    const MAX_COOKIE_FILE_BYTES: u64 = 2 * 1024 * 1024;
                    let path = handle.path().to_path_buf();
                    let meta = match tokio::fs::metadata(&path).await {
                        Ok(m) => m,
                        Err(e) => return Some(Err(format!("Không đọc được file: {e}"))),
                    };
                    if meta.len() > MAX_COOKIE_FILE_BYTES {
                        return Some(Err("File quá lớn (tối đa 2 MiB).".to_string()));
                    }
                    match tokio::fs::read(&path).await {
                        Ok(bytes) => match String::from_utf8(bytes) {
                            Ok(text) => Some(Ok(text)),
                            Err(_) => Some(Err("File không phải UTF-8 hợp lệ.".to_string())),
                        },
                        Err(e) => Some(Err(format!("Không đọc được file: {e}"))),
                    }
                },
                AppMsg::GeminiWebCookieFilePicked,
            ),
            UiMessage::SettingsAiGeminiWebClearCookie => {
                match crate::session::save_ai_key(
                    crate::config::AiProviderKind::GeminiWeb.id(),
                    "",
                ) {
                    Ok(()) => {
                        self.state.ai.api_keys = crate::session::load_ai_keys();
                        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                            s.gemini_web_cookie_input.clear();
                            s.gemini_web_import_status = None;
                            s.ai_test_result = None;
                        }
                        self.toast("Đã xóa Cookie Gemini Web đã lưu.", ToastKind::Info)
                    }
                    Err(err) => {
                        self.toast(format!("Xóa Cookie Gemini Web thất bại: {err}"), ToastKind::Error)
                    }
                }
            }
            UiMessage::SettingsAiGeminiWebAuthUserChanged(v) => {
                self.state.config.ai.gemini_web_auth_user = sanitize_gemini_web_auth_user(&v);
                self.state.config.save();
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.ai_test_result = None;
                }
                Task::none()
            }
            UiMessage::SettingsAiGeminiWebTempChatsToggled(v) => {
                self.state.config.ai.gemini_web_temporary_chats = v;
                self.state.config.save();
                Task::none()
            }
            UiMessage::SettingsAiFetchModels => self.spawn_fetch_ai_models(),
            UiMessage::SettingsMcpServerEnabledToggled(enabled) => {
                self.state.config.mcp_server.enabled = enabled;
                self.state.config.save();
                if enabled {
                    self.start_mcp_server_task()
                } else {
                    self.stop_mcp_server();
                    self.toast("Đã tắt máy chủ MCP nội bộ.", ToastKind::Info)
                }
            }
            UiMessage::SettingsMcpServerPortChanged(raw) => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.mcp_server_port_input = raw.clone();
                }
                if let Some(port) = parse_valid_mcp_port(&raw) {
                    if port != self.state.config.mcp_server.port {
                        self.state.config.mcp_server.port = port;
                        self.state.config.save();
                        if self.state.config.mcp_server.enabled || self.state.mcp_server_running {
                            return self.start_mcp_server_task();
                        }
                    }
                }
                Task::none()
            }
            UiMessage::SettingsMcpServerPublicUrlChanged(url) => {
                self.state.config.mcp_server.public_base_url = url;
                self.state.config.save();
                Task::none()
            }
            UiMessage::SettingsMcpServerWriteToolsToggled(allow) => {
                self.state.config.mcp_server.allow_write_tools = allow;
                self.mcp_server_runtime
                    .allow_write_tools
                    .store(allow, Ordering::Relaxed);
                self.state.config.save();
                Task::none()
            }
            UiMessage::SettingsMcpServerCopyGeminiUrl => {
                match crate::session::ensure_mcp_server_key() {
                    Ok(key) => {
                        if let Ok(mut guard) = self.mcp_server_runtime.secret_key.write() {
                            *guard = key.clone();
                        }
                        let url = self.state.config.mcp_server.connector_url(&key);
                        Task::batch([
                            iced::clipboard::write(url),
                            self.toast(
                                "Đã sao chép URL MCP cho Gemini Web (ẩn khóa bí mật).",
                                ToastKind::Success,
                            ),
                        ])
                    }
                    Err(err) => self.toast(
                        format!("Không thể truy xuất khóa bí mật MCP: {err}"),
                        ToastKind::Error,
                    ),
                }
            }
            UiMessage::SettingsMcpServerCopyLocalUrl => {
                match crate::session::ensure_mcp_server_key() {
                    Ok(key) => {
                        if let Ok(mut guard) = self.mcp_server_runtime.secret_key.write() {
                            *guard = key.clone();
                        }
                        let url = self.state.config.mcp_server.local_connector_url(&key);
                        Task::batch([
                            iced::clipboard::write(url),
                            self.toast(
                                "Đã sao chép URL MCP nội bộ (ẩn khóa bí mật).",
                                ToastKind::Success,
                            ),
                        ])
                    }
                    Err(err) => self.toast(
                        format!("Không thể truy xuất khóa bí mật MCP: {err}"),
                        ToastKind::Error,
                    ),
                }
            }
            UiMessage::SettingsMcpServerRotateKey => {
                match crate::session::rotate_mcp_server_key() {
                    Ok(new_key) => {
                        if let Ok(mut guard) = self.mcp_server_runtime.secret_key.write() {
                            *guard = new_key;
                        }
                        self.toast(
                            "Đã tạo khóa bí mật MCP mới — hãy sao chép lại URL cho Gemini Web.",
                            ToastKind::Success,
                        )
                    }
                    Err(err) => self.toast(
                        format!("Đổi khóa bí mật MCP thất bại: {err}"),
                        ToastKind::Error,
                    ),
                }
            }

            // --- Modal: OTA Updater ---
            UiMessage::UpdaterCheckNow => {
                self.updater.check_host(true, self.host_tx.clone());
                self.state.updater_status = self.updater.status.clone();
                Task::none()
            }
            UiMessage::UpdaterSelectVersion(ver) => {
                self.updater.select_version(&ver);
                self.state.updater_status = self.updater.status.clone();
                Task::none()
            }
            UiMessage::UpdaterStartDownload => {
                self.updater.download_host(self.host_tx.clone());
                self.state.updater_status = self.updater.status.clone();
                Task::none()
            }
            UiMessage::UpdaterInstallAndRestart => match self.updater.install() {
                Ok(()) => {
                    self.shutdown_cleanly();
                    iced::exit()
                }
                Err(err) => {
                    self.updater.fail(err.clone());
                    self.state.updater_status = self.updater.status.clone();
                    self.toast(err, ToastKind::Error)
                }
            },

            // --- Modal: Settings -> My Profile Editor ---
            UiMessage::MyProfileToggleEdit => {
                let mut should_load = false;
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.profile_form.editing = !s.profile_form.editing;
                    s.profile_form.error = None;
                    s.profile_form.status = None;
                    if s.profile_form.editing && !s.profile_form.loaded && !s.profile_form.loading {
                        if let Some(ref me) = self.state.my_profile {
                            s.profile_form.seed_from_user(me);
                        }
                        should_load = true;
                    }
                }
                if should_load {
                    self.spawn_load_my_profile_detail()
                } else {
                    Task::none()
                }
            }
            UiMessage::MyProfileLoadRequested => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    if let Some(ref me) = self.state.my_profile {
                        s.profile_form.seed_from_user(me);
                    }
                }
                self.spawn_load_my_profile_detail()
            }
            UiMessage::MyProfileLoaded(result) => match result {
                Ok(detail) => {
                    let resolved_cover = resolve_chatwork_cover_url(
                        &self.state.host_url,
                        &detail.account.cover_image_url,
                    );
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.apply_detail(&detail);
                        s.profile_form.cover_image_url = resolved_cover.clone();
                    }
                    self.state.my_profile_intro_editor =
                        text_editor::Content::with_text(&detail.account.introduction);
                    self.sync_my_profile_from_account(&detail.account, false)
                }
                Err(err) => {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.loading = false;
                        s.profile_form.error = Some(err);
                    }
                    Task::none()
                }
            },
            UiMessage::MyProfileFieldChanged(field, val) => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    apply_profile_field_change(&mut s.profile_form, field, val);
                }
                Task::none()
            }
            UiMessage::MyProfileIntroAction(action) => {
                self.state.my_profile_intro_editor.perform(action);
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.profile_form.error = None;
                    s.profile_form.status = None;
                }
                Task::none()
            }
            UiMessage::MyProfileAllowSearchToggled(enabled) => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.profile_form.allow_search = enabled;
                    s.profile_form.error = None;
                    s.profile_form.status = None;
                }
                Task::none()
            }
            UiMessage::MyProfilePrivacyChanged(field, scope) => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    apply_profile_privacy_change(&mut s.profile_form, field, scope);
                }
                Task::none()
            }
            UiMessage::MyProfileCheckChatworkId => {
                let (cwid, orig) = match &mut self.state.active_modal {
                    ActiveModal::Settings(s) => {
                        s.profile_form.error = None;
                        s.profile_form.status = None;
                        (
                            s.profile_form.chatwork_id.trim().to_string(),
                            s.profile_form.cwid_original.trim().to_string(),
                        )
                    }
                    _ => return Task::none(),
                };
                if cwid.is_empty() {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.cwid_available = Some(true);
                        s.profile_form.status =
                            Some("Bạn có thể để trống Chatwork ID.".to_string());
                    }
                    return Task::none();
                }
                if let Err(err) = api_profile::validate_chatwork_id(&cwid) {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.cwid_available = Some(false);
                        s.profile_form.error = Some(err);
                    }
                    return Task::none();
                }
                if !orig.is_empty() && cwid.eq_ignore_ascii_case(&orig) {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.cwid_available = Some(true);
                        s.profile_form.status =
                            Some("Đây là Chatwork ID hiện tại của bạn.".to_string());
                    }
                    return Task::none();
                }
                let Some(client) = self.client.clone() else {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.error =
                            Some("Chưa đăng nhập Chatwork.".to_string());
                    }
                    return Task::none();
                };
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.profile_form.checking_cwid = true;
                    s.profile_form.cwid_available = None;
                }
                let cwid_for_msg = cwid.clone();
                Task::perform(
                    async move {
                        client
                            .check_chatwork_id_available(&cwid)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    move |result| {
                        AppMsg::Ui(UiMessage::MyProfileChatworkIdChecked {
                            cwid: cwid_for_msg,
                            result,
                        })
                    },
                )
            }
            UiMessage::MyProfileChatworkIdChecked { cwid, result } => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.profile_form.checking_cwid = false;
                    if s.profile_form.chatwork_id.trim() != cwid.trim() {
                        return Task::none();
                    }
                    match result {
                        Ok(available) => {
                            s.profile_form.cwid_available = Some(available);
                            if available {
                                s.profile_form.error = None;
                                s.profile_form.status = Some(format!(
                                    "Chatwork ID \"@{cwid}\" khả dụng."
                                ));
                            } else {
                                s.profile_form.status = None;
                                s.profile_form.error = Some(format!(
                                    "Chatwork ID \"@{cwid}\" đã có người sử dụng."
                                ));
                            }
                        }
                        Err(err) => {
                            s.profile_form.cwid_available = None;
                            s.profile_form.error = Some(err);
                        }
                    }
                }
                Task::none()
            }
            UiMessage::MyProfileSaveRequested => {
                let intro = self.state.my_profile_intro_editor.text();
                let req = match &mut self.state.active_modal {
                    ActiveModal::Settings(s) => {
                        if s.profile_form.saving {
                            return Task::none();
                        }
                        s.profile_form.error = None;
                        s.profile_form.status = None;
                        s.profile_form.to_update_request(intro)
                    }
                    _ => return Task::none(),
                };
                if let Err(err) = api_profile::validate_profile_request(&req) {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.error = Some(err);
                    }
                    return Task::none();
                }
                let Some(client) = self.client.clone() else {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.error = Some("Chưa đăng nhập Chatwork.".to_string());
                    }
                    return Task::none();
                };
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.profile_form.saving = true;
                }
                Task::perform(
                    async move {
                        client
                            .update_my_profile(&req)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    |result| AppMsg::Ui(UiMessage::MyProfileSaved(result)),
                )
            }
            UiMessage::MyProfileSaved(result) => match result {
                Ok(acc) => {
                    let resolved_cover =
                        resolve_chatwork_cover_url(&self.state.host_url, &acc.cover_image_url);
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.saving = false;
                        s.profile_form.error = None;
                        s.profile_form.status =
                            Some("Đã lưu hồ sơ cá nhân lên Chatwork thành công.".to_string());
                        s.profile_form.cwid_original = acc.chatwork_id.clone();
                        s.profile_form.cwid_available = None;
                        if !resolved_cover.is_empty() {
                            s.profile_form.cover_image_url = resolved_cover;
                        }
                    }
                    let sync_task = self.sync_my_profile_from_account(&acc, false);
                    let toast_task = self.toast(
                        "Đã cập nhật hồ sơ cá nhân thành công!",
                        ToastKind::Success,
                    );
                    Task::batch([sync_task, toast_task])
                }
                Err(err) => {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.saving = false;
                        s.profile_form.error = Some(err.clone());
                    }
                    self.toast(format!("Lưu hồ sơ thất bại: {err}"), ToastKind::Error)
                }
            },
            UiMessage::MyProfilePickAvatar => Task::perform(
                async move {
                    rfd::AsyncFileDialog::new()
                        .add_filter("Images", &["png", "jpg", "jpeg", "gif"])
                        .set_title("Chọn ảnh đại diện mới (tối đa 5 MB)")
                        .pick_file()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                |picked| AppMsg::Ui(UiMessage::MyProfileAvatarPicked(picked)),
            ),
            UiMessage::MyProfileAvatarPicked(maybe_path) => {
                let Some(path) = maybe_path else {
                    return Task::none();
                };
                let Some(client) = self.client.clone() else {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.error = Some("Chưa đăng nhập Chatwork.".to_string());
                    }
                    return Task::none();
                };
                let privacy = match &mut self.state.active_modal {
                    ActiveModal::Settings(s) => {
                        s.profile_form.uploading_avatar = true;
                        s.profile_form.error = None;
                        s.profile_form.status = None;
                        s.profile_form.privacy.avatar
                    }
                    _ => api_profile::ProfilePrivacyScope::Public,
                };
                Task::perform(
                    async move {
                        let meta = tokio::fs::metadata(&path)
                            .await
                            .map_err(|e| format!("Không thể đọc tệp ảnh: {e}"))?;
                        if meta.len() as usize > api_profile::MAX_PROFILE_IMAGE_BYTES {
                            return Err("Ảnh đại diện vượt quá giới hạn 5 MB.".to_string());
                        }
                        let filename = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("avatar.png")
                            .to_string();
                        let bytes = tokio::fs::read(&path)
                            .await
                            .map_err(|e| format!("Không thể đọc tệp ảnh: {e}"))?;
                        api_profile::validate_profile_image(&filename, &bytes)
                            .map_err(|e| e.to_string())?;
                        client
                            .upload_my_avatar_with_privacy(&filename, bytes, privacy)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    |result| AppMsg::Ui(UiMessage::MyProfileAvatarUploaded(result)),
                )
            }
            UiMessage::MyProfileAvatarUploaded(result) => match result {
                Ok(acc) => {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.uploading_avatar = false;
                        s.profile_form.error = None;
                        s.profile_form.status =
                            Some("Đã cập nhật ảnh đại diện thành công.".to_string());
                    }
                    let sync_task = self.sync_my_profile_from_account(&acc, true);
                    let toast_task = self.toast(
                        "Đã cập nhật ảnh đại diện!",
                        ToastKind::Success,
                    );
                    Task::batch([sync_task, toast_task])
                }
                Err(err) => {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.uploading_avatar = false;
                        s.profile_form.error = Some(err.clone());
                    }
                    self.toast(
                        format!("Cập nhật ảnh đại diện thất bại: {err}"),
                        ToastKind::Error,
                    )
                }
            },
            UiMessage::MyProfileAvatarPrivacyChanged(scope) => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.profile_form.privacy.avatar = scope;
                    s.profile_form.error = None;
                    s.profile_form.status = None;
                }
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.profile_form.uploading_avatar = true;
                }
                Task::perform(
                    async move {
                        client
                            .update_my_avatar_privacy(scope)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    |result| AppMsg::Ui(UiMessage::MyProfileAvatarUploaded(result)),
                )
            }
            UiMessage::MyProfilePickCover => Task::perform(
                async move {
                    rfd::AsyncFileDialog::new()
                        .add_filter("Images", &["png", "jpg", "jpeg", "gif"])
                        .set_title("Chọn ảnh bìa mới (800×250, tối đa 5 MB)")
                        .pick_file()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                |picked| AppMsg::Ui(UiMessage::MyProfileCoverPicked(picked)),
            ),
            UiMessage::MyProfileCoverPicked(maybe_path) => {
                let Some(path) = maybe_path else {
                    return Task::none();
                };
                let Some(client) = self.client.clone() else {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.error = Some("Chưa đăng nhập Chatwork.".to_string());
                    }
                    return Task::none();
                };
                let privacy = match &mut self.state.active_modal {
                    ActiveModal::Settings(s) => {
                        s.profile_form.uploading_cover = true;
                        s.profile_form.error = None;
                        s.profile_form.status = None;
                        s.profile_form.privacy.cover
                    }
                    _ => api_profile::ProfilePrivacyScope::Public,
                };
                Task::perform(
                    async move {
                        let meta = tokio::fs::metadata(&path)
                            .await
                            .map_err(|e| format!("Không thể đọc tệp ảnh bìa: {e}"))?;
                        if meta.len() as usize > api_profile::MAX_PROFILE_IMAGE_BYTES {
                            return Err("Ảnh bìa vượt quá giới hạn 5 MB.".to_string());
                        }
                        let filename = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("cover.png")
                            .to_string();
                        let bytes = tokio::fs::read(&path)
                            .await
                            .map_err(|e| format!("Không thể đọc tệp ảnh bìa: {e}"))?;
                        api_profile::validate_profile_image(&filename, &bytes)
                            .map_err(|e| e.to_string())?;
                        client
                            .upload_my_cover(&filename, bytes, privacy)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    |result| AppMsg::Ui(UiMessage::MyProfileCoverUploaded(result)),
                )
            }
            UiMessage::MyProfileCoverUploaded(result) => match result {
                Ok(acc) => {
                    let resolved_cover =
                        resolve_chatwork_cover_url(&self.state.host_url, &acc.cover_image_url);
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.uploading_cover = false;
                        s.profile_form.error = None;
                        s.profile_form.status =
                            Some("Đã cập nhật ảnh bìa hồ sơ thành công.".to_string());
                        if !resolved_cover.is_empty() {
                            s.profile_form.cover_image_url = resolved_cover;
                        }
                    }
                    let sync_task = self.sync_my_profile_from_account(&acc, true);
                    let toast_task = self.toast(
                        "Đã cập nhật ảnh bìa hồ sơ!",
                        ToastKind::Success,
                    );
                    Task::batch([sync_task, toast_task])
                }
                Err(err) => {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.profile_form.uploading_cover = false;
                        s.profile_form.error = Some(err.clone());
                    }
                    self.toast(
                        format!("Cập nhật ảnh bìa thất bại: {err}"),
                        ToastKind::Error,
                    )
                }
            },
            UiMessage::MyProfileCoverPrivacyChanged(scope) => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.profile_form.privacy.cover = scope;
                    s.profile_form.error = None;
                    s.profile_form.status = None;
                }
                let Some(client) = self.client.clone() else {
                    return Task::none();
                };
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.profile_form.uploading_cover = true;
                }
                Task::perform(
                    async move {
                        client
                            .update_my_cover_privacy(scope)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    |result| AppMsg::Ui(UiMessage::MyProfileCoverUploaded(result)),
                )
            }

            // --- Media & Generic API Result ---
            UiMessage::MediaLoaded { key, handle } => {
                self.state.media_inflight.remove(&key);
                self.state.media_failed_at.remove(&key);
                self.state.insert_media_handle(key, handle);
                Task::none()
            }
            UiMessage::MediaFailed { key } => {
                self.state.media_inflight.remove(&key);
                self.state.media_failed_at.insert(key, Instant::now());
                Task::none()
            }
            UiMessage::ApiActionCompleted { ok_toast, result } => match result {
                Ok(()) => {
                    if let Some(msg) = ok_toast {
                        self.toast(msg, ToastKind::Success)
                    } else {
                        Task::none()
                    }
                }
                Err(err) => self.toast(err, ToastKind::Error),
            },
        }
    }

    // ========================================================================
    // Window & Global Keyboard Event Handling
    // ========================================================================

    fn handle_window_event(&mut self, id: window::Id, event: Event) -> Task<AppMsg> {
        match event {
            Event::Window(window::Event::CloseRequested) => {
                // Close button hides to system tray / menu bar (Quit exits completely).
                self.state.window_focused = false;
                self.window_hidden = true;
                self.state.config.save();
                self.trim_memory_for_background();
                window::set_mode(id, window::Mode::Hidden)
            }
            Event::Window(window::Event::Resized(size)) => {
                self.state.window_size = size;
                self.state.config.window_params.width = size.width.round() as u32;
                self.state.config.window_params.height = size.height.round() as u32;
                Task::none()
            }
            Event::Window(window::Event::Focused) => {
                self.state.window_focused = true;
                self.window_hidden = false;
                crate::taskbar::stop_flash_window_hwnd(self.window_hwnd);
                if let Some(rid) = self.state.active_room_id {
                    let has_unread = self
                        .state
                        .rooms
                        .iter()
                        .find(|r| r.room_id == rid)
                        .is_some_and(|r| r.unread_num > 0);
                    if has_unread {
                        return self.handle_ui_message(UiMessage::MarkRoomRead(rid));
                    }
                }
                Task::none()
            }
            Event::Window(window::Event::Unfocused) => {
                self.state.window_focused = false;
                self.state.ime_composing = false;
                Task::none()
            }
            Event::Window(window::Event::FileDropped(path)) => {
                self.handle_ui_message(UiMessage::FilesDropped(vec![path]))
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if self.state.resizing_sidebar || self.state.resizing_right_panel {
                    self.handle_ui_message(UiMessage::PointerMoved(position.x, position.y))
                } else {
                    Task::none()
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if self.state.resizing_sidebar || self.state.resizing_right_panel {
                    self.handle_ui_message(UiMessage::StopResizePanels)
                } else {
                    Task::none()
                }
            }
            Event::InputMethod(iced::advanced::input_method::Event::Preedit(text, _)) => {
                self.state.ime_composing = !text.is_empty();
                Task::none()
            }
            Event::InputMethod(
                iced::advanced::input_method::Event::Closed
                | iced::advanced::input_method::Event::Commit(_),
            ) => {
                self.state.ime_composing = false;
                Task::none()
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                physical_key,
                modifiers,
                ..
            }) if !self.state.ime_composing => {
                self.handle_keyboard_shortcut(key, physical_key, modifiers)
            }
            _ => Task::none(),
        }
    }

    fn handle_keyboard_shortcut(
        &mut self,
        key: keyboard::Key,
        physical_key: key::Physical,
        modifiers: keyboard::Modifiers,
    ) -> Task<AppMsg> {
        let key_name = iced_key_to_name(&key, physical_key);

        // 1. Settings Interactive Shortcut Recorder has highest priority!
        let recording_action_id = if let ActiveModal::Settings(ref s) = self.state.active_modal {
            s.recording_shortcut.clone()
        } else {
            None
        };
        if let Some(action_id) = recording_action_id {
            if let Some(ref kn) = key_name {
                if is_record_cancel_key(kn) {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.recording_shortcut = None;
                    }
                    return Task::none();
                }
                if is_record_reset_key(kn) && !modifiers.command() && !modifiers.alt() {
                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.recording_shortcut = None;
                    }
                    return self.handle_ui_message(UiMessage::SettingsResetShortcut(action_id));
                }
                if let Some(combo) = KeyCombo::from_key_event(
                    modifiers.control(),
                    modifiers.logo(),
                    modifiers.shift(),
                    modifiers.alt(),
                    kn,
                ) {
                    let lang = resolved_ui_language(&self.state);
                    let is_mac = cfg!(target_os = "macos");
                    let combo_disp = combo.format_display(is_mac);
                    let mut map =
                        ShortcutMap::from_legacy_map(&self.state.config.custom_shortcuts);
                    let warning_notice: Option<String> =
                        if let Some(builtin_name) = find_builtin_shortcut_conflict(&combo, lang) {
                            Some(match lang {
                                Language::En => format!(
                                    "Cannot assign {combo_disp}: reserved by built-in shortcut ({builtin_name})."
                                ),
                                Language::Ja => format!(
                                    "{combo_disp} はアプリ標準ショートカット（{builtin_name}）と競合するため設定できません。"
                                ),
                                Language::Vi => format!(
                                    "Không thể gán {combo_disp}: trùng với phím tắt mặc định ({builtin_name})."
                                ),
                            })
                        } else if let Some(action) = ShortcutAction::from_key_id(&action_id) {
                            let conflict = map.find_conflict(action, &combo);
                            map.set_custom(action, combo);
                            self.state.config.custom_shortcuts = map.to_legacy_map();
                            self.state.config.save();
                            conflict.map(|other| {
                                let other_label = other.label(lang);
                                match lang {
                                    Language::En => format!(
                                        "Warning: {combo_disp} also matches \"{other_label}\"."
                                    ),
                                    Language::Ja => format!(
                                        "警告: {combo_disp} は「{other_label}」と重複しています。"
                                    ),
                                    Language::Vi => format!(
                                        "Cảnh báo: {combo_disp} đang trùng với \"{other_label}\"."
                                    ),
                                }
                            })
                        } else {
                            let canonical = combo.format_canonical();
                            self.state
                                .config
                                .custom_shortcuts
                                .insert(action_id, canonical);
                            self.state.config.save();
                            None
                        };

                    if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                        s.recording_shortcut = None;
                        s.status_notice = warning_notice.clone();
                    }
                    if let Some(warn_msg) = warning_notice {
                        return self.toast(warn_msg, ToastKind::Warning);
                    }
                }
            }
            return Task::none();
        }

        // 2. Escape closes modal / profile menu / pickers
        if matches!(key.as_ref(), keyboard::Key::Named(key::Named::Escape))
            || key_name.as_deref() == Some("Escape")
        {
            if let Some(msg) = modals::handle_escape(&self.state) {
                return self.handle_ui_message(msg);
            }
            if self.state.show_header_profile_menu {
                self.state.show_header_profile_menu = false;
                return Task::none();
            }
            if self.state.open_folder_menu_id.is_some() {
                self.state.open_folder_menu_id = None;
                return Task::none();
            }
            if self.state.web_category_dropdown_open {
                self.state.web_category_dropdown_open = false;
                return Task::none();
            }
            if self.state.reaction_picker_message_id.is_some() {
                self.state.reaction_picker_message_id = None;
                return Task::none();
            }
            if self.state.message_plugin_menu_id.is_some() {
                self.state.message_plugin_menu_id = None;
                return Task::none();
            }
            if self.state.composer_plugins_open {
                self.state.composer_plugins_open = false;
                return operation::focus(self.state.composer.editor_id.clone());
            }
            if self.state.text_select_message_id.is_some() {
                self.clear_message_text_select();
                return Task::none();
            }
            if self.state.composer.show_emoji_picker || self.state.composer.show_to_picker {
                self.state.composer.show_emoji_picker = false;
                self.state.composer.show_to_picker = false;
                return operation::focus(self.state.composer.editor_id.clone());
            }
            if self.state.composer.mention_query.is_some() {
                self.state.composer.mention_query = None;
                self.state.composer.mention_candidates.clear();
                self.state.composer.mention_selected_index = 0;
                return operation::focus(self.state.composer.editor_id.clone());
            }
            if self.state.composer.expanded {
                self.state.composer.expanded = false;
                return operation::focus(self.state.composer.editor_id.clone());
            }
            return Task::none();
        }

        let ctrl = modifiers.control();
        let meta = modifiers.logo();
        let shift = modifiers.shift();
        let alt = modifiers.alt();
        let cmd = modifiers.command();

        // macOS `Cmd+Q` quits cleanly in EVERY state (including Login view & any open modal).
        if let Some(ref kn) = key_name {
            if match_builtin_shortcut(cmd, shift, alt, kn, &self.state.active_modal)
                == Some(BuiltinShortcutAction::QuitApp)
            {
                self.shutdown_cleanly();
                return iced::exit();
            }
        }

        // Only evaluate workspace shortcuts when authenticated and no blocking modal is open
        if self.state.auth != AuthState::Authenticated && !self.state.offline_preview_mode {
            return Task::none();
        }

        if let Some(ref kn) = key_name {
            // Built-in desktop app shortcuts (Quit on macOS, Zoom, Shortcuts Guide, Global Search, Settings, Refresh, Navigation, Expand Composer)
            if let Some(builtin) =
                match_builtin_shortcut(cmd, shift, alt, kn, &self.state.active_modal)
            {
                return match builtin {
                    BuiltinShortcutAction::QuitApp => {
                        self.shutdown_cleanly();
                        iced::exit()
                    }
                    BuiltinShortcutAction::ZoomIn => self.adjust_zoom(ZOOM_STEP),
                    BuiltinShortcutAction::ZoomOut => self.adjust_zoom(-ZOOM_STEP),
                    BuiltinShortcutAction::ZoomReset => self.set_zoom(1.0),
                    BuiltinShortcutAction::ToggleShortcutsGuide => {
                        self.handle_ui_message(UiMessage::OpenShortcutsGuideModal)
                    }
                    BuiltinShortcutAction::ToggleGlobalSearch => {
                        if matches!(self.state.active_modal, ActiveModal::GlobalSearch(_)) {
                            self.handle_ui_message(UiMessage::CloseModal)
                        } else {
                            self.handle_ui_message(UiMessage::OpenGlobalSearch)
                        }
                    }
                    BuiltinShortcutAction::ToggleSettings => {
                        if matches!(self.state.active_modal, ActiveModal::Settings(_)) {
                            self.handle_ui_message(UiMessage::CloseModal)
                        } else {
                            self.handle_ui_message(UiMessage::OpenSettingsModal(
                                SettingsTab::General,
                            ))
                        }
                    }
                    BuiltinShortcutAction::RefreshAll => {
                        self.handle_ui_message(UiMessage::RefreshAllData)
                    }
                    BuiltinShortcutAction::NavigateBack => {
                        self.handle_ui_message(UiMessage::NavigateBack)
                    }
                    BuiltinShortcutAction::NavigateForward => {
                        self.handle_ui_message(UiMessage::NavigateForward)
                    }
                    BuiltinShortcutAction::ToggleComposerExpanded => {
                        self.handle_ui_message(UiMessage::ToggleComposerExpanded)
                    }
                };
            }

            // User-customizable THK Toolkit shortcuts (when no modal is active)
            if matches!(self.state.active_modal, ActiveModal::None) {
                let map = ShortcutMap::from_legacy_map(&self.state.config.custom_shortcuts);
                if let Some(action) = map.find_match(ctrl, meta, shift, alt, kn) {
                    let tool = match action {
                        ShortcutAction::Info => ToolbarButtonKind::Info,
                        ShortcutAction::InfoTitle => ToolbarButtonKind::Title,
                        ShortcutAction::Code => ToolbarButtonKind::Code,
                        ShortcutAction::Hr => ToolbarButtonKind::Hr,
                        ShortcutAction::Leave => ToolbarButtonKind::QuickLeave,
                        ShortcutAction::Preview => ToolbarButtonKind::Preview,
                        ShortcutAction::PullRequest => ToolbarButtonKind::Pr,
                        ShortcutAction::Files => ToolbarButtonKind::Files,
                        ShortcutAction::TranslatePage => ToolbarButtonKind::Translate,
                    };
                    return self.apply_composer_toolbar_tool(tool);
                }
            }
        }

        Task::none()
    }

    // ========================================================================
    // Internal Helpers (InitLoad, Rooms, Composer, Folders, Storage, Media, OS)
    // ========================================================================

    fn rebind_media_cache(&mut self, http_client: reqwest::Client) {
        let media_dir = AppConfig::data_dir().join("media_cache");
        if let Some(ref mut store) = self.storage {
            if let Ok(media) = crate::storage::MediaCache::with_config_and_client(
                crate::storage::MediaCacheConfig::in_dir(&media_dir),
                http_client,
            ) {
                store.media = media;
            }
        } else if let Ok(store) =
            LocalStorage::open_in_dir_with_client(AppConfig::data_dir(), http_client)
        {
            self.storage = Some(store);
        }
    }

    fn apply_warm_cache(&mut self, snap: WarmCacheSnapshot) -> Task<AppMsg> {
        if !snap.rooms.is_empty() {
            self.state.has_cached_preview = true;
        }
        if self.state.auth == AuthState::Authenticated {
            return Task::none();
        }
        let base_url = self.state.host_url.clone();
        if let Some(me) = snap.my_profile {
            self.state.my_profile = Some(api_account_to_ui(me, &base_url));
            self.seed_known_account_from_profile();
        }
        for c in &snap.contacts {
            self.upsert_known_account(c);
        }
        self.state.contacts = snap
            .contacts
            .into_iter()
            .map(|c| api_contact_to_ui(c, &base_url))
            .collect();
        self.state.rooms = snap
            .rooms
            .into_iter()
            .enumerate()
            .map(|(idx, r)| self.api_room_to_ui(r, idx))
            .collect();
        self.seed_room_members_from_rooms();
        self.state.categories = snap
            .categories
            .into_iter()
            .map(|c| CategoryRecord {
                id: c.id,
                name: c.name,
                room_ids: c.room_ids,
            })
            .collect();
        if let Some(fp) = snap.folder_prefs {
            if self.state.config.folder_prefs.parents.is_empty()
                && self.state.config.folder_prefs.order.is_empty()
            {
                self.state.config.folder_prefs = fp;
            }
        }
        self.state.selected_category_id = None;
        self.state.composer.drafts_by_room = snap.drafts;
        self.state.rebuild_folder_tree();
        self.state.recompute_badge_counts();
        if self.state.active_room_id.is_none() {
            let room_id = snap
                .last_room_id
                .filter(|id| self.state.rooms.iter().any(|r| r.room_id == *id))
                .or_else(|| self.state.rooms.first().map(|r| r.room_id));
            self.state.set_composer_room(room_id);
        }

        let mut tasks = Vec::new();
        if let Some(ref me) = self.state.my_profile {
            if !me.avatar_url.is_empty() {
                tasks.push(self.fetch_media_urls(vec![me.avatar_url.clone()]));
            }
        }
        let room_avatars = select_priority_room_avatars(
            &self.state.rooms,
            self.state.active_room_id,
            usize::MAX,
        );
        if !room_avatars.is_empty() {
            tasks.push(self.fetch_room_avatar_candidates(room_avatars));
        }
        let contact_avatars: Vec<String> = self
            .state
            .contacts
            .iter()
            .filter(|c| !c.avatar_url.is_empty())
            .map(|c| c.avatar_url.clone())
            .collect();
        if !contact_avatars.is_empty() {
            tasks.push(self.fetch_media_urls(contact_avatars));
        }
        Task::batch(tasks)
    }

    fn fetch_init_load(&self) -> Task<AppMsg> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        Task::perform(
            async move { client.init_load().await.map(Box::new) },
            AppMsg::InitLoadRaw,
        )
    }

    fn apply_init_load(&mut self, data: InitLoadData) -> Task<AppMsg> {
        let mut sync_cfg = SyncConfig::from_init_load(&data);
        let base_url = self.state.host_url.clone();

        self.state.auth = AuthState::Authenticated;
        self.state.offline_preview_mode = false;
        self.state.my_profile = Some(api_account_to_ui(data.my_profile.clone(), &base_url));
        self.seed_known_account_from_profile();
        self.api_contacts = data.contacts.clone();
        for c in data.contacts.values() {
            self.upsert_known_account(c);
        }
        for acc in data.accounts.values() {
            self.upsert_known_account(acc);
        }

        let my_id_str = data.my_id.to_string();
        if let Some(ref store) = self.storage {
            if let Ok(stored_fp) = store.db.load_folder_prefs(&my_id_str) {
                if !stored_fp.parents.is_empty() || !stored_fp.order.is_empty() {
                    self.state.config.folder_prefs = stored_fp;
                }
            }
        }

        let mut contacts_vec: Vec<Contact> = data.contacts.values().cloned().collect();
        contacts_vec.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        self.state.contacts = contacts_vec
            .iter()
            .cloned()
            .map(|c| api_contact_to_ui(c, &base_url))
            .collect();

        let ui_rooms: Vec<RoomItem> = data
            .rooms
            .iter()
            .enumerate()
            .map(|(i, r)| self.api_room_to_ui(r.clone(), i))
            .collect();
        self.state.rooms = ui_rooms;
        // Immediately seed `room_members` for EVERY room from `member_ids` + `member_roles` + `known_accounts`
        // so `@` mentions & room info work instantaneously before `get_room_members` finishes.
        self.seed_room_members_from_rooms();

        self.state.categories = data
            .categories
            .iter()
            .map(|c| CategoryRecord {
                id: c.id.clone(),
                name: c.name.clone(),
                room_ids: c.room_ids.clone(),
            })
            .collect();
        if let Some(ref sel_cat) = self.state.selected_category_id {
            if !self.state.categories.iter().any(|c| c.id == *sel_cat) {
                self.state.selected_category_id = None;
            }
        }

        // Populate initial tasks grouped by room
        self.state.tasks_by_room.clear();
        for t in data.tasks {
            let ui_t = self.api_task_to_ui(t);
            self.state
                .tasks_by_room
                .entry(ui_t.room_id)
                .or_default()
                .push(ui_t);
        }

        // Seed initial bookmarks from `init_load` (when present)
        if !data.bookmarks.is_empty() {
            self.state.bookmarks = data
                .bookmarks
                .into_iter()
                .map(|b| self.api_bookmark_to_ui(b))
                .collect();
        }

        self.state.rebuild_folder_tree();
        self.state.recompute_badge_counts();
        self.sync_os_badges();

        // Persist snapshot into redb cache in background
        if let Some(ref store) = self.storage {
            let db = store.db.clone();
            let my_profile = data.my_profile.clone();
            let rooms = data.rooms.clone();
            let categories = data.categories.clone();
            let host = self.state.host_url.clone();
            let account_id_str = my_id_str.clone();
            tokio::spawn(async move {
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = db.set_meta(crate::storage::META_LAST_ACCOUNT_ID, &account_id_str);
                    let _ = db.set_meta(crate::storage::META_LAST_HOST, &host);
                    let _ = db.set_meta_json(crate::storage::META_MY_PROFILE, &my_profile);
                    let _ = db.replace_rooms(rooms.iter().map(|r| (r.room_id, r)));
                    let _ = db.replace_contacts(contacts_vec.iter().map(|c| (c.account_id, c)));
                    let _ = db.replace_categories(categories.iter().map(|c| (c.id.as_str(), c)));
                })
                .await;
            });
        }

        // Start (or restart) background Realtime Sync Engine with initial active room pre-seeded
        // so the very first sync tick already knows which room is open!
        sync_cfg.active_room_id = self
            .pending_jump_target
            .as_ref()
            .map(|(rid, _)| *rid)
            .or_else(|| {
                self.state
                    .active_room_id
                    .filter(|id| self.state.rooms.iter().any(|r| r.room_id == *id))
            })
            .or_else(|| self.pick_default_room_id());
        if let Some(mut old) = self.sync_handle.take() {
            old.stop();
        }
        if let Some(ref client) = self.client {
            self.state.sync_status = SyncStatus::Connecting;
            self.sync_handle = Some(RealtimeSyncHandle::start_with_sender(
                client.clone(),
                sync_cfg,
                self.sync_tx.clone(),
            ));
        }

        let mut tasks: Vec<Task<AppMsg>> = Vec::new();

        // Fetch my profile avatar + ALL room icons (in priority order) + ALL contacts & known accounts
        // so every Group and User ("Người dùng khác") always displays its real avatar.
        if let Some(ref me) = self.state.my_profile {
            if !me.avatar_url.is_empty() {
                tasks.push(self.fetch_media_urls(vec![me.avatar_url.clone()]));
            }
        }
        let room_avatars = select_priority_room_avatars(
            &self.state.rooms,
            self.state.active_room_id,
            usize::MAX,
        );
        if !room_avatars.is_empty() {
            tasks.push(self.fetch_room_avatar_candidates(room_avatars));
        }
        let mut user_avatars: Vec<String> = self
            .state
            .contacts
            .iter()
            .filter(|c| !c.avatar_url.is_empty())
            .map(|c| c.avatar_url.clone())
            .collect();
        for acc in self.state.known_accounts.values() {
            if !acc.avatar_url.is_empty() {
                user_avatars.push(acc.avatar_url.clone());
            }
        }
        if !user_avatars.is_empty() {
            tasks.push(self.fetch_media_urls(user_avatars));
        }

        // Prefetch the 6 official quick reaction animated GIFs so the hover bar animates immediately.
        let quick_anim_filenames = state::QUICK_REACTIONS
            .iter()
            .filter_map(|&(key, _, _)| bbcode::emoticon_asset_filename_for_reaction(key));
        tasks.push(self.fetch_animated_emoticons_by_filenames(quick_anim_filenames));

        // Load incoming contact requests in background
        if let Some(client) = self.client.clone() {
            tasks.push(Task::perform(
                async move {
                    let reqs = client.get_contact_requests().await;
                    (Err(ApiError::InvalidInput("skip".into())), reqs)
                },
                |(contacts, requests)| AppMsg::ContactsRefreshed { contacts, requests },
            ));
        }

        // Fallback: if `init_load.php` returned no categories, probe dedicated category endpoints in background
        if self.state.categories.is_empty() {
            if let Some(client) = self.client.clone() {
                tasks.push(Task::perform(
                    async move { client.get_categories().await },
                    AppMsg::CategoriesFallbackLoaded,
                ));
            }
        }

        // Pre-fetch authoritative My Tasks & Bookmarks in background so the header My Tasks badge
        // reflects `load_my_task.php` immediately (instead of stale `room.mytask_num` sums).
        tasks.push(self.fetch_tasks_and_bookmarks());
        self.sync_mcp_snapshot();

        // Handle pending notification jump or auto-select initial room (pinned -> mention -> unread -> server order)
        if let Some((target_rid, target_mid)) = self.pending_jump_target.take() {
            tasks.push(self.select_room(target_rid, target_mid));
        } else if let Some(rid) = self
            .state
            .active_room_id
            .filter(|id| self.state.rooms.iter().any(|r| r.room_id == *id))
            .or_else(|| self.pick_default_room_id())
        {
            tasks.push(self.select_room(rid, None));
        }

        Task::batch(tasks)
    }

    fn select_room(&mut self, room_id: u64, jump_message_id: Option<String>) -> Task<AppMsg> {
        self.select_room_internal(room_id, jump_message_id, true)
    }

    fn clear_message_text_select(&mut self) {
        self.state.text_select_message_id = None;
        self.state.text_select_room_id = None;
        self.state.text_select_content = text_editor::Content::new();
        self.state.text_select_snippet.clear();
    }

    fn record_recent_room(&mut self, room_id: u64) {
        self.recent_room_order.retain(|&id| id != room_id);
        self.recent_room_order.insert(0, room_id);
        if self.recent_room_order.len() > 32 {
            self.recent_room_order.truncate(32);
        }
    }

    fn trim_inactive_room_caches(&mut self) {
        trim_inactive_room_caches_state(&mut self.state, &self.recent_room_order);
    }

    fn trim_memory_for_background(&mut self) {
        self.trim_inactive_room_caches();
        // Drop large inline chat thumbnails on hide-to-tray while keeping ALL group & user avatars resident!
        self.state.trim_inline_media_handles(0, 0);
        if let Some(ref store) = self.storage {
            store.media.trim_memory();
        }
        crate::taskbar::trim_process_working_set();
    }

    fn scroll_timeline_to_message(&mut self, room_id: u64, target_mid: &str) -> Option<Task<AppMsg>> {
        if self.state.active_room_id != Some(room_id) {
            return None;
        }
        let (idx, total) = {
            let msgs = self.state.messages_by_room.get(&room_id)?;
            let idx = msgs.iter().position(|m| m.message_id == target_mid)?;
            (idx, msgs.len())
        };
        let min_window = total.saturating_sub(idx).saturating_add(15).max(35);
        if self.state.timeline_visible_window < min_window {
            self.state.timeline_visible_window = min_window.min(total.max(35));
        }
        let target_y = compute_jump_relative_y(idx, total, self.state.timeline_visible_window);
        self.state.timeline_scrolled_up = target_y > 0.05;
        let mid_owned = target_mid.to_string();
        self.state.highlighted_message_id = Some(mid_owned.clone());
        let snap = operation::snap_to(
            self.state.timeline_scroll_id.clone(),
            scrollable::RelativeOffset {
                x: None,
                y: Some(target_y),
            },
        );
        let clear_timer = Task::perform(
            async move {
                tokio::time::sleep(Duration::from_secs(4)).await;
            },
            move |_| AppMsg::Ui(UiMessage::ClearHighlightMessage(mid_owned)),
        );
        Some(Task::batch([snap, clear_timer]))
    }

    fn select_room_internal(
        &mut self,
        room_id: u64,
        jump_message_id: Option<String>,
        record_history: bool,
    ) -> Task<AppMsg> {
        if !is_room_accessible_for_navigation(&self.state.rooms, room_id) {
            return self.toast(
                "Liên kết không hợp lệ hoặc phòng chat không tồn tại / bạn không có quyền truy cập.",
                ToastKind::Error,
            );
        }
        let prev_room = self.state.active_room_id;
        // Keep the 2-tab sidebar aligned with the selected room so direct chats / notifications /
        // search jumps immediately highlight the active room in its owning tab.
        if let Some(rt) = self
            .state
            .rooms
            .iter()
            .find(|r| r.room_id == room_id)
            .map(|r| r.room_type)
        {
            self.state.sidebar_tab = match rt {
                RoomType::Group => SidebarTab::Group,
                RoomType::Direct | RoomType::My => SidebarTab::User,
            };
        }

        // Fast-path: jumping to a specific message inside the ALREADY active room!
        // Preserves composer draft and avoids clobbering older jumped history with a latest-50 fetch.
        if prev_room == Some(room_id) {
            if let Some(mid) = jump_message_id {
                self.clear_message_text_select();
                if let Some(task) = self.scroll_timeline_to_message(room_id, &mid) {
                    self.pending_jump_message = None;
                    return task;
                }
                self.pending_jump_message = Some((room_id, mid.clone()));
                self.state.highlighted_message_id = Some(mid.clone());
                if let Some(client) = self.client.clone() {
                    let target_for_msg = mid.clone();
                    return Task::perform(
                        async move { client.load_chat_around(room_id, &mid, 40).await },
                        move |result| AppMsg::RoomMessagesJumpRaw {
                            room_id,
                            target_message_id: target_for_msg,
                            result,
                        },
                    );
                }
                return Task::none();
            }
        }

        if record_history && prev_room != Some(room_id) {
            if let Some(prev) = prev_room {
                self.state.room_history_back.push(prev);
                if self.state.room_history_back.len() > 30 {
                    self.state.room_history_back.remove(0);
                }
                self.state.room_history_forward.clear();
            }
        }

        // Save current room draft before switching
        if let Some(prev) = prev_room {
            if prev != room_id && self.state.composer.editing_message.is_none() {
                let text_val = self.state.composer.content.text();
                if text_val.is_empty() {
                    self.state.composer.drafts_by_room.remove(&prev);
                } else {
                    self.state
                        .composer
                        .drafts_by_room
                        .insert(prev, text_val.clone());
                }
                self.persist_draft_async(prev, text_val);
            }
        }

        self.clear_message_text_select();
        self.pending_jump_message = None;
        self.state.open_folder_menu_id = None;
        self.state.web_category_dropdown_open = false;
        self.state.composer_plugins_open = false;
        self.state.message_plugin_menu_id = None;
        self.state.set_composer_room(Some(room_id));
        self.sync_mcp_snapshot();
        self.record_recent_room(room_id);
        self.trim_inactive_room_caches();
        self.state.timeline_scrolled_up = false;
        self.state.timeline_visible_window = 35;
        self.state.last_timeline_scroll_at = None;
        self.state.last_timeline_scroll_y = None;
        self.last_load_older_at = None;
        self.state.hovered_message_id = None;
        self.seed_room_members_for_room(room_id);
        self.state.reaction_picker_message_id = None;
        self.state.room_info.editing_description = false;
        self.state.room_info.description_expanded = false;
        self.state.room_info.tasks_loading = self.client.is_some();
        self.state.room_info.tasks_visible_limit = 20;
        self.state.composer.editing_message = None;
        self.state.composer.expanded = false;
        self.state.composer.show_emoji_picker = false;
        self.state.composer.show_to_picker = false;
        self.state.composer.mention_query = None;
        self.state.composer.mention_candidates.clear();

        // Restore saved draft for target room
        let next_draft = self
            .state
            .composer
            .drafts_by_room
            .get(&room_id)
            .cloned()
            .unwrap_or_default();
        self.state.composer.content = text_editor::Content::with_text(&next_draft);

        // Save last active room ID in local db
        if let Some(ref store) = self.storage {
            let db = store.db.clone();
            let rid_str = room_id.to_string();
            let _ = db.set_meta(crate::storage::META_LAST_ROOM_ID, &rid_str);
            // Warm-load cached room messages immediately if not in memory yet
            if !self.state.messages_by_room.contains_key(&room_id) {
                if let Ok(cached_msgs) = db.load_room_messages::<Message>(room_id) {
                    if !cached_msgs.is_empty() {
                        let ui_msgs: Vec<ChatMessage> = cached_msgs
                            .into_iter()
                            .map(|m| self.api_message_to_ui(m))
                            .collect();
                        self.state.messages_by_room.insert(room_id, ui_msgs);
                    }
                }
            }
        }

        // Notify realtime sync of active room
        if let Some(ref handle) = self.sync_handle {
            handle.set_active_room(Some(room_id));
        }

        let mut tasks = vec![self.fetch_room_data(room_id)];

        // Fetch room avatar (with group CDN fallbacks) + cached messages' avatars/inline media + missing accounts
        if let Some((icon_url, is_group)) = self
            .state
            .rooms
            .iter()
            .find(|r| r.room_id == room_id)
            .map(|r| (r.icon_url.clone(), r.room_type == RoomType::Group))
            .filter(|(u, _)| !u.is_empty())
        {
            tasks.push(self.fetch_room_avatar_candidates(vec![(icon_url, is_group)]));
        }
        let cached_msgs = self
            .state
            .messages_by_room
            .get(&room_id)
            .cloned()
            .unwrap_or_default();
        if !cached_msgs.is_empty() {
            tasks.push(self.fetch_messages_media(room_id, &cached_msgs));
        }
        let missing_accounts = self.collect_missing_account_ids_for_room(room_id, &cached_msgs);
        if !missing_accounts.is_empty() {
            tasks.push(self.fetch_missing_accounts(missing_accounts));
        }

        // Capture initial unread count BEFORE `MarkRoomRead` clears it so the timeline can place
        // the Chatwork red "Tin nhắn chưa đọc" divider on the exact first unread message.
        let initial_unread = self
            .state
            .rooms
            .iter()
            .find(|r| r.room_id == room_id)
            .map(|r| r.unread_num)
            .unwrap_or(0);
        if initial_unread > 0 {
            self.pending_unread_counts.insert(room_id, initial_unread);
            self.state.unread_divider_message_id =
                compute_unread_divider_message_id(&cached_msgs, initial_unread);
            if !cached_msgs.is_empty() {
                let needed = (initial_unread as usize)
                    .saturating_add(8)
                    .min(cached_msgs.len())
                    .min(80);
                self.state.timeline_visible_window = self.state.timeline_visible_window.max(needed);
            }
        } else {
            self.pending_unread_counts.remove(&room_id);
            self.state.unread_divider_message_id = None;
        }

        // Clear unread badge on active room if window focused and we already have a last message id
        let had_unread = initial_unread > 0;
        let has_cached_last = !cached_msgs.is_empty();
        if had_unread && self.state.window_focused && !self.window_hidden && has_cached_last {
            tasks.push(self.handle_ui_message(UiMessage::MarkRoomRead(room_id)));
        }

        if let Some(mid) = jump_message_id {
            if let Some(jump_task) = self.scroll_timeline_to_message(room_id, &mid) {
                tasks.push(jump_task);
            } else {
                self.pending_jump_message = Some((room_id, mid.clone()));
                self.state.highlighted_message_id = Some(mid.clone());
                if let Some(client) = self.client.clone() {
                    let target_for_msg = mid.clone();
                    tasks.push(Task::perform(
                        async move { client.load_chat_around(room_id, &mid, 40).await },
                        move |result| AppMsg::RoomMessagesJumpRaw {
                            room_id,
                            target_message_id: target_for_msg,
                            result,
                        },
                    ));
                }
            }
        } else {
            tasks.push(snap_timeline_to_latest(&self.state.timeline_scroll_id));
        }

        Task::batch(tasks)
    }

    fn fetch_room_data(&mut self, room_id: u64) -> Task<AppMsg> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        self.state.loading_room_messages = true;
        self.state.room_messages_error.remove(&room_id);
        let contacts = self.api_contacts.clone();
        let contacts_files = self.api_contacts.clone();

        let c1 = client.clone();
        let t_msgs = Task::perform(
            async move { c1.load_chat(room_id, None, None, 50).await },
            move |result| AppMsg::RoomMessagesRaw {
                room_id,
                older: false,
                result,
            },
        );

        let (fallback_member_ids, fallback_roles): (Vec<u64>, HashMap<u64, ApiRoomRole>) = self
            .state
            .rooms
            .iter()
            .find(|r| r.room_id == room_id)
            .map(|r| {
                let roles = r
                    .member_roles
                    .iter()
                    .map(|(&aid, &role)| (aid, ui_role_to_api(role)))
                    .collect();
                (r.member_ids.clone(), roles)
            })
            .unwrap_or_default();

        let c2 = client.clone();
        self.members_fetch_inflight.insert(room_id);
        let t_members = Task::perform(
            async move {
                c2.get_room_members_with_fallback(
                    room_id,
                    Some(&contacts),
                    &fallback_member_ids,
                    if fallback_roles.is_empty() {
                        None
                    } else {
                        Some(&fallback_roles)
                    },
                )
                .await
            },
            move |result| AppMsg::RoomMembersRaw { room_id, result },
        );

        let c3 = client.clone();
        let t_tasks = Task::perform(
            async move { c3.get_room_tasks(room_id).await },
            move |result| AppMsg::RoomTasksRaw { room_id, result },
        );

        let t_files = Task::perform(
            async move { client.list_room_files(room_id, Some(&contacts_files)).await },
            move |result| AppMsg::RoomFilesRaw { room_id, result },
        );

        Task::batch([t_msgs, t_members, t_tasks, t_files])
    }

    fn ensure_room_members_loaded(&mut self, room_id: u64) -> Task<AppMsg> {
        let existing = self.state.members_for_room(room_id);
        let has_hydrated = !existing.is_empty()
            && existing
                .iter()
                .all(|m| !m.name.trim().is_empty() && !m.name.starts_with("User #"));
        if has_hydrated || self.members_fetch_inflight.contains(&room_id) {
            return Task::none();
        }
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        self.members_fetch_inflight.insert(room_id);
        let contacts = self.api_contacts.clone();
        let (fallback_member_ids, fallback_roles): (Vec<u64>, HashMap<u64, ApiRoomRole>) = self
            .state
            .rooms
            .iter()
            .find(|r| r.room_id == room_id)
            .map(|r| {
                let roles = r
                    .member_roles
                    .iter()
                    .map(|(&aid, &role)| (aid, ui_role_to_api(role)))
                    .collect();
                (r.member_ids.clone(), roles)
            })
            .unwrap_or_default();
        Task::perform(
            async move {
                client
                    .get_room_members_with_fallback(
                        room_id,
                        Some(&contacts),
                        &fallback_member_ids,
                        if fallback_roles.is_empty() {
                            None
                        } else {
                            Some(&fallback_roles)
                        },
                    )
                    .await
            },
            move |result| AppMsg::RoomMembersRaw { room_id, result },
        )
    }

    fn fetch_room_files(&self, room_id: u64) -> Task<AppMsg> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        let contacts = self.api_contacts.clone();
        Task::perform(
            async move { client.list_room_files(room_id, Some(&contacts)).await },
            move |result| AppMsg::RoomFilesRaw { room_id, result },
        )
    }

    fn handle_room_messages_raw(
        &mut self,
        room_id: u64,
        older: bool,
        result: Result<LoadChatResponse, ApiError>,
    ) -> Task<AppMsg> {
        if older {
            self.state.loading_older_messages = false;
        } else {
            self.state.loading_room_messages = false;
        }

        match result {
            Ok(resp) => {
                self.state.room_messages_error.remove(&room_id);
                if let Some(desc) = resp.description {
                    if let Some(room) = self.state.rooms.iter_mut().find(|r| r.room_id == room_id) {
                        room.description = desc;
                    }
                }
                if !older {
                    self.state.has_more_older.insert(room_id, resp.has_more_older);
                }

                // Hydrate `known_accounts` and `room_members` from inline `load_chat` accounts/members first!
                let base_url = self.state.host_url.clone();
                let mut account_avatar_urls: Vec<String> = Vec::new();
                for acc in &resp.accounts {
                    if let Some(url) = self.upsert_known_account(acc) {
                        account_avatar_urls.push(url);
                    }
                }
                if !resp.members.is_empty() {
                    let ui_members: Vec<RoomMember> = resp
                        .members
                        .into_iter()
                        .map(|raw_m| api_member_to_ui(raw_m, &base_url))
                        .collect();
                    self.sync_room_roles_from_members(room_id, &ui_members);
                    for ui_m in &ui_members {
                        if !ui_m.avatar_url.is_empty() {
                            account_avatar_urls.push(ui_m.avatar_url.clone());
                        }
                        self.upsert_known_account_from_member(ui_m);
                    }
                    let entry_members = self.state.room_members.entry(room_id).or_default();
                    for ui_m in ui_members {
                        if let Some(ex) = entry_members
                            .iter_mut()
                            .find(|m| m.account_id == ui_m.account_id)
                        {
                            if !ui_m.name.trim().is_empty() && !ui_m.name.starts_with("User #") {
                                ex.name = ui_m.name;
                            }
                            if !ui_m.avatar_url.trim().is_empty() {
                                ex.avatar_url = ui_m.avatar_url;
                            }
                            ex.role = ui_m.role;
                        } else {
                            entry_members.push(ui_m);
                        }
                    }
                }

                // Merge inline file metadata returned directly by `load_chat.php?file=1`
                let mut image_file_ids: Vec<(u64, Option<String>)> = Vec::new();
                if !resp.files.is_empty() {
                    let ui_files: Vec<FileItem> = resp
                        .files
                        .into_iter()
                        .map(|f| self.api_file_to_ui(f))
                        .collect();
                    image_file_ids.extend(
                        ui_files
                            .iter()
                            .filter(|f| {
                                f.category == FileCategory::Images
                                    || f.thumbnail_url.as_deref().is_some_and(|u| !u.is_empty())
                            })
                            .map(|f| (f.file_id, Some(f.filename.clone()))),
                    );
                    self.merge_room_files(room_id, ui_files);
                }

                let incoming: Vec<ChatMessage> = resp
                    .messages
                    .into_iter()
                    .map(|m| self.api_message_to_ui(m))
                    .collect();

                let media_snapshot = incoming.clone();

                let has_active_jump_for_room = self
                    .pending_jump_message
                    .as_ref()
                    .is_some_and(|(rid, _)| *rid == room_id)
                    || (self.state.active_room_id == Some(room_id)
                        && self.state.highlighted_message_id.is_some());

                let entry = self.state.messages_by_room.entry(room_id).or_default();
                if older {
                    let prev_len = entry.len();
                    let mut by_id: HashMap<String, ChatMessage> = entry
                        .drain(..)
                        .map(|m| (m.message_id.clone(), m))
                        .collect();
                    for m in incoming {
                        by_id.insert(m.message_id.clone(), m);
                    }
                    *entry = by_id.into_values().collect();
                    entry.sort_by_key(|m| (m.send_time, m.message_id.parse::<u64>().unwrap_or(0)));
                    let added_count = entry.len().saturating_sub(prev_len);
                    if added_count == 0 {
                        self.state.has_more_older.insert(room_id, false);
                    } else {
                        self.state.has_more_older.insert(room_id, true);
                        if self.state.active_room_id == Some(room_id) {
                            self.state.timeline_visible_window =
                                self.state.timeline_visible_window.saturating_add(added_count);
                        }
                    }
                } else if has_active_jump_for_room {
                    // Merge instead of overwriting so a concurrent `load_chat_around` jump window is preserved.
                    let mut by_id: HashMap<String, ChatMessage> = entry
                        .drain(..)
                        .map(|m| (m.message_id.clone(), m))
                        .collect();
                    for m in incoming {
                        by_id.insert(m.message_id.clone(), m);
                    }
                    *entry = by_id.into_values().collect();
                    entry.sort_by_key(|m| (m.send_time, m.message_id.parse::<u64>().unwrap_or(0)));
                } else {
                    let pending_inflight: Vec<ChatMessage> = entry
                        .iter()
                        .filter(|m| is_pending_message_id(&m.message_id))
                        .filter(|p| {
                            !incoming
                                .iter()
                                .any(|m| m.account_id == p.account_id && m.body == p.body)
                        })
                        .cloned()
                        .collect();
                    *entry = incoming;
                    entry.extend(pending_inflight);
                    sort_room_messages(entry);
                }

                self.persist_room_messages_async(room_id);
                self.sync_mcp_snapshot();

                let mut tasks = Vec::new();
                if !account_avatar_urls.is_empty() {
                    tasks.push(self.fetch_media_urls(account_avatar_urls));
                }
                tasks.push(self.fetch_messages_media(room_id, &media_snapshot));
                if !image_file_ids.is_empty() {
                    tasks.push(self.fetch_inline_file_media(room_id, image_file_ids));
                }
                let missing_accounts =
                    self.collect_missing_account_ids_for_room(room_id, &media_snapshot);
                if !missing_accounts.is_empty() {
                    tasks.push(self.fetch_missing_accounts(missing_accounts));
                }
                self.refresh_mention_candidates();
                if !older && self.state.active_room_id == Some(room_id) {
                    let unread_for_divider = self
                        .pending_unread_counts
                        .remove(&room_id)
                        .unwrap_or_else(|| {
                            self.state
                                .rooms
                                .iter()
                                .find(|r| r.room_id == room_id)
                                .map(|r| r.unread_num)
                                .unwrap_or(0)
                        });
                    if unread_for_divider > 0 {
                        let (divider_id, msgs_len) = {
                            let msgs = self.state.active_messages();
                            (
                                compute_unread_divider_message_id(msgs, unread_for_divider),
                                msgs.len(),
                            )
                        };
                        self.state.unread_divider_message_id = divider_id;
                        let needed = (unread_for_divider as usize)
                            .saturating_add(8)
                            .min(msgs_len)
                            .min(80);
                        self.state.timeline_visible_window =
                            self.state.timeline_visible_window.max(needed);
                    } else {
                        self.state.unread_divider_message_id = None;
                    }

                    let still_unread = self
                        .state
                        .rooms
                        .iter()
                        .find(|r| r.room_id == room_id)
                        .is_some_and(|r| r.unread_num > 0);
                    if still_unread && self.state.window_focused && !self.window_hidden {
                        tasks.push(self.handle_ui_message(UiMessage::MarkRoomRead(room_id)));
                    }
                    if let Some((jump_rid, jump_mid)) = self.pending_jump_message.clone() {
                        if jump_rid == room_id {
                            if let Some(jump_task) =
                                self.scroll_timeline_to_message(room_id, &jump_mid)
                            {
                                self.pending_jump_message = None;
                                tasks.push(jump_task);
                            }
                        }
                    } else if self.state.highlighted_message_id.is_none() {
                        tasks.push(snap_timeline_to_latest(&self.state.timeline_scroll_id));
                    }
                    if self.state.full_page_translate.active {
                        let msgs = self.state.active_messages().to_vec();
                        tasks.push(self.spawn_full_page_translate_for(&msgs));
                    }
                }
                Task::batch(tasks)
            }
            Err(err) => {
                warn!("load_chat(room_id={room_id}, older={older}) failed: {err}");
                if older {
                    if err.is_session_expired() {
                        self.transition_session_expired(err.to_string());
                        Task::none()
                    } else {
                        self.toast(
                            format!("Không thể tải thêm tin nhắn cũ: {err}"),
                            ToastKind::Warning,
                        )
                    }
                } else {
                    self.state
                        .room_messages_error
                        .insert(room_id, err.to_string());
                    self.handle_api_error(&format!("Tải tin nhắn phòng #{room_id} thất bại"), err)
                }
            }
        }
    }

    fn merge_jump_load_response(
        &mut self,
        room_id: u64,
        resp: LoadChatResponse,
    ) -> Vec<Task<AppMsg>> {
        if let Some(desc) = resp.description {
            if let Some(room) = self.state.rooms.iter_mut().find(|r| r.room_id == room_id) {
                room.description = desc;
            }
        }
        let base_url = self.state.host_url.clone();
        let mut account_avatar_urls: Vec<String> = Vec::new();
        for acc in &resp.accounts {
            if let Some(url) = self.upsert_known_account(acc) {
                account_avatar_urls.push(url);
            }
        }
        if !resp.members.is_empty() {
            let ui_members: Vec<RoomMember> = resp
                .members
                .into_iter()
                .map(|raw_m| api_member_to_ui(raw_m, &base_url))
                .collect();
            self.sync_room_roles_from_members(room_id, &ui_members);
            for ui_m in &ui_members {
                if !ui_m.avatar_url.is_empty() {
                    account_avatar_urls.push(ui_m.avatar_url.clone());
                }
                self.upsert_known_account_from_member(ui_m);
            }
            let entry_members = self.state.room_members.entry(room_id).or_default();
            for ui_m in ui_members {
                if let Some(ex) = entry_members
                    .iter_mut()
                    .find(|m| m.account_id == ui_m.account_id)
                {
                    if !ui_m.name.trim().is_empty() && !ui_m.name.starts_with("User #") {
                        ex.name = ui_m.name;
                    }
                    if !ui_m.avatar_url.trim().is_empty() {
                        ex.avatar_url = ui_m.avatar_url;
                    }
                    ex.role = ui_m.role;
                } else {
                    entry_members.push(ui_m);
                }
            }
        }
        let mut image_file_ids: Vec<(u64, Option<String>)> = Vec::new();
        if !resp.files.is_empty() {
            let ui_files: Vec<FileItem> = resp
                .files
                .into_iter()
                .map(|f| self.api_file_to_ui(f))
                .collect();
            image_file_ids.extend(
                ui_files
                    .iter()
                    .filter(|f| {
                        f.category == FileCategory::Images
                            || f.thumbnail_url.as_deref().is_some_and(|u| !u.is_empty())
                    })
                    .map(|f| (f.file_id, Some(f.filename.clone()))),
            );
            self.merge_room_files(room_id, ui_files);
        }

        let incoming: Vec<ChatMessage> = resp
            .messages
            .into_iter()
            .map(|m| self.api_message_to_ui(m))
            .collect();
        let media_snapshot = incoming.clone();

        merge_validated_jump_messages(&mut self.state.messages_by_room, room_id, incoming);
        self.persist_room_messages_async(room_id);
        self.sync_mcp_snapshot();

        let mut tasks = Vec::new();
        if !account_avatar_urls.is_empty() {
            tasks.push(self.fetch_media_urls(account_avatar_urls));
        }
        tasks.push(self.fetch_messages_media(room_id, &media_snapshot));
        if !image_file_ids.is_empty() {
            tasks.push(self.fetch_inline_file_media(room_id, image_file_ids));
        }
        let missing_accounts =
            self.collect_missing_account_ids_for_room(room_id, &media_snapshot);
        if !missing_accounts.is_empty() {
            tasks.push(self.fetch_missing_accounts(missing_accounts));
        }
        tasks
    }

    fn handle_jump_link_validated(
        &mut self,
        room_id: u64,
        target_message_id: String,
        result: Result<LoadChatResponse, ApiError>,
    ) -> Task<AppMsg> {
        match result {
            Ok(resp) => {
                if let Err(err_msg) = validate_jump_link_payload(
                    &self.state.rooms,
                    room_id,
                    &target_message_id,
                    &resp.messages,
                ) {
                    return self.toast(err_msg, ToastKind::Error);
                }
                let mut tasks = self.merge_jump_load_response(room_id, resp);
                self.state.active_modal = ActiveModal::None;
                self.state.open_folder_menu_id = None;
                self.state.composer_plugins_open = false;
                self.state.message_plugin_menu_id = None;
                tasks.push(self.select_room(room_id, Some(target_message_id)));
                Task::batch(tasks)
            }
            Err(err) => {
                warn!(
                    "Jump link validation failed (room_id={room_id}, target={target_message_id}): {err}"
                );
                if err.is_session_expired() {
                    self.transition_session_expired(err.to_string());
                    Task::none()
                } else {
                    self.toast(
                        "Liên kết tin nhắn không tồn tại hoặc đã bị xóa.",
                        ToastKind::Error,
                    )
                }
            }
        }
    }

    fn handle_room_messages_jump_raw(
        &mut self,
        room_id: u64,
        target_message_id: String,
        result: Result<LoadChatResponse, ApiError>,
    ) -> Task<AppMsg> {
        if self
            .pending_jump_message
            .as_ref()
            .is_some_and(|(rid, mid)| *rid == room_id && mid == &target_message_id)
        {
            self.pending_jump_message = None;
        }
        match result {
            Ok(resp) => {
                let mut tasks = self.merge_jump_load_response(room_id, resp);
                if let Some(jump_task) = self.scroll_timeline_to_message(room_id, &target_message_id)
                {
                    tasks.push(jump_task);
                } else {
                    if self.state.highlighted_message_id.as_deref() == Some(target_message_id.as_str()) {
                        self.state.highlighted_message_id = None;
                    }
                    if self.state.active_room_id == Some(room_id) {
                        tasks.push(self.toast(
                            "Liên kết tin nhắn không tồn tại hoặc đã bị xóa.",
                            ToastKind::Error,
                        ));
                    }
                }
                Task::batch(tasks)
            }
            Err(err) => {
                warn!(
                    "load_chat_around(room_id={room_id}, target={target_message_id}) failed: {err}"
                );
                if self.state.highlighted_message_id.as_deref() == Some(target_message_id.as_str()) {
                    self.state.highlighted_message_id = None;
                }
                if err.is_session_expired() {
                    self.transition_session_expired(err.to_string());
                    Task::none()
                } else {
                    self.toast(
                        "Liên kết tin nhắn không tồn tại hoặc đã bị xóa.",
                        ToastKind::Error,
                    )
                }
            }
        }
    }

    fn submit_composer(&mut self) -> Task<AppMsg> {
        let Some(room_id) = self.state.active_room_id else {
            return Task::none();
        };
        if self.state.active_room().is_none_or(|r| r.is_readonly()) {
            return Task::none();
        }
        if self.state.composer.sending {
            return Task::none();
        }
        let text_val = self.state.composer.content.text();
        let generation = self.state.composer_room_generation;
        let attachments = self.state.composer.pending_attachments.clone();
        if text_val.trim().is_empty() && attachments.is_empty() {
            return Task::none();
        }

        // Intercept enabled plugin / native module slash commands (e.g. `/standup`, `/daily`, `/codewrap`)
        // before sending so raw `/command` text is NEVER sent to Chatwork!
        if self.state.composer.editing_message.is_none() && attachments.is_empty() {
            if let Some((plugin_id, action_id, slash_cmd)) = domain_plugins::find_matching_slash_command(
                &text_val,
                &self.state.loaded_plugins,
                &self.state.config.disabled_plugins,
            )
            .map(|(p, a)| (p.id.clone(), a.id.clone(), a.slash_command.clone()))
            {
                self.state.composer_plugins_open = false;
                return self.spawn_composer_plugin_action(&plugin_id, &action_id, slash_cmd);
            }
        }

        let Some(client) = self.client.clone() else {
            return self.toast("Chưa đăng nhập để gửi tin nhắn.", ToastKind::Warning);
        };

        let editing = self.state.composer.editing_message.clone();
        let last_chat_id = self
            .state
            .messages_by_room
            .get(&room_id)
            .and_then(|v| latest_numeric_message_id(v));
        let my_name = self
            .state
            .my_profile
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let my_avatar = self
            .state
            .my_profile
            .as_ref()
            .map(|p| p.avatar_url.clone())
            .unwrap_or_default();
        let my_id = self.state.my_account_id();

        // Fast optimistic path for plain/BBCode sends: 0ms UI feedback, never locks composer!
        if editing.is_none() && attachments.is_empty() {
            let seq = self.next_pending_msg_seq;
            self.next_pending_msg_seq = self.next_pending_msg_seq.saturating_add(1);
            let pending_id = format!("pending-{room_id}-{seq}");
            let now_ts = Local::now().timestamp();
            let mut optimistic_msg = ChatMessage {
                message_id: pending_id.clone(),
                room_id,
                account_id: my_id,
                sender_name: my_name.clone(),
                sender_avatar_url: my_avatar.clone(),
                body: text_val.clone(),
                send_time: now_ts,
                update_time: 0,
                is_deleted: false,
                is_bookmarked: false,
                is_edited: false,
                mentions_me: false,
                reactions: Vec::new(),
                file_attachments: Vec::new(),
                parsed_nodes: Vec::new(),
                is_pure_system: false,
            };
            optimistic_msg.refresh_parsed_bbcode();
            insert_optimistic_message(&mut self.state.messages_by_room, room_id, optimistic_msg);

            let lang = resolved_ui_lang_code(&self.state);
            let preview = resolve_plain_text_for_notification(&self.state, &text_val, lang);
            if let Some(room) = self.state.rooms.iter_mut().find(|r| r.room_id == room_id) {
                room.last_update_time = room.last_update_time.max(now_ts);
                if !preview.trim().is_empty() {
                    room.last_message_preview = preview;
                }
            }

            self.state.composer.sending = false;
            self.state.composer.content = text_editor::Content::new();
            self.state.composer.expanded = false;
            self.state.composer.mention_query = None;
            self.state.composer.mention_candidates.clear();
            self.state.composer.drafts_by_room.remove(&room_id);
            self.persist_draft_async(room_id, String::new());
            if self.state.active_room_id == Some(room_id) {
                self.state.unread_divider_message_id = None;
            }
            self.pending_unread_counts.remove(&room_id);
            self.state.timeline_scrolled_up = false;

            let original_text = text_val.clone();
            let pid_for_msg = pending_id.clone();
            let send_task = Task::perform(
                async move {
                    let resp = client
                        .send_chat(room_id, &text_val, last_chat_id.as_deref())
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(resp.message.map(|m| {
                        let is_edited = m.is_edited();
                        let mut ui_m = ChatMessage {
                            message_id: m.message_id,
                            room_id: m.room_id,
                            account_id: if m.account_id > 0 { m.account_id } else { my_id },
                            sender_name: my_name,
                            sender_avatar_url: my_avatar,
                            body: m.body,
                            send_time: if m.send_time > 0 { m.send_time } else { now_ts },
                            update_time: m.update_time,
                            is_deleted: m.is_deleted,
                            is_bookmarked: m.is_bookmarked,
                            is_edited,
                            mentions_me: false,
                            reactions: api_reactions_to_ui(m.reactions, my_id),
                            file_attachments: Vec::new(),
                            parsed_nodes: Vec::new(),
                            is_pure_system: false,
                        };
                        ui_m.refresh_parsed_bbcode();
                        ui_m
                    }))
                },
                move |result| AppMsg::ComposerMessageSent {
                    room_id,
                    generation,
                    pending_id: Some(pid_for_msg),
                    original_text,
                    result,
                },
            );
            return Task::batch([
                send_task,
                snap_timeline_to_latest(&self.state.timeline_scroll_id),
                operation::focus(self.state.composer.editor_id.clone()),
            ]);
        }

        // Edit or attachment upload path
        self.state.composer.sending = true;
        let original_text = text_val.clone();
        Task::perform(
            async move {
                // 1. Edit mode
                if let Some((edit_room_id, edit_msg_id)) = editing {
                    return client
                        .edit_chat(edit_room_id, &edit_msg_id, &text_val)
                        .await
                        .map(|m| {
                            let mut ui_m = ChatMessage {
                                message_id: m.message_id,
                                room_id: m.room_id,
                                account_id: m.account_id,
                                sender_name: my_name,
                                sender_avatar_url: my_avatar,
                                body: m.body,
                                send_time: m.send_time,
                                update_time: m.update_time,
                                is_deleted: false,
                                is_bookmarked: m.is_bookmarked,
                                is_edited: true,
                                mentions_me: false,
                                reactions: api_reactions_to_ui(m.reactions, my_id),
                                file_attachments: Vec::new(),
                                parsed_nodes: Vec::new(),
                                is_pure_system: false,
                            };
                            ui_m.refresh_parsed_bbcode();
                            Some(ui_m)
                        })
                        .map_err(|e| e.to_string());
                }

                // 2. Upload any pending file attachments (attach message text to first upload if present)
                let mut sent_text_with_upload = false;
                for (idx, att) in attachments.iter().enumerate() {
                    let caption = if idx == 0 && !text_val.trim().is_empty() {
                        sent_text_with_upload = true;
                        Some(text_val.as_str())
                    } else {
                        None
                    };
                    client
                        .upload_file(room_id, &att.path, caption)
                        .await
                        .map_err(|e| format!("Tải lên '{}' thất bại: {e}", att.filename))?;
                }

                if sent_text_with_upload || text_val.trim().is_empty() {
                    return Ok(None);
                }

                // 3. Fallback plain text send
                let resp = client
                    .send_chat(room_id, &text_val, last_chat_id.as_deref())
                    .await
                    .map_err(|e| e.to_string())?;

                Ok(resp.message.map(|m| {
                    let is_edited = m.is_edited();
                    let mut ui_m = ChatMessage {
                        message_id: m.message_id,
                        room_id: m.room_id,
                        account_id: if m.account_id > 0 { m.account_id } else { my_id },
                        sender_name: my_name,
                        sender_avatar_url: my_avatar,
                        body: m.body,
                        send_time: m.send_time,
                        update_time: m.update_time,
                        is_deleted: m.is_deleted,
                        is_bookmarked: m.is_bookmarked,
                        is_edited,
                        mentions_me: false,
                        reactions: api_reactions_to_ui(m.reactions, my_id),
                        file_attachments: Vec::new(),
                        parsed_nodes: Vec::new(),
                        is_pure_system: false,
                    };
                    ui_m.refresh_parsed_bbcode();
                    ui_m
                }))
            },
            move |result| AppMsg::ComposerMessageSent {
                room_id,
                generation,
                pending_id: None,
                original_text,
                result,
            },
        )
    }

    fn apply_composer_toolbar_tool(&mut self, tool: ToolbarButtonKind) -> Task<AppMsg> {
        match tool {
            ToolbarButtonKind::Info
            | ToolbarButtonKind::Title
            | ToolbarButtonKind::Code
            | ToolbarButtonKind::Hr => {
                apply_format_to_editor(&mut self.state.composer.content, tool);
                self.sync_active_draft();
                operation::focus(self.state.composer.editor_id.clone())
            }
            ToolbarButtonKind::Preview => {
                self.handle_ui_message(UiMessage::OpenMessagePreview(PreviewTarget::Composer))
            }
            ToolbarButtonKind::Pr => {
                let edit = formatting::format_pull_request_template(
                    &self.state.config.pr_project_name,
                );
                let current = self.state.composer.content.text();
                let combined = if current.trim().is_empty() {
                    edit.text
                } else {
                    format!("{current}\n{}", edit.text)
                };
                let cursor = if current.trim().is_empty() {
                    edit.cursor_byte
                } else {
                    combined.len()
                };
                self.replace_composer_text_and_cursor(&combined, cursor);
                operation::focus(self.state.composer.editor_id.clone())
            }
            ToolbarButtonKind::QuickLeave => {
                self.handle_ui_message(UiMessage::OpenQuickLeaveMiniApp)
            }
            ToolbarButtonKind::Files => {
                if let Some(rid) = self.state.active_room_id {
                    self.handle_ui_message(UiMessage::OpenFileManager(rid))
                } else {
                    Task::none()
                }
            }
            ToolbarButtonKind::Translate => {
                self.handle_ui_message(UiMessage::ToggleFullPageTranslate)
            }
        }
    }

    fn insert_into_composer(&mut self, snippet: &str) {
        let text_val = self.state.composer.content.text();
        let (start, end) = editor_selection_bytes(&self.state.composer.content, &text_val);
        let mut next = String::with_capacity(text_val.len() + snippet.len());
        next.push_str(&text_val[..start]);
        next.push_str(snippet);
        next.push_str(&text_val[end..]);
        let next_cursor = start + snippet.len();
        self.replace_composer_text_and_cursor(&next, next_cursor);
    }

    fn replace_composer_text_and_cursor(&mut self, text_val: &str, cursor_byte: usize) {
        self.state.composer.content = text_editor::Content::with_text(text_val);
        let pos = byte_offset_to_position(text_val, cursor_byte);
        self.state.composer.content.move_to(text_editor::Cursor {
            position: pos,
            selection: None,
        });
        self.sync_active_draft();
        self.refresh_mention_candidates();
    }

    fn sync_active_draft(&mut self) {
        if self.state.composer.editing_message.is_none() {
            if let Some(rid) = self.state.active_room_id {
                let t = self.state.composer.content.text();
                if t.is_empty() {
                    self.state.composer.drafts_by_room.remove(&rid);
                } else {
                    self.state.composer.drafts_by_room.insert(rid, t.clone());
                }
                self.persist_draft_async(rid, t);
            }
        }
    }

    fn refresh_mention_candidates(&mut self) {
        let text_val = self.state.composer.content.text();
        let cursor = self.state.composer.content.cursor().position;
        let cursor_byte = position_to_byte_offset(&text_val, cursor);

        if let Some(query) = mention::detect_mention_trigger(&text_val, cursor_byte) {
            let members = self
                .state
                .active_room()
                .map(|room| composer::room_mention_members(&self.state, room))
                .unwrap_or_default();
            let candidates = mention::filter_mention_candidates_with_ids(
                &members,
                &query.query,
                &text_val,
                self.state.my_account_id(),
            );
            let max_idx = candidates.len().saturating_sub(1);
            self.state.composer.mention_selected_index =
                self.state.composer.mention_selected_index.min(max_idx);
            self.state.composer.mention_query = Some(query);
            self.state.composer.mention_candidates = candidates;
        } else {
            self.state.composer.mention_query = None;
            self.state.composer.mention_candidates.clear();
            self.state.composer.mention_selected_index = 0;
        }
    }

    fn push_pending_attachment(&mut self, path: PathBuf) {
        if self.state.active_room().is_none_or(|room| room.is_readonly())
            || self.state.composer.sending
        {
            return;
        }
        let Ok(meta) = std::fs::metadata(&path) else {
            return;
        };
        if !meta.is_file() {
            return;
        }
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();
        let is_image = matches!(
            file_preview::classify_file(&filename, ""),
            DomainFileCategory::Image
        );
        self.state.composer.pending_attachments.push(PendingAttachment {
            path,
            filename,
            size_bytes: meta.len(),
            is_image,
        });
    }

    fn save_folder_editor(&mut self) -> Task<AppMsg> {
        let ActiveModal::FolderEditor(ref mut fe) = self.state.active_modal else {
            return Task::none();
        };
        let mode = fe.mode.clone();
        let name = fe.name.trim().to_string();
        let parent_id = fe.parent_id.clone();
        let position = Some(fe.position.max(1));
        let room_ids: Vec<u64> = fe.selected_room_ids.iter().copied().collect();

        match mode {
            FolderEditorMode::Reparent { folder_id } => {
                match folders::reparent_and_position(
                    &self.state.categories,
                    &mut self.state.config.folder_prefs,
                    &folder_id,
                    &parent_id,
                    position,
                ) {
                    Ok(()) => {
                        if !parent_id.is_empty() {
                            self.state.config.folder_prefs.collapsed.remove(&parent_id);
                        }
                        self.state.rebuild_folder_tree();
                        self.persist_folder_prefs();
                        self.state.active_modal = ActiveModal::None;
                        self.toast("Đã cập nhật vị trí thư mục.", ToastKind::Success)
                    }
                    Err(err) => {
                        fe.error = Some(err.to_string());
                        Task::none()
                    }
                }
            }
            FolderEditorMode::CreateSubfolder { .. } => {
                if name.is_empty() {
                    fe.error = Some("Vui lòng nhập tên thư mục.".into());
                    return Task::none();
                }
                let Some(client) = self.client.clone() else {
                    fe.error = Some("Chưa đăng nhập.".into());
                    return Task::none();
                };
                fe.saving = true;
                fe.error = None;
                Task::perform(
                    async move { client.add_category(&name, &room_ids).await },
                    move |res| match res {
                        Ok(cat) => AppMsg::CategoryMutationDone {
                            new_category: Some(cat),
                            deleted_id: None,
                            parent_id,
                            position,
                            result: Ok("Đã tạo thư mục mới.".into()),
                        },
                        Err(e) => AppMsg::CategoryMutationDone {
                            new_category: None,
                            deleted_id: None,
                            parent_id,
                            position,
                            result: Err(e),
                        },
                    },
                )
            }
            FolderEditorMode::EditFolder { folder_id } => {
                if name.is_empty() {
                    fe.error = Some("Vui lòng nhập tên thư mục.".into());
                    return Task::none();
                }
                let Some(client) = self.client.clone() else {
                    fe.error = Some("Chưa đăng nhập.".into());
                    return Task::none();
                };
                fe.saving = true;
                fe.error = None;
                Task::perform(
                    async move { client.update_category(&folder_id, &name, &room_ids).await },
                    move |res| match res {
                        Ok(cat) => AppMsg::CategoryMutationDone {
                            new_category: Some(cat),
                            deleted_id: None,
                            parent_id,
                            position,
                            result: Ok("Đã cập nhật thư mục.".into()),
                        },
                        Err(e) => AppMsg::CategoryMutationDone {
                            new_category: None,
                            deleted_id: None,
                            parent_id,
                            position,
                            result: Err(e),
                        },
                    },
                )
            }
        }
    }

    fn save_room_settings(&mut self) -> Task<AppMsg> {
        let ActiveModal::RoomSettings(ref mut rs) = self.state.active_modal else {
            return Task::none();
        };
        let name = rs.name.trim().to_string();
        if name.is_empty() {
            rs.error = Some("Vui lòng nhập tên nhóm.".into());
            return Task::none();
        }
        let description = rs.description_editor.text();
        let members: HashMap<u64, ApiRoomRole> = rs
            .member_roles
            .iter()
            .map(|(&aid, &role)| (aid, ui_role_to_api(role)))
            .collect();
        let mode = rs.mode;
        let Some(client) = self.client.clone() else {
            rs.error = Some("Chưa đăng nhập.".into());
            return Task::none();
        };
        rs.saving = true;
        rs.error = None;

        match mode {
            RoomSettingsMode::CreateGroup => {
                let req = CreateGroupRoomRequest {
                    name,
                    description,
                    members,
                    icon_preset: None,
                };
                Task::perform(
                    async move { client.create_group_room(&req).await },
                    AppMsg::RoomCreated,
                )
            }
            RoomSettingsMode::EditRoom(room_id) => {
                let req = UpdateRoomSettingsRequest {
                    name: Some(name),
                    description: Some(description),
                    icon_preset: None,
                };
                Task::perform(
                    async move {
                        let updated = client.update_room_settings(room_id, &req).await?;
                        if !members.is_empty() {
                            let _ = client.update_room_members(room_id, &members).await;
                        }
                        Ok(updated)
                    },
                    AppMsg::RoomUpdatedResult,
                )
            }
        }
    }

    fn spawn_full_page_translate_for(&mut self, messages: &[ChatMessage]) -> Task<AppMsg> {
        let generation = self.full_page_translate_gen;
        let mut tasks = Vec::new();
        for msg in messages {
            if msg.is_deleted || self.state.message_translations.contains_key(&msg.message_id) {
                continue;
            }
            let plain = bbcode::to_plain_text(&msg.body);
            if plain.trim().is_empty() {
                continue;
            }
            self.state.full_page_translate.in_progress += 1;
            let translator = self.translator.clone();
            let mid = msg.message_id.clone();
            tasks.push(Task::perform(
                async move { translator.translate_to_vi(&plain, true).await },
                move |result| AppMsg::FullPageTranslateItem {
                    generation,
                    message_id: mid,
                    result,
                },
            ));
        }
        Task::batch(tasks)
    }

    fn should_fetch_media_key(&self, key: &str) -> bool {
        if key.is_empty()
            || self.state.avatar_handles.contains_key(key)
            || self.state.media_inflight.contains(key)
        {
            return false;
        }
        if let Some(failed_at) = self.state.media_failed_at.get(key) {
            if failed_at.elapsed() < MEDIA_RETRY_COOLDOWN {
                return false;
            }
        }
        true
    }

    fn fetch_media_urls(&mut self, urls: Vec<String>) -> Task<AppMsg> {
        let Some(ref store) = self.storage else {
            return Task::none();
        };
        let base_url = self.state.host_url.clone();
        let auth_http = self.client.as_ref().map(|c| c.http_client().clone());
        let mut tasks = Vec::new();
        let mut seen_resolved = HashSet::new();

        for raw in urls {
            let raw_trimmed = raw.trim().to_string();
            if raw_trimmed.is_empty() {
                continue;
            }
            let resolved = resolve_chatwork_asset_url(&base_url, &raw_trimmed);
            if resolved.is_empty() || !seen_resolved.insert(resolved.clone()) {
                continue;
            }
            if !self.should_fetch_media_key(&resolved) {
                if let Some(existing) = self.state.avatar_handles.get(&resolved).cloned() {
                    if raw_trimmed != resolved {
                        self.state.insert_media_handle(raw_trimmed, existing);
                    }
                }
                continue;
            }
            let mut keys = vec![resolved.clone()];
            if raw_trimmed != resolved {
                keys.push(raw_trimmed);
            }
            if let Some(handle) = store
                .media
                .get_memory_handle_for_purpose(&resolved, MediaPurpose::Avatar)
            {
                for k in keys {
                    self.state.media_inflight.remove(&k);
                    self.state.media_failed_at.remove(&k);
                    self.state.insert_media_handle(k, handle.clone());
                }
                continue;
            }
            for k in &keys {
                self.state.media_inflight.insert(k.clone());
            }
            let media = store.media.clone();
            let http_opt = auth_http.clone();
            let url_to_fetch = resolved.clone();
            tasks.push(Task::perform(
                async move {
                    let res = if let Some(http) = http_opt {
                        media
                            .get_or_fetch_handle_for_purpose_with_client(
                                &url_to_fetch,
                                &url_to_fetch,
                                &http,
                                MediaPurpose::Avatar,
                            )
                            .await
                    } else {
                        media
                            .get_or_fetch_handle_for_purpose(&url_to_fetch, MediaPurpose::Avatar)
                            .await
                    };
                    match res {
                        Ok(handle) => Some(handle),
                        Err(err) => {
                            warn!("Avatar/media fetch failed for {url_to_fetch}: {err}");
                            None
                        }
                    }
                },
                move |handle| AppMsg::MediaBatchLoaded { keys, handle },
            ));
        }
        Task::batch(tasks)
    }

    /// Fetch room avatar URLs using ordered CDN fallback candidates (`/icon/` <-> `/avatar/`, `.rsz.` fallbacks),
    /// storing the loaded `Handle` under `raw_url` AND every candidate URL so sidebar/header/room-info lookups hit.
    fn fetch_room_avatar_candidates(&mut self, items: Vec<(String, bool)>) -> Task<AppMsg> {
        let Some(ref store) = self.storage else {
            return Task::none();
        };
        let base_url = self.state.host_url.clone();
        let auth_http = self.client.as_ref().map(|c| c.http_client().clone());
        let mut tasks = Vec::new();
        let mut seen_primary = HashSet::new();

        for (raw_url, is_group) in items {
            let trimmed = raw_url.trim().to_string();
            if trimmed.is_empty() || !seen_primary.insert(trimmed.clone()) {
                continue;
            }
            if !self.should_fetch_media_key(&trimmed) {
                continue;
            }
            let candidates = candidate_avatar_urls(&trimmed, &base_url, is_group);
            if candidates.is_empty() {
                continue;
            }
            let mut keys = vec![trimmed.clone()];
            for c in &candidates {
                if !keys.contains(c) {
                    keys.push(c.clone());
                }
            }
            // Instant RAM cache hit on any candidate key
            if let Some(handle) = keys.iter().find_map(|k| {
                store
                    .media
                    .get_memory_handle_for_purpose(k, MediaPurpose::Avatar)
            }) {
                for k in keys {
                    self.state.media_inflight.remove(&k);
                    self.state.media_failed_at.remove(&k);
                    self.state.insert_media_handle(k, handle.clone());
                }
                continue;
            }
            for k in &keys {
                self.state.media_inflight.insert(k.clone());
            }
            let media = store.media.clone();
            let http_opt = auth_http.clone();
            let primary_key = trimmed;
            tasks.push(Task::perform(
                async move {
                    for url in &candidates {
                        let res = if let Some(ref http) = http_opt {
                            media
                                .get_or_fetch_handle_for_purpose_with_client(
                                    url,
                                    url,
                                    http,
                                    MediaPurpose::Avatar,
                                )
                                .await
                        } else {
                            media
                                .get_or_fetch_handle_for_purpose(url, MediaPurpose::Avatar)
                                .await
                        };
                        match res {
                            Ok(handle) => return Some(handle),
                            Err(err) => {
                                debug!("Room avatar candidate failed (primary={primary_key}, url={url}): {err}");
                            }
                        }
                    }
                    None
                },
                move |handle| AppMsg::MediaBatchLoaded { keys, handle },
            ));
        }
        Task::batch(tasks)
    }

    /// Fetch official Chatwork animated emoticon/reaction GIFs (`emo_*.gif`) from `assets.chatwork.com`,
    /// deduplicating against loaded handles and in-flight downloads.
    fn fetch_animated_emoticons_by_filenames(
        &mut self,
        filenames: impl IntoIterator<Item = &'static str>,
    ) -> Task<AppMsg> {
        let Some(ref store) = self.storage else {
            return Task::none();
        };
        let http = self
            .client
            .as_ref()
            .map(|c| c.http_client().clone())
            .unwrap_or_else(|| {
                PUBLIC_ANIMATED_HTTP
                    .get_or_init(|| {
                        reqwest::Client::builder()
                            .timeout(Duration::from_secs(15))
                            .build()
                            .unwrap_or_else(|_| reqwest::Client::new())
                    })
                    .clone()
            });
        let mut tasks = Vec::new();
        let mut seen = HashSet::new();

        for filename in filenames {
            if filename.is_empty() || !seen.insert(filename) {
                continue;
            }
            if self.state.animated_emoticons.contains_key(filename)
                || self.animated_emoticons_inflight.contains(filename)
            {
                continue;
            }
            let url = format!("{}{filename}", bbcode::CHATWORK_EMOTICON_CDN_BASE);
            if let Some(media) = store.media.get_memory_animated_gif(&url) {
                self.state
                    .animated_emoticons
                    .insert(filename.to_string(), media);
                continue;
            }
            self.animated_emoticons_inflight
                .insert(filename.to_string());
            let media_cache = store.media.clone();
            let client = http.clone();
            let fname = filename.to_string();
            tasks.push(Task::perform(
                async move {
                    media_cache
                        .get_or_fetch_animated_gif(&url, &client)
                        .await
                        .map_err(|e| e.to_string())
                },
                move |result| AppMsg::AnimatedEmoticonLoaded {
                    filename: fname,
                    result,
                },
            ));
        }

        if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
        }
    }

    /// Prefetch all 50 official Chatwork animated emoticon/reaction GIFs (for emoji & extended reaction pickers).
    fn fetch_all_official_animated_emoticons(&mut self) -> Task<AppMsg> {
        let filenames = bbcode::CHATWORK_EMOTICONS
            .iter()
            .filter_map(|def| bbcode::emoticon_asset_filename_for_code(def.code));
        self.fetch_animated_emoticons_by_filenames(filenames)
    }

    fn spawn_load_my_profile_detail(&mut self) -> Task<AppMsg> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
            s.profile_form.loading = true;
            s.profile_form.error = None;
        }
        Task::perform(
            async move {
                client
                    .get_my_profile_detail()
                    .await
                    .map_err(|e| e.to_string())
            },
            |result| AppMsg::Ui(UiMessage::MyProfileLoaded(result)),
        )
    }

    fn sync_my_profile_from_account(
        &mut self,
        acc: &Account,
        invalidate_media: bool,
    ) -> Task<AppMsg> {
        let base_url = self.state.host_url.clone();
        let resolved_avatar = resolve_chatwork_asset_url(&base_url, &acc.avatar_image_url);
        let resolved_cover = resolve_chatwork_cover_url(&base_url, &acc.cover_image_url);

        if acc.account_id > 0 {
            let mut next_me = self
                .state
                .my_profile
                .clone()
                .unwrap_or_else(|| api_account_to_ui(acc.clone(), &base_url));
            next_me.account_id = acc.account_id;
            if !acc.name.trim().is_empty() {
                next_me.name = acc.name.clone();
            }
            next_me.chatwork_id = acc.chatwork_id.clone();
            next_me.organization_name = acc.organization_name.clone();
            next_me.department = acc.department.clone();
            next_me.title = acc.title.clone();
            if !resolved_avatar.is_empty() {
                next_me.avatar_url = resolved_avatar.clone();
            }
            self.state.my_profile = Some(next_me.clone());

            for c in &mut self.state.contacts {
                if c.account_id == acc.account_id {
                    if !acc.name.trim().is_empty() {
                        c.name = acc.name.clone();
                    }
                    c.chatwork_id = acc.chatwork_id.clone();
                    c.organization_name = acc.organization_name.clone();
                    c.department = acc.department.clone();
                    if !resolved_avatar.is_empty() {
                        c.avatar_url = resolved_avatar.clone();
                    }
                }
            }

            let _ = self.upsert_known_account(acc);
            self.backfill_all_from_known_accounts();

            if let Some(ref store) = self.storage {
                let db = store.db.clone();
                let acc_clone = acc.clone();
                tokio::spawn(async move {
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = db.set_meta_json(crate::storage::META_MY_PROFILE, &acc_clone);
                    })
                    .await;
                });
            }
        }

        let mut tasks = Vec::new();
        if !resolved_avatar.is_empty() {
            if invalidate_media {
                self.state.avatar_handles.remove(&resolved_avatar);
                self.state.avatar_lru_seq.remove(&resolved_avatar);
                self.state.media_inflight.remove(&resolved_avatar);
                self.state.media_failed_at.remove(&resolved_avatar);
                let raw_av = acc.avatar_image_url.trim().to_string();
                if !raw_av.is_empty() {
                    self.state.avatar_handles.remove(&raw_av);
                    self.state.avatar_lru_seq.remove(&raw_av);
                    self.state.media_inflight.remove(&raw_av);
                    self.state.media_failed_at.remove(&raw_av);
                }
                if let Some(ref store) = self.storage {
                    let media = store.media.clone();
                    let av_key = resolved_avatar.clone();
                    let http_opt = self.client.as_ref().map(|c| c.http_client().clone());
                    let mut keys = vec![resolved_avatar.clone()];
                    if !raw_av.is_empty() && raw_av != resolved_avatar {
                        keys.push(raw_av);
                    }
                    for k in &keys {
                        self.state.media_inflight.insert(k.clone());
                    }
                    tasks.push(Task::perform(
                        async move {
                            let _ = media.remove(&av_key).await;
                            let res = if let Some(http) = http_opt {
                                media
                                    .get_or_fetch_handle_for_purpose_with_client(
                                        &av_key,
                                        &av_key,
                                        &http,
                                        MediaPurpose::Avatar,
                                    )
                                    .await
                            } else {
                                media
                                    .get_or_fetch_handle_for_purpose(&av_key, MediaPurpose::Avatar)
                                    .await
                            };
                            res.ok()
                        },
                        move |handle| AppMsg::MediaBatchLoaded { keys, handle },
                    ));
                }
            } else {
                tasks.push(self.fetch_media_urls(vec![resolved_avatar]));
            }
        }
        if !resolved_cover.is_empty() {
            tasks.push(self.fetch_profile_cover_url(&acc.cover_image_url, invalidate_media));
        }

        if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
        }
    }

    /// Fetch profile cover banner (`800×250`) as an unmasked rectangular thumbnail handle
    /// (`MediaPurpose::InlineThumbnail`, NEVER circular-masked as an avatar).
    fn fetch_profile_cover_url(
        &mut self,
        raw_cover_url: &str,
        force_refresh: bool,
    ) -> Task<AppMsg> {
        let Some(ref store) = self.storage else {
            return Task::none();
        };
        let raw_trimmed = raw_cover_url.trim().to_string();
        if raw_trimmed.is_empty() {
            return Task::none();
        }
        let resolved = resolve_chatwork_cover_url(&self.state.host_url, &raw_trimmed);
        if resolved.is_empty() {
            return Task::none();
        }
        let mut keys = vec![resolved.clone()];
        if raw_trimmed != resolved {
            keys.push(raw_trimmed);
        }
        if force_refresh {
            for k in &keys {
                self.state.avatar_handles.remove(k);
                self.state.avatar_lru_seq.remove(k);
                self.state.media_inflight.remove(k);
                self.state.media_failed_at.remove(k);
            }
        } else {
            if !self.should_fetch_media_key(&resolved) {
                return Task::none();
            }
            if let Some(handle) = store
                .media
                .get_memory_handle_for_purpose(&resolved, MediaPurpose::InlineThumbnail)
            {
                for k in keys {
                    self.state.media_inflight.remove(&k);
                    self.state.media_failed_at.remove(&k);
                    self.state.insert_media_handle(k, handle.clone());
                }
                return Task::none();
            }
        }
        for k in &keys {
            self.state.media_inflight.insert(k.clone());
        }
        let media = store.media.clone();
        let http_opt = self.client.as_ref().map(|c| c.http_client().clone());
        let url_to_fetch = resolved;
        Task::perform(
            async move {
                if force_refresh {
                    let _ = media.remove(&url_to_fetch).await;
                }
                let res = if let Some(http) = http_opt {
                    media
                        .get_or_fetch_handle_for_purpose_with_client(
                            &url_to_fetch,
                            &url_to_fetch,
                            &http,
                            MediaPurpose::InlineThumbnail,
                        )
                        .await
                } else {
                    media
                        .get_or_fetch_handle_for_purpose(
                            &url_to_fetch,
                            MediaPurpose::InlineThumbnail,
                        )
                        .await
                };
                match res {
                    Ok(handle) => Some(handle),
                    Err(err) => {
                        debug!("Profile cover fetch failed for {url_to_fetch}: {err}");
                        None
                    }
                }
            },
            move |handle| AppMsg::MediaBatchLoaded { keys, handle },
        )
    }

    /// Upsert an API `Account` into `api_contacts` and `state.known_accounts`, returning a newly
    /// discovered resolved avatar URL if non-empty.
    fn upsert_known_account(&mut self, account: &Account) -> Option<String> {
        if account.account_id == 0 {
            return None;
        }
        let resolved_avatar =
            resolve_chatwork_asset_url(&self.state.host_url, &account.avatar_image_url);
        let new_name = account.name.trim().to_string();

        // Merge into `api_contacts` preserving richer fields
        let api_entry = self
            .api_contacts
            .entry(account.account_id)
            .or_insert_with(|| account.clone());
        if !new_name.is_empty() && !new_name.starts_with("User #") {
            api_entry.name = new_name.clone();
        }
        if !resolved_avatar.is_empty() {
            api_entry.avatar_image_url = resolved_avatar.clone();
        }
        if !account.chatwork_id.trim().is_empty() {
            api_entry.chatwork_id = account.chatwork_id.clone();
        }
        if !account.organization_name.trim().is_empty() {
            api_entry.organization_name = account.organization_name.clone();
        }
        if !account.department.trim().is_empty() {
            api_entry.department = account.department.clone();
        }
        if !account.title.trim().is_empty() {
            api_entry.title = account.title.clone();
        }
        if !account.introduction.trim().is_empty() {
            api_entry.introduction = account.introduction.clone();
        }
        if !account.mail.trim().is_empty() {
            api_entry.mail = account.mail.clone();
        }
        if !account.url.trim().is_empty() {
            api_entry.url = account.url.clone();
        }
        if account.room_id.is_some() {
            api_entry.room_id = account.room_id;
        }

        // Merge into `state.known_accounts`
        let prev_avatar_empty = self
            .state
            .known_accounts
            .get(&account.account_id)
            .map(|c| c.avatar_url.trim().is_empty())
            .unwrap_or(true);
        let entry = self
            .state
            .known_accounts
            .entry(account.account_id)
            .or_insert_with(|| ContactItem {
                account_id: account.account_id,
                room_id: account.room_id,
                name: new_name.clone(),
                chatwork_id: account.chatwork_id.clone(),
                organization_name: account.organization_name.clone(),
                department: account.department.clone(),
                avatar_url: resolved_avatar.clone(),
            });
        if !new_name.is_empty() && !new_name.starts_with("User #") {
            entry.name = new_name;
        }
        if !resolved_avatar.is_empty() {
            entry.avatar_url = resolved_avatar.clone();
        }
        if !account.chatwork_id.trim().is_empty() {
            entry.chatwork_id = account.chatwork_id.clone();
        }
        if !account.organization_name.trim().is_empty() {
            entry.organization_name = account.organization_name.clone();
        }
        if !account.department.trim().is_empty() {
            entry.department = account.department.clone();
        }
        if account.room_id.is_some() {
            entry.room_id = account.room_id;
        }

        if prev_avatar_empty && !resolved_avatar.is_empty() {
            Some(resolved_avatar)
        } else {
            None
        }
    }

    fn upsert_known_account_from_member(&mut self, m: &RoomMember) {
        if m.account_id == 0 {
            return;
        }
        let clean_name = if m.name.trim().is_empty() || m.name.starts_with("User #") {
            String::new()
        } else {
            m.name.trim().to_string()
        };
        let entry = self
            .state
            .known_accounts
            .entry(m.account_id)
            .or_insert_with(|| ContactItem {
                account_id: m.account_id,
                room_id: None,
                name: clean_name.clone(),
                chatwork_id: m.chatwork_id.clone(),
                organization_name: m.organization_name.clone(),
                department: m.department.clone(),
                avatar_url: m.avatar_url.clone(),
            });
        if !clean_name.is_empty() {
            entry.name = clean_name;
        }
        if !m.avatar_url.trim().is_empty() {
            entry.avatar_url = m.avatar_url.clone();
        }
        if !m.chatwork_id.trim().is_empty() {
            entry.chatwork_id = m.chatwork_id.clone();
        }
        if !m.organization_name.trim().is_empty() {
            entry.organization_name = m.organization_name.clone();
        }
        if !m.department.trim().is_empty() {
            entry.department = m.department.clone();
        }
    }

    fn seed_known_account_from_profile(&mut self) {
        if let Some(me) = self.state.my_profile.clone() {
            if me.account_id > 0 {
                self.state.known_accounts.insert(
                    me.account_id,
                    ContactItem {
                        account_id: me.account_id,
                        room_id: None,
                        name: me.name,
                        chatwork_id: me.chatwork_id,
                        organization_name: me.organization_name,
                        department: me.department,
                        avatar_url: me.avatar_url,
                    },
                );
            }
        }
    }

    /// Populate `state.room_members[room_id]` immediately from `room.member_ids` + `room.member_roles`
    /// + `state.known_accounts` so `@` mentions & member lists are never empty before network calls finish.
    fn seed_room_members_for_room(&mut self, room_id: u64) {
        let Some((member_ids, member_roles)) = self
            .state
            .rooms
            .iter()
            .find(|r| r.room_id == room_id)
            .map(|r| (r.member_ids.clone(), r.member_roles.clone()))
        else {
            return;
        };
        if member_ids.is_empty() && member_roles.is_empty() {
            return;
        }
        let mut all_ids: Vec<u64> = member_ids;
        for &aid in member_roles.keys() {
            if !all_ids.contains(&aid) {
                all_ids.push(aid);
            }
        }
        let mut existing = self
            .state
            .room_members
            .remove(&room_id)
            .unwrap_or_default();
        for aid in all_ids {
            if aid == 0 {
                continue;
            }
            let role = member_roles.get(&aid).copied().unwrap_or(RoomRole::Member);
            let known = self.state.known_accounts.get(&aid);
            let resolved_name = known
                .map(|c| c.name.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| self.state.resolve_account_name(aid));
            let resolved_avatar = known
                .map(|c| c.avatar_url.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| self.state.resolve_account_avatar_url(aid));

            if let Some(ex) = existing.iter_mut().find(|m| m.account_id == aid) {
                if (ex.name.trim().is_empty() || ex.name.starts_with("User #"))
                    && !resolved_name.starts_with("User #")
                {
                    ex.name = resolved_name;
                }
                if ex.avatar_url.trim().is_empty() && !resolved_avatar.is_empty() {
                    ex.avatar_url = resolved_avatar;
                }
                if member_roles.contains_key(&aid) {
                    ex.role = role;
                }
            } else {
                existing.push(RoomMember {
                    account_id: aid,
                    name: resolved_name,
                    chatwork_id: known.map(|c| c.chatwork_id.clone()).unwrap_or_default(),
                    organization_name: known
                        .map(|c| c.organization_name.clone())
                        .unwrap_or_default(),
                    department: known.map(|c| c.department.clone()).unwrap_or_default(),
                    avatar_url: resolved_avatar,
                    role,
                });
            }
        }
        self.state.room_members.insert(room_id, existing);
    }

    fn seed_room_members_from_rooms(&mut self) {
        let room_ids: Vec<u64> = self.state.rooms.iter().map(|r| r.room_id).collect();
        for rid in room_ids {
            self.seed_room_members_for_room(rid);
        }
    }

    fn account_needs_hydration(&self, aid: u64) -> bool {
        if aid == 0
            || self.state.accounts_inflight.contains(&aid)
            || self.accounts_fetched.contains(&aid)
        {
            return false;
        }
        if let Some(me) = &self.state.my_profile {
            if me.account_id == aid && !me.name.trim().is_empty() {
                return false;
            }
        }
        match self.state.known_accounts.get(&aid) {
            Some(acc) => {
                let missing_name = acc.name.trim().is_empty() || acc.name.starts_with("User #");
                let missing_avatar = acc.avatar_url.trim().is_empty();
                missing_name || missing_avatar
            }
            None => true,
        }
    }

    /// Collect every `account_id` referenced in `room_id` (room members, message senders, and
    /// `[To:aid]`/`[rp aid=]`/`[picon:aid]`/`[qtmeta aid=]` tags in pre-parsed BBCode AST)
    /// that still needs profile hydration via `load_account_info`.
    fn collect_missing_account_ids_for_room(
        &self,
        room_id: u64,
        extra_messages: &[ChatMessage],
    ) -> Vec<u64> {
        let mut raw_ids: Vec<u64> = Vec::new();
        if let Some(room) = self.state.rooms.iter().find(|r| r.room_id == room_id) {
            raw_ids.extend_from_slice(&room.member_ids);
            raw_ids.extend(room.member_roles.keys().copied());
            if let Some(pid) = room.direct_partner_id {
                raw_ids.push(pid);
            }
        }
        for m in self.state.members_for_room(room_id) {
            raw_ids.push(m.account_id);
        }
        if let Some(msgs) = self.state.messages_by_room.get(&room_id) {
            for msg in msgs {
                raw_ids.push(msg.account_id);
                collect_account_ids_from_bbnodes(&msg.parsed_nodes, &mut raw_ids);
            }
        }
        for msg in extra_messages {
            raw_ids.push(msg.account_id);
            collect_account_ids_from_bbnodes(&msg.parsed_nodes, &mut raw_ids);
        }

        let mut seen = HashSet::new();
        let mut missing = Vec::new();
        for aid in raw_ids {
            if seen.insert(aid) && self.account_needs_hydration(aid) {
                missing.push(aid);
            }
        }
        missing
    }

    fn fetch_missing_accounts(&mut self, ids: Vec<u64>) -> Task<AppMsg> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        let mut to_fetch: Vec<u64> = Vec::new();
        for aid in ids {
            if self.account_needs_hydration(aid) && !to_fetch.contains(&aid) {
                self.state.accounts_inflight.insert(aid);
                to_fetch.push(aid);
            }
        }
        if to_fetch.is_empty() {
            return Task::none();
        }
        let requested_ids = to_fetch.clone();
        Task::perform(
            async move { client.load_account_info(&to_fetch).await },
            move |result| AppMsg::AccountsInfoLoaded {
                requested_ids,
                result,
            },
        )
    }

    fn backfill_room_messages_from_known_accounts(&mut self, room_id: u64) {
        let Some(msgs) = self.state.messages_by_room.get_mut(&room_id) else {
            return;
        };
        for msg in msgs.iter_mut() {
            if let Some(acc) = self.state.known_accounts.get(&msg.account_id) {
                if !acc.name.trim().is_empty()
                    && (msg.sender_name.trim().is_empty() || msg.sender_name.starts_with("User #"))
                {
                    msg.sender_name = acc.name.clone();
                }
                if !acc.avatar_url.trim().is_empty() && msg.sender_avatar_url.trim().is_empty() {
                    msg.sender_avatar_url = acc.avatar_url.clone();
                }
            }
        }
    }

    fn backfill_all_from_known_accounts(&mut self) {
        for members in self.state.room_members.values_mut() {
            for m in members.iter_mut() {
                if let Some(acc) = self.state.known_accounts.get(&m.account_id) {
                    if !acc.name.trim().is_empty()
                        && (m.name.trim().is_empty() || m.name.starts_with("User #"))
                    {
                        m.name = acc.name.clone();
                    }
                    if !acc.avatar_url.trim().is_empty() && m.avatar_url.trim().is_empty() {
                        m.avatar_url = acc.avatar_url.clone();
                    }
                    if !acc.chatwork_id.trim().is_empty() && m.chatwork_id.trim().is_empty() {
                        m.chatwork_id = acc.chatwork_id.clone();
                    }
                    if !acc.organization_name.trim().is_empty()
                        && m.organization_name.trim().is_empty()
                    {
                        m.organization_name = acc.organization_name.clone();
                    }
                    if !acc.department.trim().is_empty() && m.department.trim().is_empty() {
                        m.department = acc.department.clone();
                    }
                }
            }
        }
        let room_ids: Vec<u64> = self.state.messages_by_room.keys().copied().collect();
        for rid in room_ids {
            self.backfill_room_messages_from_known_accounts(rid);
        }
        for tasks in self.state.tasks_by_room.values_mut() {
            for t in tasks.iter_mut() {
                if let Some(acc) = self.state.known_accounts.get(&t.assignee_account_id) {
                    if !acc.name.trim().is_empty()
                        && (t.assignee_name.trim().is_empty()
                            || t.assignee_name.starts_with("User #"))
                    {
                        t.assignee_name = acc.name.clone();
                    }
                    if !acc.avatar_url.trim().is_empty()
                        && t.assignee_avatar_url.trim().is_empty()
                    {
                        t.assignee_avatar_url = acc.avatar_url.clone();
                    }
                }
                if let Some(acc) = self.state.known_accounts.get(&t.assigned_by_account_id) {
                    if !acc.name.trim().is_empty()
                        && (t.assigned_by_name.trim().is_empty()
                            || t.assigned_by_name.starts_with("User #"))
                    {
                        t.assigned_by_name = acc.name.clone();
                    }
                }
                for gm in &mut t.group_assignments {
                    if let Some(acc) = self.state.known_accounts.get(&gm.account_id) {
                        if !acc.name.trim().is_empty()
                            && (gm.name.trim().is_empty() || gm.name.starts_with("User #"))
                        {
                            gm.name = acc.name.clone();
                        }
                        if !acc.avatar_url.trim().is_empty() && gm.avatar_url.trim().is_empty() {
                            gm.avatar_url = acc.avatar_url.clone();
                        }
                    }
                }
            }
        }
        if let ActiveModal::TasksAndBookmarks(ref mut tm) = self.state.active_modal {
            for t in &mut tm.my_tasks {
                if let Some(acc) = self.state.known_accounts.get(&t.assignee_account_id) {
                    if !acc.name.trim().is_empty()
                        && (t.assignee_name.trim().is_empty()
                            || t.assignee_name.starts_with("User #"))
                    {
                        t.assignee_name = acc.name.clone();
                    }
                    if !acc.avatar_url.trim().is_empty() && t.assignee_avatar_url.trim().is_empty()
                    {
                        t.assignee_avatar_url = acc.avatar_url.clone();
                    }
                }
                if let Some(acc) = self.state.known_accounts.get(&t.assigned_by_account_id) {
                    if !acc.name.trim().is_empty()
                        && (t.assigned_by_name.trim().is_empty()
                            || t.assigned_by_name.starts_with("User #"))
                    {
                        t.assigned_by_name = acc.name.clone();
                    }
                }
                for gm in &mut t.group_assignments {
                    if let Some(acc) = self.state.known_accounts.get(&gm.account_id) {
                        if !acc.name.trim().is_empty()
                            && (gm.name.trim().is_empty() || gm.name.starts_with("User #"))
                        {
                            gm.name = acc.name.clone();
                        }
                        if !acc.avatar_url.trim().is_empty() && gm.avatar_url.trim().is_empty() {
                            gm.avatar_url = acc.avatar_url.clone();
                        }
                    }
                }
            }
        }
        if let ActiveModal::GlobalSearch(ref mut gs) = self.state.active_modal {
            for hit in &mut gs.results {
                if let Some(acc) = self.state.known_accounts.get(&hit.account_id) {
                    if !acc.name.trim().is_empty()
                        && (hit.sender_name.trim().is_empty()
                            || hit.sender_name.starts_with("User #"))
                    {
                        hit.sender_name = acc.name.clone();
                    }
                }
            }
        }
    }

    fn fetch_inline_file_media(
        &mut self,
        room_id: u64,
        file_ids: Vec<(u64, Option<String>)>,
    ) -> Task<AppMsg> {
        let (Some(ref store), Some(ref client)) = (&self.storage, &self.client) else {
            return Task::none();
        };
        let base_url = self.state.host_url.clone();
        let http = client.http_client().clone();
        let mut tasks = Vec::new();
        let mut seen_fids = HashSet::new();

        for (file_id, maybe_filename) in file_ids {
            if file_id == 0 || !seen_fids.insert(file_id) {
                continue;
            }
            let file_item = self
                .state
                .files_by_room
                .get(&room_id)
                .and_then(|list| list.iter().find(|f| f.file_id == file_id))
                .cloned();

            // Skip non-image `[download:FID]doc.pdf[/download]` entries unless they have a thumbnail.
            let is_image_or_preview = match (&maybe_filename, &file_item) {
                (_, Some(f)) => {
                    f.category == FileCategory::Images
                        || f.thumbnail_url.as_deref().is_some_and(|u| !u.is_empty())
                }
                (Some(name), None) => matches!(
                    file_preview::classify_file(name, ""),
                    DomainFileCategory::Image
                ),
                (None, None) => true, // Bare `[preview id=FID]` is always an inline image preview
            };
            if !is_image_or_preview {
                continue;
            }

            let file_key = format!("file:{file_id}");
            if !self.should_fetch_media_key(&file_key) {
                continue;
            }

            // Build ordered, deduplicated trusted candidate URLs:
            // thumbnail_url -> preview_file.php (lightweight preview FIRST!) -> download_url -> download_file.php
            let mut candidates: Vec<String> = Vec::new();
            let mut seen_urls: HashSet<String> = HashSet::new();
            let mut push_candidate = |raw: &str| {
                let resolved = resolve_chatwork_asset_url(&base_url, raw);
                if !resolved.is_empty() && seen_urls.insert(resolved.clone()) {
                    candidates.push(resolved);
                }
            };
            if let Some(ref f) = file_item {
                if let Some(ref thumb) = f.thumbnail_url {
                    push_candidate(thumb);
                }
            }
            push_candidate(&api_files::build_preview_url(&base_url, file_id));
            if let Some(ref f) = file_item {
                if let Some(ref dl) = f.download_url {
                    push_candidate(dl);
                }
            }
            push_candidate(&api_files::build_download_url(&base_url, file_id));

            if candidates.is_empty() {
                continue;
            }

            let mut keys: Vec<String> = vec![file_key.clone()];
            for u in &candidates {
                if !keys.contains(u) {
                    keys.push(u.clone());
                }
            }

            if let Some(handle) = store
                .media
                .get_memory_handle_sized(&file_key, INLINE_THUMB_MAX_DECODED_DIMENSION)
                .filter(|h| !is_tiny_image_handle(h) || candidates.len() <= 1)
            {
                for k in keys {
                    self.state.media_inflight.remove(&k);
                    self.state.media_failed_at.remove(&k);
                    self.state.insert_media_handle(k, handle.clone());
                }
                continue;
            }

            for k in &keys {
                self.state.media_inflight.insert(k.clone());
            }

            let media = store.media.clone();
            let http_clone = http.clone();
            let cache_key = file_key;
            tasks.push(Task::perform(
                async move {
                    let mut tiny_fallback: Option<iced::widget::image::Handle> = None;
                    let total = candidates.len();
                    for (idx, url) in candidates.iter().enumerate() {
                        match media
                            .get_or_fetch_handle_sized_with_client(
                                &cache_key,
                                url,
                                &http_clone,
                                INLINE_THUMB_MAX_DECODED_DIMENSION,
                            )
                            .await
                        {
                            Ok(handle) => {
                                if is_tiny_image_handle(&handle) && idx + 1 < total {
                                    // Avoid pixelated inline previews when a tiny placeholder thumbnail
                                    // was returned and higher-res download candidates remain.
                                    tiny_fallback.get_or_insert(handle);
                                    let _ = media.remove(&cache_key).await;
                                    continue;
                                }
                                return Some(handle);
                            }
                            Err(err) => {
                                warn!("Inline media fetch attempt failed (key={cache_key}, url={url}): {err}");
                            }
                        }
                    }
                    tiny_fallback
                },
                move |handle| AppMsg::MediaBatchLoaded { keys, handle },
            ));
        }

        Task::batch(tasks)
    }

    fn fetch_inline_media_for_messages(
        &mut self,
        room_id: u64,
        messages: &[ChatMessage],
    ) -> Task<AppMsg> {
        const MAX_INLINE_THUMB_PREFETCH: usize = 12;
        let mut combined: Vec<(u64, Option<String>)> = Vec::new();
        let mut seen: HashMap<u64, usize> = HashMap::new();
        // Walk newest -> oldest so only the most recent 12 inline image thumbnails prefetch automatically.
        for msg in messages.iter().rev() {
            for (fid, maybe_name) in bbcode::extract_media_file_ids_from_raw(&msg.body) {
                if let Some(&idx) = seen.get(&fid) {
                    if combined[idx].1.is_none() && maybe_name.is_some() {
                        combined[idx].1 = maybe_name;
                    }
                } else if combined.len() < MAX_INLINE_THUMB_PREFETCH {
                    seen.insert(fid, combined.len());
                    combined.push((fid, maybe_name));
                }
            }
            if combined.len() >= MAX_INLINE_THUMB_PREFETCH {
                break;
            }
        }
        if combined.is_empty() {
            Task::none()
        } else {
            self.fetch_inline_file_media(room_id, combined)
        }
    }

    fn sync_room_roles_from_members(&mut self, room_id: u64, members: &[RoomMember]) {
        let my_id = self.state.my_account_id();
        let mut became_readonly_active = false;
        if let Some(room) = self.state.rooms.iter_mut().find(|r| r.room_id == room_id) {
            for m in members {
                if m.account_id == 0 {
                    continue;
                }
                room.member_roles.insert(m.account_id, m.role);
                if !room.member_ids.contains(&m.account_id) {
                    room.member_ids.push(m.account_id);
                }
                if my_id > 0 && m.account_id == my_id {
                    room.role = m.role;
                }
            }
            if self.state.active_room_id == Some(room_id) && room.is_readonly() {
                became_readonly_active = true;
            }
        }
        if became_readonly_active {
            self.state.composer.expanded = false;
        }
    }

    fn fetch_messages_media(&mut self, room_id: u64, messages: &[ChatMessage]) -> Task<AppMsg> {
        let mut avatar_urls: Vec<String> = Vec::new();
        let mut ref_ids: Vec<u64> = Vec::new();
        for m in messages {
            if !m.sender_avatar_url.is_empty() {
                avatar_urls.push(m.sender_avatar_url.clone());
            }
            collect_account_ids_from_bbnodes(&m.parsed_nodes, &mut ref_ids);
        }
        for aid in ref_ids {
            let av = self.state.resolve_account_avatar_url(aid);
            if !av.is_empty() {
                avatar_urls.push(av);
            }
        }
        let mut tasks = Vec::new();
        if !avatar_urls.is_empty() {
            tasks.push(self.fetch_media_urls(avatar_urls));
        }
        let anim_filenames = collect_emoticon_filenames_from_messages(messages);
        if !anim_filenames.is_empty() {
            tasks.push(self.fetch_animated_emoticons_by_filenames(anim_filenames));
        }
        tasks.push(self.fetch_inline_media_for_messages(room_id, messages));
        Task::batch(tasks)
    }

    fn merge_room_files(&mut self, room_id: u64, incoming: Vec<FileItem>) {
        if incoming.is_empty() {
            return;
        }
        let entry = self.state.files_by_room.entry(room_id).or_default();
        for item in incoming {
            if let Some(existing) = entry.iter_mut().find(|f| f.file_id == item.file_id) {
                // Preserve richer fields if either side has URLs/filename
                if existing.thumbnail_url.is_none() && item.thumbnail_url.is_some() {
                    existing.thumbnail_url = item.thumbnail_url;
                } else if item.thumbnail_url.is_some() {
                    existing.thumbnail_url = item.thumbnail_url;
                }
                if item.download_url.is_some() {
                    existing.download_url = item.download_url;
                }
                if !item.filename.is_empty() {
                    existing.filename = item.filename;
                }
                if item.filesize > 0 {
                    existing.filesize = item.filesize;
                }
                if item.upload_time > 0 {
                    existing.upload_time = item.upload_time;
                }
                if !item.uploader_name.is_empty() {
                    existing.uploader_name = item.uploader_name;
                }
                existing.category = item.category;
            } else {
                entry.push(item);
            }
        }
        entry.sort_by(|a, b| b.upload_time.cmp(&a.upload_time).then(b.file_id.cmp(&a.file_id)));
    }

    fn is_room_active_and_focused(&self, room_id: u64) -> bool {
        #[cfg(windows)]
        let os_fg_matches = if self.window_hwnd != 0 {
            let fg = unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() as isize
            };
            Some(fg == self.window_hwnd)
        } else {
            None
        };
        #[cfg(not(windows))]
        let os_fg_matches: Option<bool> = None;

        evaluate_room_active_and_focused(
            self.state.active_room_id,
            room_id,
            self.state.window_focused,
            self.window_hidden,
            os_fg_matches,
        )
    }

    fn resolve_notification_avatar_arg(&self, avatar_url: &str) -> Option<String> {
        let resolved = resolve_chatwork_asset_url(&self.state.host_url, avatar_url);
        if resolved.is_empty() {
            return None;
        }
        if let Some(ref store) = self.storage {
            if store.media.has_on_disk(&resolved) {
                let path = store.media.disk_path_for_key(&resolved);
                if path.is_file() {
                    return Some(path.to_string_lossy().into_owned());
                }
            }
        }
        Some(resolved)
    }

    fn fire_desktop_notification(
        &mut self,
        room_id: u64,
        message_id: Option<&str>,
        title: &str,
        body: &str,
        avatar_url: &str,
    ) {
        if let Some(mid) = message_id.filter(|s| !s.is_empty()) {
            if self
                .last_notified_message_id
                .get(&room_id)
                .is_some_and(|prev| prev == mid)
            {
                return;
            }
            self.last_notified_message_id
                .insert(room_id, mid.to_string());
        }
        self.last_notified_room_at.insert(room_id, Instant::now());

        let target = match message_id.filter(|s| !s.is_empty()) {
            Some(mid) => format!("#!rid{room_id}-{mid}"),
            None => format!("#!rid{room_id}"),
        };
        let safe_body = if body.trim().is_empty() {
            "Tin nhắn mới"
        } else {
            body
        };
        let avatar_arg = self.resolve_notification_avatar_arg(avatar_url);
        let icon_variant = self.state.config.icon_variant();

        crate::notification::show_notification_host(
            title,
            safe_body,
            self.host_tx.clone(),
            self.state.total_unread_count,
            message_id.map(str::to_string),
            Some(target),
            avatar_arg.as_deref(),
            Some(icon_variant.as_str()),
        );

        if !self.state.window_focused || self.window_hidden {
            #[cfg(windows)]
            if self.window_hwnd != 0 {
                crate::taskbar::flash_window_hwnd(self.window_hwnd);
            }
            #[cfg(target_os = "macos")]
            {
                crate::taskbar::flash_window_hwnd(0);
            }
        }
    }

    fn maybe_notify_on_unread_increase(
        &mut self,
        room_id: u64,
        prev_unread: u32,
        new_unread: u32,
        prev_mention: u32,
        new_mention: u32,
    ) -> Task<AppMsg> {
        let unread_delta = new_unread.saturating_sub(prev_unread);
        let mention_delta = new_mention.saturating_sub(prev_mention);
        if unread_delta == 0 && mention_delta == 0 {
            return Task::none();
        }
        if self.is_room_active_and_focused(room_id) {
            return Task::none();
        }
        let (is_muted, room_name, room_icon) = self
            .state
            .rooms
            .iter()
            .find(|r| r.room_id == room_id)
            .map(|r| (r.is_muted, r.name.clone(), r.icon_url.clone()))
            .unwrap_or_else(|| {
                (
                    self.state.config.muted_room_ids.contains(&room_id),
                    format!("Chat #{room_id}"),
                    String::new(),
                )
            });
        if is_muted {
            return Task::none();
        }
        // Coalesce if `SyncEvent::NewMessages` already notified for this room moments ago.
        if self
            .last_notified_room_at
            .get(&room_id)
            .is_some_and(|at| at.elapsed() < NOTIFICATION_DEDUP_WINDOW)
        {
            return Task::none();
        }

        let is_mention = mention_delta > 0;
        if let Some(client) = self.client.clone() {
            let my_id = self.state.my_account_id();
            let mut known_ids: HashSet<u64> = HashSet::new();
            if let Some(ref me) = self.state.my_profile {
                if me.account_id > 0 && !me.name.trim().is_empty() && !me.name.starts_with("User #")
                {
                    known_ids.insert(me.account_id);
                }
            }
            for (&aid, acc) in &self.state.known_accounts {
                if aid > 0 && !acc.name.trim().is_empty() && !acc.name.starts_with("User #") {
                    known_ids.insert(aid);
                }
            }
            for c in &self.state.contacts {
                if c.account_id > 0 && !c.name.trim().is_empty() && !c.name.starts_with("User #") {
                    known_ids.insert(c.account_id);
                }
            }
            for members in self.state.room_members.values() {
                for m in members {
                    if m.account_id > 0
                        && !m.name.trim().is_empty()
                        && !m.name.starts_with("User #")
                    {
                        known_ids.insert(m.account_id);
                    }
                }
            }
            return Task::perform(
                async move {
                    let mut res = client.load_chat(room_id, None, None, 3).await;
                    if let Ok(ref mut resp) = res {
                        let mut resp_known: HashSet<u64> = resp
                            .accounts
                            .iter()
                            .filter(|a| !a.name.trim().is_empty() && !a.name.starts_with("User #"))
                            .map(|a| a.account_id)
                            .collect();
                        resp_known.extend(known_ids.iter().copied());
                        if let Some(latest) = resp
                            .messages
                            .iter()
                            .filter(|m| m.account_id != my_id)
                            .max_by_key(|m| (m.send_time, m.message_id.parse::<u64>().unwrap_or(0)))
                        {
                            let mut ref_ids: Vec<u64> = Vec::new();
                            if latest.account_id > 0 {
                                ref_ids.push(latest.account_id);
                            }
                            let parsed = bbcode::parse_bbcode(&latest.body);
                            collect_account_ids_from_bbnodes(&parsed, &mut ref_ids);
                            let mut missing: Vec<u64> = Vec::new();
                            for aid in ref_ids {
                                if aid > 0 && !resp_known.contains(&aid) && !missing.contains(&aid)
                                {
                                    missing.push(aid);
                                }
                            }
                            if !missing.is_empty() {
                                if let Ok(Ok(extra_accounts)) = tokio::time::timeout(
                                    Duration::from_millis(1200),
                                    client.load_account_info(&missing),
                                )
                                .await
                                {
                                    resp.accounts.extend(extra_accounts);
                                }
                            }
                        }
                    }
                    res
                },
                move |result| AppMsg::NotificationPreviewFetched {
                    room_id,
                    room_name,
                    unread_delta,
                    is_mention,
                    result,
                },
            );
        }

        let body = if is_mention {
            "Có lượt nhắc đến bạn (TO)".to_string()
        } else if unread_delta > 1 {
            format!("Bạn có {unread_delta} tin nhắn mới")
        } else {
            "Bạn có tin nhắn mới".to_string()
        };
        self.fire_desktop_notification(room_id, None, &room_name, &body, &room_icon);
        Task::none()
    }

    fn fetch_tasks_and_bookmarks(&self) -> Task<AppMsg> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        Task::perform(
            async move {
                let (tasks, bookmarks) =
                    tokio::join!(client.get_my_tasks(None), client.get_bookmarks());
                (tasks, bookmarks)
            },
            |(tasks, bookmarks)| AppMsg::TasksGlobalRaw { tasks, bookmarks },
        )
    }

    fn merge_tasks_into_room_cache(&mut self, tasks: &[TaskItem]) {
        for task in tasks {
            let entry = self.state.tasks_by_room.entry(task.room_id).or_default();
            if let Some(existing) = entry.iter_mut().find(|t| t.task_id == task.task_id) {
                *existing = task.clone();
            } else {
                entry.push(task.clone());
            }
        }
    }

    fn collect_cached_my_tasks(&self) -> Vec<TaskItem> {
        let mut by_id: HashMap<u64, TaskItem> = HashMap::new();
        for list in self.state.tasks_by_room.values() {
            for t in list {
                by_id.insert(t.task_id, t.clone());
            }
        }
        let mut out: Vec<TaskItem> = by_id.into_values().collect();
        out.sort_by_key(|t| {
            (
                t.status == TaskStatus::Done,
                t.limit_time.unwrap_or(i64::MAX),
                t.task_id,
            )
        });
        out
    }

    fn collect_cached_bookmarks(&self) -> Vec<BookmarkItem> {
        let mut by_key: HashMap<(u64, String), BookmarkItem> = HashMap::new();
        for b in &self.state.bookmarks {
            by_key.insert((b.room_id, b.message_id.clone()), b.clone());
        }
        for (&room_id, msgs) in &self.state.messages_by_room {
            let room_name = self
                .state
                .rooms
                .iter()
                .find(|r| r.room_id == room_id)
                .map(|r| r.name.clone())
                .unwrap_or_else(|| format!("Room #{room_id}"));
            for m in msgs {
                if m.is_bookmarked {
                    by_key
                        .entry((room_id, m.message_id.clone()))
                        .or_insert_with(|| BookmarkItem {
                            bookmark_id: format!("{room_id}-{}", m.message_id),
                            room_id,
                            room_name: room_name.clone(),
                            message_id: m.message_id.clone(),
                            account_id: m.account_id,
                            sender_name: m.sender_name.clone(),
                            body: m.body.clone(),
                            send_time: m.send_time,
                        });
                }
            }
        }
        let mut out: Vec<BookmarkItem> = by_key.into_values().collect();
        out.sort_by(|a, b| {
            b.send_time
                .cmp(&a.send_time)
                .then_with(|| b.message_id.cmp(&a.message_id))
        });
        out
    }

    fn persist_categories_async(&self) {
        let Some(ref store) = self.storage else {
            return;
        };
        let cats: Vec<Category> = self
            .state
            .categories
            .iter()
            .enumerate()
            .map(|(idx, c)| Category {
                id: c.id.clone(),
                name: c.name.clone(),
                room_ids: c.room_ids.clone(),
                sort_order: idx,
            })
            .collect();
        let db = store.db.clone();
        tokio::spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                let _ = db.replace_categories(cats.iter().map(|c| (c.id.as_str(), c)));
            })
            .await;
        });
    }

    fn apply_app_icon_variant(&mut self, variant: AppIconVariant) -> Task<AppMsg> {
        self.state.config.set_icon_variant(variant);
        self.state.config.save();
        let variant_str = variant.as_str();

        if let Some(ref tray) = self.tray_icon {
            let _ = crate::tray::set_tray_icon_variant(tray, variant_str);
        }
        #[cfg(windows)]
        crate::notification::update_app_icon_registry(variant_str);
        #[cfg(target_os = "macos")]
        crate::taskbar::set_macos_dock_icon_for_variant(variant_str);

        if let Some(id) = self.state.window_id {
            let (rgba, w, h) = crate::tray::load_window_icon_rgba_for_variant(variant_str);
            if let Ok(icon) = window::icon::from_rgba(rgba, w, h) {
                return window::set_icon(id, icon);
            }
        }
        Task::none()
    }

    fn adjust_zoom(&mut self, delta: f64) -> Task<AppMsg> {
        let next = ((self.state.config.zoom_factor + delta) * 10.0).round() / 10.0;
        self.set_zoom(next)
    }

    fn set_zoom(&mut self, zoom: f64) -> Task<AppMsg> {
        self.state.config.zoom_factor = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        self.state.config.save();
        Task::none()
    }

    fn present_main_window(&mut self) -> Task<AppMsg> {
        self.window_hidden = false;
        #[cfg(any(windows, target_os = "macos"))]
        if self.window_hwnd != 0 || cfg!(target_os = "macos") {
            crate::taskbar::stop_flash_window_hwnd(self.window_hwnd);
            crate::taskbar::present_window_hwnd(self.window_hwnd);
        }
        if let Some(id) = self.state.window_id {
            Task::batch([
                window::set_mode(id, window::Mode::Windowed),
                window::gain_focus(id),
            ])
        } else {
            Task::none()
        }
    }

    fn sync_os_badges(&mut self) {
        let count = self.state.total_unread_count;
        if let Some(ref tray) = self.tray_icon {
            crate::tray::set_tray_unread_tooltip(tray, count);
        }
        if self.window_hwnd != 0 || cfg!(target_os = "macos") {
            self.taskbar_mgr.set_badge_hwnd(self.window_hwnd, count);
        }
    }

    fn transition_session_expired(&mut self, reason: String) {
        if let Some(mut handle) = self.sync_handle.take() {
            handle.stop();
        }
        self.state.sync_status = SyncStatus::Disconnected;
        self.state.auth = AuthState::SessionExpired { message: reason };
    }

    fn handle_api_error(&mut self, prefix: &str, err: ApiError) -> Task<AppMsg> {
        if err.is_session_expired() {
            self.transition_session_expired(err.to_string());
            Task::none()
        } else {
            self.toast(format!("{prefix}: {err}"), ToastKind::Error)
        }
    }

    fn toast(&mut self, message: impl Into<String>, kind: ToastKind) -> Task<AppMsg> {
        let id = self.state.push_toast(message, kind);
        Task::perform(
            async move {
                tokio::time::sleep(Duration::from_secs(4)).await;
            },
            move |_| AppMsg::Ui(UiMessage::DismissToast(id)),
        )
    }

    fn persist_folder_prefs(&self) {
        self.state.config.save();
        if let Some(ref store) = self.storage {
            let aid = self.state.my_account_id();
            if aid > 0 {
                let _ = store
                    .db
                    .save_folder_prefs(&aid.to_string(), &self.state.config.folder_prefs);
            }
        }
    }

    fn persist_draft_async(&self, room_id: u64, draft: String) {
        if let Some(ref store) = self.storage {
            let db = store.db.clone();
            tokio::spawn(async move {
                let _ = tokio::task::spawn_blocking(move || db.save_draft(room_id, &draft)).await;
            });
        }
    }

    fn persist_room_sticky_async(&self, room_id: u64, sticky: bool) {
        let Some(ref store) = self.storage else {
            return;
        };
        let db = store.db.clone();
        tokio::spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(Some(mut cached)) = db.get_room::<Room>(room_id) {
                    cached.sticky = sticky;
                    let _ = db.put_room(room_id, &cached);
                }
            })
            .await;
        });
    }

    fn persist_room_messages_async(&self, room_id: u64) {
        let Some(ref store) = self.storage else {
            return;
        };
        let Some(msgs) = self.state.messages_by_room.get(&room_id) else {
            return;
        };
        let api_msgs: Vec<Message> = msgs
            .iter()
            .filter(|m| is_persistable_message_id(&m.message_id))
            .map(|m| Message {
                message_id: m.message_id.clone(),
                room_id: m.room_id,
                account_id: m.account_id,
                body: m.body.clone(),
                send_time: m.send_time,
                update_time: m.update_time,
                reactions: m
                    .reactions
                    .iter()
                    .map(|r| Reaction {
                        reaction_type: r.reaction_type.clone(),
                        count: r.count,
                        account_ids: r.account_ids.clone(),
                        reacted_by_me: r.reacted_by_me,
                    })
                    .collect(),
                is_deleted: m.is_deleted,
                is_bookmarked: m.is_bookmarked,
            })
            .collect();
        let db = store.db.clone();
        tokio::spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                db.save_room_messages_capped(
                    room_id,
                    &api_msgs,
                    crate::storage::DEFAULT_MAX_CACHED_MESSAGES_PER_ROOM,
                )
            })
            .await;
        });
    }

    fn sibling_ids_for_parent(&self, parent_id: &str) -> Vec<String> {
        if parent_id.is_empty() {
            self.state.folder_tree.iter().map(|n| n.id.clone()).collect()
        } else {
            fn find_children(nodes: &[folders::FolderNode], target: &str) -> Option<Vec<String>> {
                for n in nodes {
                    if n.id == target {
                        return Some(n.children.iter().map(|c| c.id.clone()).collect());
                    }
                    if let Some(found) = find_children(&n.children, target) {
                        return Some(found);
                    }
                }
                None
            }
            find_children(&self.state.folder_tree, parent_id).unwrap_or_default()
        }
    }

    fn shutdown_cleanly(&mut self) {
        info!("Shutting down THK-Chat Native UI cleanly");
        self.stop_mcp_server();
        if let Some(mut handle) = self.sync_handle.take() {
            handle.stop();
        }
        self.state.config.save();
        self.tray_icon = None;
    }

    fn sync_active_theme(&mut self) {
        let all_custom = self.state.all_available_custom_themes();
        let (eff_id, name, pal) = theme::resolve_theme_palette(
            &self.state.config.active_theme_id,
            self.state.config.theme_mode,
            self.state.system_is_dark,
            &all_custom,
        );
        theme::set_active_theme(&name, pal);
        theme::set_chatwork_web_ui_mode(theme::theme_id_uses_web_ui(&eff_id, &all_custom));
    }

    fn reload_all_plugins(&mut self) {
        let mut loaded = crate::plugins::ModuleRegistry::with_builtin_modules().list_manifests();
        let (external, plugin_errors) = domain_plugins::load_external_plugins();
        loaded.extend(external);
        self.state.loaded_plugins = loaded;
        self.state.plugin_errors = plugin_errors;
        let (custom_themes, theme_plugin_errors) = domain_themes::load_custom_theme_plugins();
        self.state.custom_themes = custom_themes;
        self.state.theme_plugin_errors = theme_plugin_errors;
        self.sync_active_theme();
    }

    fn build_plugin_template_vars(
        &self,
        room_id: Option<u64>,
        message: Option<&ChatMessage>,
    ) -> PluginTemplateVars {
        build_plugin_template_vars_from_state(&self.state, room_id, message)
    }

    fn spawn_composer_plugin_action(
        &mut self,
        plugin_id: &str,
        action_id: &str,
        slash_token: Option<String>,
    ) -> Task<AppMsg> {
        let Some(plugin) = self
            .state
            .loaded_plugins
            .iter()
            .find(|p| p.id == plugin_id)
            .cloned()
        else {
            return self.toast(
                format!("Không tìm thấy plugin '{plugin_id}'."),
                ToastKind::Warning,
            );
        };
        if !self.state.is_plugin_enabled(&plugin.id) {
            return self.toast(
                format!("Plugin '{}' đang tắt.", plugin.name),
                ToastKind::Warning,
            );
        }
        let Some(action) = plugin
            .composer_actions
            .iter()
            .find(|a| a.id == action_id)
            .cloned()
        else {
            return self.toast(
                format!("Plugin '{}' không có hành động '{action_id}'.", plugin.name),
                ToastKind::Warning,
            );
        };
        let vars = self.build_plugin_template_vars(self.state.active_room_id, None);
        let ctx = crate::plugins::PluginExecutionContext {
            vars,
            plugin_root_dir: (!plugin.is_builtin_module).then(|| plugin.root_dir.clone()),
            allow_script_execution: self.state.config.allow_plugin_scripts,
        };
        let plugin_name = plugin.name.clone();
        let aid = action.id;
        let spec = action.action;
        Task::perform(
            async move { crate::plugins::execute_plugin_action(plugin, aid, spec, ctx).await },
            move |result| AppMsg::PluginActionFinished {
                plugin_name,
                slash_token,
                result,
            },
        )
    }

    fn spawn_message_plugin_action(
        &mut self,
        plugin_id: &str,
        action_id: &str,
        room_id: u64,
        message_id: &str,
    ) -> Task<AppMsg> {
        let Some(plugin) = self
            .state
            .loaded_plugins
            .iter()
            .find(|p| p.id == plugin_id)
            .cloned()
        else {
            return self.toast(
                format!("Không tìm thấy plugin '{plugin_id}'."),
                ToastKind::Warning,
            );
        };
        if !self.state.is_plugin_enabled(&plugin.id) {
            return self.toast(
                format!("Plugin '{}' đang tắt.", plugin.name),
                ToastKind::Warning,
            );
        }
        let Some(action) = plugin
            .message_actions
            .iter()
            .find(|a| a.id == action_id)
            .cloned()
        else {
            return self.toast(
                format!("Plugin '{}' không có hành động '{action_id}'.", plugin.name),
                ToastKind::Warning,
            );
        };
        let msg_opt = self
            .state
            .messages_by_room
            .get(&room_id)
            .and_then(|list| list.iter().find(|m| m.message_id == message_id));
        let vars = self.build_plugin_template_vars(Some(room_id), msg_opt);
        let ctx = crate::plugins::PluginExecutionContext {
            vars,
            plugin_root_dir: (!plugin.is_builtin_module).then(|| plugin.root_dir.clone()),
            allow_script_execution: self.state.config.allow_plugin_scripts,
        };
        let plugin_name = plugin.name.clone();
        let aid = action.id;
        let spec = action.action;
        Task::perform(
            async move { crate::plugins::execute_plugin_action(plugin, aid, spec, ctx).await },
            move |result| AppMsg::PluginActionFinished {
                plugin_name,
                slash_token: None,
                result,
            },
        )
    }

    fn stop_mcp_server(&mut self) {
        self.mcp_server_gen.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut slot) = self.mcp_server_handle_slot.lock() {
            if let Some(handle) = slot.take() {
                handle.stop();
            }
        }
        self.state.mcp_server_running = false;
        self.state.mcp_server_bound_port = None;
        self.state.mcp_server_error = None;
    }

    fn start_mcp_server_task(&mut self) -> Task<AppMsg> {
        self.stop_mcp_server();
        let needs_key = self
            .mcp_server_runtime
            .secret_key
            .read()
            .map(|k| k.trim().len() < 32)
            .unwrap_or(true);
        if needs_key {
            if let Ok(k) = crate::session::ensure_mcp_server_key() {
                if let Ok(mut g) = self.mcp_server_runtime.secret_key.write() {
                    *g = k;
                }
            }
        }
        self.mcp_server_runtime
            .allow_write_tools
            .store(self.state.config.mcp_server.allow_write_tools, Ordering::Relaxed);
        self.sync_mcp_client();
        self.sync_mcp_snapshot_force();

        let generation = self.mcp_server_gen.load(Ordering::SeqCst);
        let gen_guard = self.mcp_server_gen.clone();
        let port = self.state.config.mcp_server.port;
        let runtime = self.mcp_server_runtime.clone();
        let slot = self.mcp_server_handle_slot.clone();

        Task::perform(
            async move {
                match api_mcp::start_mcp_server(port, runtime).await {
                    Ok(handle) => {
                        let bound_port = handle.bound_port;
                        if let Ok(mut guard) = slot.lock() {
                            if gen_guard.load(Ordering::SeqCst) == generation {
                                *guard = Some(handle);
                            } else {
                                handle.stop();
                            }
                        } else {
                            handle.stop();
                        }
                        AppMsg::McpServerStatusChanged {
                            generation,
                            running: true,
                            port: Some(bound_port),
                            error: None,
                        }
                    }
                    Err(err) => AppMsg::McpServerStatusChanged {
                        generation,
                        running: false,
                        port: None,
                        error: Some(err),
                    },
                }
            },
            |msg| msg,
        )
    }

    fn sync_mcp_client(&self) {
        if let Ok(mut guard) = self.mcp_server_runtime.client.write() {
            *guard = self.client.clone();
        }
    }

    fn sync_mcp_snapshot(&self) {
        if !self.state.mcp_server_running {
            return;
        }
        self.sync_mcp_snapshot_force();
    }

    fn sync_mcp_snapshot_force(&self) {
        let snapshot = build_mcp_workspace_snapshot(&self.state, &self.collect_cached_my_tasks(), &self.collect_cached_bookmarks());
        if let Ok(mut guard) = self.mcp_server_runtime.snapshot.write() {
            *guard = snapshot;
        }
    }

    // ========================================================================
    // DTO <-> UI View-Model Converters
    // ========================================================================

    fn pick_default_room_id(&self) -> Option<u64> {
        self.state
            .rooms
            .iter()
            .min_by_key(|r| {
                let tier = if r.sticky && !r.is_muted && r.mention_num > 0 {
                    0u8
                } else if r.sticky && !r.is_muted && r.unread_num > 0 {
                    1u8
                } else if r.sticky {
                    2u8
                } else if !r.is_muted && r.mention_num > 0 {
                    3u8
                } else if !r.is_muted && r.unread_num > 0 {
                    4u8
                } else if r.is_muted && (r.mention_num > 0 || r.unread_num > 0) {
                    5u8
                } else {
                    6u8
                };
                (tier, std::cmp::Reverse(r.last_update_time), r.server_index)
            })
            .map(|r| r.room_id)
    }

    fn hydrate_direct_rooms_from_contacts(&mut self) -> Vec<String> {
        let mut new_avatar_urls = Vec::new();
        let base_url = self.state.host_url.clone();
        for room in &mut self.state.rooms {
            if room.room_type != RoomType::Direct {
                continue;
            }
            let partner_id = room.direct_partner_id.or_else(|| {
                self.api_contacts
                    .values()
                    .find(|c| c.room_id == Some(room.room_id))
                    .map(|c| c.account_id)
            });
            if let Some(pid) = partner_id {
                room.direct_partner_id = Some(pid);
                if let Some(contact) = self.api_contacts.get(&pid) {
                    if (room.name.trim().is_empty() || room.name.starts_with("Chat #"))
                        && !contact.name.trim().is_empty()
                    {
                        room.name = contact.name.trim().to_string();
                    }
                    if room.icon_url.trim().is_empty() && !contact.avatar_image_url.trim().is_empty()
                    {
                        let resolved =
                            resolve_chatwork_asset_url(&base_url, &contact.avatar_image_url);
                        if !resolved.is_empty() {
                            room.icon_url = resolved.clone();
                            new_avatar_urls.push(resolved);
                        }
                    }
                }
            }
        }
        new_avatar_urls
    }

    fn api_room_to_ui(&self, r: Room, server_index: usize) -> RoomItem {
        let is_muted = r.is_muted || self.state.config.muted_room_ids.contains(&r.room_id);
        let my_id = self.state.my_account_id();

        let direct_partner_id = r
            .mate_account_id
            .filter(|&id| id > 0 && id != my_id)
            .or_else(|| {
                r.member_ids
                    .iter()
                    .copied()
                    .find(|&id| id > 0 && id != my_id)
            })
            .or_else(|| {
                r.members
                    .keys()
                    .copied()
                    .find(|&id| id > 0 && id != my_id)
            })
            .or_else(|| {
                self.api_contacts
                    .values()
                    .find(|c| c.room_id == Some(r.room_id) && c.account_id != my_id)
                    .map(|c| c.account_id)
            });

        let room_type = match r.room_type {
            ApiRoomType::My => RoomType::My,
            ApiRoomType::Direct => RoomType::Direct,
            ApiRoomType::Group => RoomType::Group,
            ApiRoomType::Unknown => {
                if direct_partner_id.is_some() && r.member_ids.len() <= 2 {
                    RoomType::Direct
                } else {
                    RoomType::Group
                }
            }
        };

        let mut name = r.name.trim().to_string();
        if name.is_empty() {
            name = match room_type {
                RoomType::My => self
                    .state
                    .my_profile
                    .as_ref()
                    .map(|p| {
                        let trimmed = p.name.trim();
                        if trimmed.is_empty() {
                            "My Chat".to_string()
                        } else {
                            format!("{trimmed} (My Chat)")
                        }
                    })
                    .unwrap_or_else(|| "My Chat".to_string()),
                RoomType::Direct => direct_partner_id
                    .and_then(|pid| {
                        self.api_contacts
                            .get(&pid)
                            .map(|c| c.name.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                self.state
                                    .contacts
                                    .iter()
                                    .find(|c| c.account_id == pid)
                                    .map(|c| c.name.trim().to_string())
                                    .filter(|s| !s.is_empty())
                            })
                    })
                    .unwrap_or_else(|| format!("Chat #{}", r.room_id)),
                RoomType::Group => format!("Group #{}", r.room_id),
            };
        }

        let mut icon_url = if room_type == RoomType::Group {
            resolve_chatwork_room_icon_url(&self.state.host_url, &r.icon_path)
        } else {
            resolve_chatwork_asset_url(&self.state.host_url, &r.icon_path)
        };
        if icon_url.is_empty() {
            icon_url = match room_type {
                RoomType::My => self
                    .state
                    .my_profile
                    .as_ref()
                    .map(|p| p.avatar_url.clone())
                    .unwrap_or_default(),
                RoomType::Direct => direct_partner_id
                    .and_then(|pid| {
                        self.api_contacts
                            .get(&pid)
                            .map(|c| {
                                resolve_chatwork_asset_url(&self.state.host_url, &c.avatar_image_url)
                            })
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                self.state
                                    .contacts
                                    .iter()
                                    .find(|c| c.account_id == pid)
                                    .map(|c| c.avatar_url.trim().to_string())
                                    .filter(|s| !s.is_empty())
                            })
                    })
                    .unwrap_or_default(),
                RoomType::Group => String::new(),
            };
        }

        let mut member_roles: HashMap<u64, RoomRole> = HashMap::new();
        for (&aid, &role) in &r.members {
            if aid > 0 {
                member_roles.insert(aid, api_role_to_ui(role));
            }
        }
        for (&aid, &role) in &r.member_roles {
            if aid > 0 {
                member_roles.insert(aid, api_role_to_ui(role));
            }
        }
        let mut member_ids = r.member_ids;
        for &aid in member_roles.keys() {
            if !member_ids.contains(&aid) {
                member_ids.push(aid);
            }
        }

        RoomItem {
            room_id: r.room_id,
            name,
            room_type,
            role: api_role_to_ui(r.role),
            sticky: r.sticky,
            unread_num: r.unread_num,
            mention_num: r.mention_num,
            mytask_num: r.mytask_num,
            message_num: r.message_num.min(u32::MAX as u64) as u32,
            file_num: r.file_num,
            task_num: r.task_num,
            icon_url,
            description: r.description,
            last_update_time: r.last_update_time,
            last_message_preview: String::new(),
            is_muted,
            server_index,
            member_ids,
            member_roles,
            direct_partner_id,
            invite_url: r.invite_link_url,
            invite_enabled: r.invite_link_enabled,
            invite_need_acceptance: true,
        }
    }

    fn api_message_to_ui(&self, m: Message) -> ChatMessage {
        api_message_to_ui_from_state(&self.state, &self.api_contacts, m)
    }

    fn api_task_to_ui(&self, t: ApiTask) -> TaskItem {
        let room_name = self
            .state
            .rooms
            .iter()
            .find(|r| r.room_id == t.room_id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| format!("Room #{}", t.room_id));
        let assignee_name = self.state.resolve_account_name(t.account_id);
        let assigned_by_name = self.state.resolve_account_name(t.assigned_by_account_id);
        let resolved_assignee_av = self.state.resolve_account_avatar_url(t.account_id);
        let assignee_avatar_url = if !resolved_assignee_av.is_empty() {
            resolved_assignee_av
        } else {
            self.api_contacts
                .get(&t.account_id)
                .map(|c| resolve_chatwork_asset_url(&self.state.host_url, &c.avatar_image_url))
                .unwrap_or_default()
        };
        let group_assignments: Vec<TaskGroupMember> = t
            .group_assignments
            .into_iter()
            .map(|ga| {
                let name = self.state.resolve_account_name(ga.account_id);
                let resolved_av = self.state.resolve_account_avatar_url(ga.account_id);
                let avatar_url = if !resolved_av.is_empty() {
                    resolved_av
                } else {
                    self.api_contacts
                        .get(&ga.account_id)
                        .map(|c| {
                            resolve_chatwork_asset_url(&self.state.host_url, &c.avatar_image_url)
                        })
                        .unwrap_or_default()
                };
                TaskGroupMember {
                    task_id: ga.task_id,
                    account_id: ga.account_id,
                    name,
                    avatar_url,
                    status: match ga.status {
                        ApiTaskStatus::Open => TaskStatus::Open,
                        ApiTaskStatus::Done => TaskStatus::Done,
                    },
                }
            })
            .collect();
        let parsed_nodes = bbcode::parse_bbcode(&t.body);
        TaskItem {
            task_id: t.task_id,
            room_id: t.room_id,
            room_name,
            assigned_by_account_id: t.assigned_by_account_id,
            assigned_by_name,
            assignee_account_id: t.account_id,
            assignee_name,
            assignee_avatar_url,
            message_id: t.message_id.unwrap_or_default(),
            body: t.body,
            parsed_nodes,
            limit_time: (t.limit_time > 0).then_some(t.limit_time),
            limit_type: match t.limit_type {
                ApiTaskLimitType::None => TaskLimitType::None,
                ApiTaskLimitType::Date => TaskLimitType::Date,
                ApiTaskLimitType::Time => TaskLimitType::Time,
            },
            status: match t.status {
                ApiTaskStatus::Open => TaskStatus::Open,
                ApiTaskStatus::Done => TaskStatus::Done,
            },
            group_key: t.group_key,
            group_assignments,
        }
    }

    fn api_file_to_ui(&self, f: FileAttachment) -> FileItem {
        let cat = match file_preview::classify_file(&f.filename, &f.mime_type) {
            DomainFileCategory::Image => FileCategory::Images,
            DomainFileCategory::Document => FileCategory::Documents,
            DomainFileCategory::Video => FileCategory::Videos,
            DomainFileCategory::Other => FileCategory::Other,
        };
        let uploader_name = if !f.uploader_name.is_empty() {
            f.uploader_name
        } else {
            self.state.resolve_account_name(f.account_id)
        };
        let thumb = resolve_chatwork_asset_url(&self.state.host_url, &f.thumbnail_url);
        let dl = resolve_chatwork_asset_url(&self.state.host_url, &f.download_url);
        FileItem {
            file_id: f.file_id,
            room_id: f.room_id,
            message_id: f.message_id.unwrap_or_default(),
            filename: f.filename,
            filesize: f.filesize,
            upload_time: f.upload_time,
            account_id: f.account_id,
            uploader_name,
            category: cat,
            mime_type: f.mime_type,
            thumbnail_url: (!thumb.is_empty()).then_some(thumb),
            download_url: (!dl.is_empty()).then_some(dl),
        }
    }

    fn api_bookmark_to_ui(&self, b: Bookmark) -> BookmarkItem {
        let room_name = self
            .state
            .rooms
            .iter()
            .find(|r| r.room_id == b.room_id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| format!("Room #{}", b.room_id));
        BookmarkItem {
            bookmark_id: b.bookmark_id,
            room_id: b.room_id,
            room_name,
            message_id: b.message_id,
            account_id: b.account_id,
            sender_name: self.state.resolve_account_name(b.account_id),
            body: b.body,
            send_time: b.send_time,
        }
    }

    fn api_search_to_ui(&self, s: SearchResult) -> SearchHit {
        let room_name = self
            .state
            .rooms
            .iter()
            .find(|r| r.room_id == s.room_id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| format!("Room #{}", s.room_id));
        let snippet = s
            .highlight
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| bbcode::to_plain_text(&s.body));
        SearchHit {
            room_id: s.room_id,
            room_name,
            message_id: s.message_id,
            account_id: s.account_id,
            sender_name: self.state.resolve_account_name(s.account_id),
            snippet,
            send_time: s.send_time,
        }
    }

    fn active_ai_api_key(&self) -> String {
        self.state
            .ai
            .api_keys
            .get(self.state.config.ai.provider.id())
            .cloned()
            .unwrap_or_default()
    }

    fn save_gemini_web_cookie_raw(&mut self, raw: &str) -> Task<AppMsg> {
        match api_ai::parse_gemini_web_cookie_input(raw) {
            Ok(parsed) => {
                let storage_json = parsed.to_storage_json();
                match crate::session::save_ai_key(
                    crate::config::AiProviderKind::GeminiWeb.id(),
                    &storage_json,
                ) {
                    Ok(()) => {
                        self.state.ai.api_keys = crate::session::load_ai_keys();
                        self.state.ai.error = None;
                        let summary = format!(
                            "Đã lưu mã hóa DPAPI ({} cookie · SAPISID {} · PSID {})",
                            parsed.cookie_count,
                            if parsed.has_sapisid { "✓" } else { "✗" },
                            if parsed.has_psid { "✓" } else { "✗" }
                        );
                        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                            s.gemini_web_cookie_input.clear();
                            s.gemini_web_import_status = Some(Ok(summary.clone()));
                            s.ai_test_result = None;
                        }
                        let t_toast = self.toast(summary, ToastKind::Success);
                        if self.state.config.ai.provider
                            == crate::config::AiProviderKind::GeminiWeb
                            && matches!(self.state.active_modal, ActiveModal::Settings(_))
                        {
                            return Task::batch([t_toast, self.spawn_fetch_ai_models()]);
                        }
                        t_toast
                    }
                    Err(err) => {
                        let msg = format!("Lưu mã hóa Cookie Gemini Web thất bại: {err}");
                        if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                            s.gemini_web_import_status = Some(Err(msg.clone()));
                        }
                        self.toast(msg, ToastKind::Error)
                    }
                }
            }
            Err(err) => {
                if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                    s.gemini_web_import_status = Some(Err(err.clone()));
                }
                self.toast(err, ToastKind::Warning)
            }
        }
    }

    fn should_auto_fetch_ai_models(&self, force: bool) -> bool {
        let provider = self.state.config.ai.provider;
        if !provider_supports_model_fetch(provider) {
            return false;
        }
        let ActiveModal::Settings(ref s) = self.state.active_modal else {
            return false;
        };
        if !force
            && (s.ai_models_loading || s.ai_fetched_models.contains_key(provider.id()))
        {
            return false;
        }
        matches!(
            provider,
            crate::config::AiProviderKind::GeminiWeb
                | crate::config::AiProviderKind::AgyCli
                | crate::config::AiProviderKind::Ollama
        ) || self.state.ai_has_credentials()
    }

    fn spawn_fetch_ai_models(&mut self) -> Task<AppMsg> {
        let provider = self.state.config.ai.provider;
        let provider_id = provider.id().to_string();
        if !provider_supports_model_fetch(provider) {
            if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                s.ai_models_loading = false;
                s.ai_models_error = None;
                s.ai_fetched_models.insert(provider_id, Vec::new());
            }
            return Task::none();
        }
        let (unsaved_key, pasted_gemini_cookie) =
            if let ActiveModal::Settings(ref mut s) = self.state.active_modal {
                s.ai_models_loading = true;
                s.ai_models_error = None;
                (
                    s.ai_api_key_input.trim().to_string(),
                    s.gemini_web_cookie_input.trim().to_string(),
                )
            } else {
                (String::new(), String::new())
            };
        let api_key = if provider == crate::config::AiProviderKind::GeminiWeb {
            if !pasted_gemini_cookie.is_empty() {
                api_ai::parse_gemini_web_cookie_input(&pasted_gemini_cookie)
                    .map(|p| p.to_storage_json())
                    .unwrap_or_else(|_| self.active_ai_api_key())
            } else {
                self.active_ai_api_key()
            }
        } else if !unsaved_key.is_empty() {
            unsaved_key
        } else {
            self.active_ai_api_key()
        };
        let cfg = self.state.config.ai.clone();
        Task::perform(
            async move { api_ai::fetch_provider_models(&cfg, &api_key).await },
            move |result| AppMsg::AiModelsFetched {
                provider_id,
                result,
            },
        )
    }

    fn ai_missing_credentials_message(&self) -> String {
        let provider = self.state.config.ai.provider;
        if provider.is_cli() {
            "Chưa nhập lệnh CLI cho Custom CLI. Mở Cài đặt -> Trợ lý AI để thiết lập.".to_string()
        } else if provider.is_mcp() {
            "Chưa cấu hình MCP URL hoặc chưa chọn Tool MCP. Mở Cài đặt -> Trợ lý AI để thiết lập."
                .to_string()
        } else if provider == crate::config::AiProviderKind::Cloudflare
            && !self.state.config.ai.cloudflare_endpoint_ready()
        {
            "Chưa nhập Cloudflare Account ID (hoặc URL AI Gateway) trong Cài đặt → Trợ lý AI."
                .to_string()
        } else {
            format!(
                "Chưa cấu hình API key cho {}. Mở Cài đặt -> Trợ lý AI để thiết lập.",
                provider.display_name()
            )
        }
    }

    fn chat_message_to_ai_context(&self, msg: &ChatMessage) -> AiContextMessage {
        let lang_code = resolved_ui_lang_code(&self.state);
        let plain = resolve_plain_text_for_notification(&self.state, &msg.body, lang_code);
        let time_label = if msg.send_time > 0 {
            Local
                .timestamp_opt(msg.send_time, 0)
                .single()
                .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let sender = if !msg.sender_name.trim().is_empty() && !msg.sender_name.starts_with("User #")
        {
            msg.sender_name.clone()
        } else {
            self.state.resolve_account_name(msg.account_id)
        };
        AiContextMessage {
            sender,
            time_label,
            body: plain,
        }
    }

    fn build_ai_context_messages(&self, room_id: u64, max_count: usize) -> Vec<AiContextMessage> {
        let Some(list) = self.state.messages_by_room.get(&room_id) else {
            return Vec::new();
        };
        let filtered: Vec<&ChatMessage> = list
            .iter()
            .filter(|m| !m.is_deleted && !m.body.trim().is_empty())
            .collect();
        let start = filtered.len().saturating_sub(max_count);
        filtered[start..]
            .iter()
            .map(|m| self.chat_message_to_ai_context(m))
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_ai_task(
        &mut self,
        room_id: u64,
        room_name: String,
        title: String,
        active_label: String,
        insertable: bool,
        reply_prefix: Option<String>,
        req: AiRequest,
    ) -> Task<AppMsg> {
        let req_id = self.next_ai_req_id;
        self.next_ai_req_id = self.next_ai_req_id.saturating_add(1);
        self.active_ai_req_id = Some(req_id);
        self.state.ai.loading = true;
        self.state.ai.active_label = active_label;
        self.state.ai.error = None;
        Task::perform(
            async move { api_ai::run_ai_request(req).await },
            move |result| AppMsg::AiCompleted {
                req_id,
                room_id,
                room_name,
                title,
                insertable,
                reply_prefix,
                result,
            },
        )
    }

    fn dispatch_scheduled_item(&self, item: ScheduledMessage) -> Task<AppMsg> {
        let Some(client) = self.client.clone() else {
            return Task::none();
        };
        let room_id = item.room_id;
        let room_name = item.room_name.clone();
        let id = item.id.clone();
        let body = item.body.clone();
        let last_chat_id = self
            .state
            .messages_by_room
            .get(&room_id)
            .and_then(|list| latest_numeric_message_id(list));
        Task::perform(
            async move {
                client
                    .send_chat(room_id, &body, last_chat_id.as_deref())
                    .await
                    .map(|r| r.message)
                    .map_err(|e| e.to_string())
            },
            move |result| AppMsg::ScheduledMessageDispatched {
                id,
                room_id,
                room_name,
                result,
            },
        )
    }
}

// ============================================================================
// Pure Helper Functions & Async Subscriptions
// ============================================================================

fn host_event_stream() -> impl futures::Stream<Item = AppMsg> {
    iced::stream::channel(64, |mut output: futures::channel::mpsc::Sender<AppMsg>| async move {
        let maybe_rx = HOST_RX_SLOT
            .get()
            .and_then(|m| m.lock().ok())
            .and_then(|mut g| g.take());
        let Some(mut rx) = maybe_rx else {
            futures::future::pending::<()>().await;
            return;
        };
        while let Some(ev) = rx.recv().await {
            if output.send(AppMsg::Ui(UiMessage::Host(ev))).await.is_err() {
                break;
            }
        }
    })
}

fn sync_event_stream() -> impl futures::Stream<Item = AppMsg> {
    iced::stream::channel(128, |mut output: futures::channel::mpsc::Sender<AppMsg>| async move {
        let maybe_rx = SYNC_RX_SLOT
            .get()
            .and_then(|m| m.lock().ok())
            .and_then(|mut g| g.take());
        let Some(mut rx) = maybe_rx else {
            futures::future::pending::<()>().await;
            return;
        };
        while let Some(ev) = rx.recv().await {
            if output.send(AppMsg::Sync(ev)).await.is_err() {
                break;
            }
        }
    })
}

fn mcp_bridge_event_stream() -> impl futures::Stream<Item = AppMsg> {
    iced::stream::channel(64, |mut output: futures::channel::mpsc::Sender<AppMsg>| async move {
        let maybe_rx = MCP_BRIDGE_RX_SLOT
            .get()
            .and_then(|m| m.lock().ok())
            .and_then(|mut g| g.take());
        let Some(mut rx) = maybe_rx else {
            futures::future::pending::<()>().await;
            return;
        };
        while let Some(action) = rx.recv().await {
            if output.send(AppMsg::McpBridgeEvent(action)).await.is_err() {
                break;
            }
        }
    })
}

fn is_pending_message_id(id: &str) -> bool {
    id.starts_with("pending-")
}

fn is_persistable_message_id(id: &str) -> bool {
    let trimmed = id.trim();
    !trimmed.is_empty() && !is_pending_message_id(trimmed)
}

fn can_toggle_reaction_for_message_id(id: &str) -> bool {
    is_persistable_message_id(id)
}

/// Update timeline scroll hover-suppression state.
/// Clears `hovered_message_id` and records `last_timeline_scroll_at` ONLY when the vertical
/// scroll offset actually moved (`|scroll_y - prev_y| > 1.0`), preserving hover across stationary
/// `on_scroll` events triggered by `content_bounds` changes (reaction picker / reaction pill bar).
fn apply_timeline_scroll_hover_guard(
    state: &mut NativeAppState,
    scroll_y: f32,
    now: Instant,
) -> bool {
    let moved = state
        .last_timeline_scroll_y
        .is_some_and(|prev_y| (scroll_y - prev_y).abs() > 1.0);
    if scroll_y.is_finite() {
        state.last_timeline_scroll_y = Some(scroll_y);
    }
    if moved {
        state.last_timeline_scroll_at = Some(now);
        if state.hovered_message_id.is_some() {
            state.hovered_message_id = None;
        }
    }
    moved
}

fn api_message_to_ui_from_state(
    state: &NativeAppState,
    api_contacts: &HashMap<u64, Contact>,
    m: Message,
) -> ChatMessage {
    let my_id = state.my_account_id();
    let sender_name = state
        .known_accounts
        .get(&m.account_id)
        .map(|c| c.name.clone())
        .filter(|s| !s.trim().is_empty() && !s.starts_with("User #"))
        .or_else(|| {
            api_contacts
                .get(&m.account_id)
                .map(|c| c.name.clone())
                .filter(|s| !s.trim().is_empty() && !s.starts_with("User #"))
        })
        .unwrap_or_else(|| state.resolve_account_name(m.account_id));
    let raw_avatar = state
        .known_accounts
        .get(&m.account_id)
        .map(|c| c.avatar_url.clone())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            api_contacts
                .get(&m.account_id)
                .map(|c| c.avatar_image_url.clone())
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| {
            state
                .my_profile
                .as_ref()
                .filter(|p| p.account_id == m.account_id)
                .map(|p| p.avatar_url.clone())
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| {
            state
                .room_members
                .get(&m.room_id)
                .and_then(|list| list.iter().find(|mem| mem.account_id == m.account_id))
                .map(|mem| mem.avatar_url.clone())
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or_default();
    let sender_avatar_url = resolve_chatwork_asset_url(&state.host_url, &raw_avatar);
    let lower = m.body.to_ascii_lowercase();
    let mentions_me = lower.contains("[toall]")
        || (my_id > 0 && lower.contains(&format!("[to:{my_id}]")))
        || (my_id > 0 && lower.contains(&format!("aid={my_id}")));
    let is_edited = m.is_edited();
    let mut ui_msg = ChatMessage {
        message_id: m.message_id,
        room_id: m.room_id,
        account_id: m.account_id,
        sender_name,
        sender_avatar_url,
        body: m.body,
        send_time: m.send_time,
        update_time: m.update_time,
        is_deleted: m.is_deleted,
        is_bookmarked: m.is_bookmarked,
        is_edited,
        mentions_me,
        reactions: api_reactions_to_ui(m.reactions, my_id),
        file_attachments: Vec::new(),
        parsed_nodes: Vec::new(),
        is_pure_system: false,
    };
    ui_msg.refresh_parsed_bbcode();
    ui_msg
}

fn sort_room_messages(list: &mut [ChatMessage]) {
    list.sort_by_key(|m| {
        (
            m.send_time,
            is_pending_message_id(&m.message_id),
            m.message_id.parse::<u64>().unwrap_or(0),
        )
    });
}

fn insert_optimistic_message(
    messages_by_room: &mut HashMap<u64, Vec<ChatMessage>>,
    room_id: u64,
    msg: ChatMessage,
) {
    let list = messages_by_room.entry(room_id).or_default();
    list.push(msg);
    sort_room_messages(list);
}

fn reconcile_optimistic_send_ok(
    messages_by_room: &mut HashMap<u64, Vec<ChatMessage>>,
    room_id: u64,
    pending_id: Option<&str>,
    confirmed: Option<ChatMessage>,
) {
    let list = messages_by_room.entry(room_id).or_default();
    let Some(mut real_msg) = confirmed else {
        return;
    };
    if real_msg.message_id.trim().is_empty() {
        return;
    }
    if let Some(pid) = pending_id {
        let already_present = list.iter().any(|m| m.message_id == real_msg.message_id);
        if already_present {
            list.retain(|m| m.message_id != pid);
            if let Some(ex) = list.iter_mut().find(|m| m.message_id == real_msg.message_id) {
                if real_msg.reactions.is_empty() && !ex.reactions.is_empty() {
                    real_msg.reactions = std::mem::take(&mut ex.reactions);
                }
                *ex = real_msg;
            }
        } else if let Some(slot) = list.iter_mut().find(|m| m.message_id == pid) {
            *slot = real_msg;
        } else {
            list.push(real_msg);
        }
    } else if let Some(ex) = list.iter_mut().find(|m| m.message_id == real_msg.message_id) {
        if real_msg.reactions.is_empty() && !ex.reactions.is_empty() {
            real_msg.reactions = std::mem::take(&mut ex.reactions);
        }
        *ex = real_msg;
    } else {
        list.push(real_msg);
    }
    sort_room_messages(list);
}

/// Remove a failed optimistic pending message and restore `original_text` into the active composer
/// (if currently empty) or `drafts_by_room` so the user never loses their message.
/// Returns `true` if `state.composer.content` was restored directly.
fn reconcile_optimistic_send_err(
    state: &mut NativeAppState,
    room_id: u64,
    pending_id: Option<&str>,
    original_text: &str,
) -> bool {
    if let Some(pid) = pending_id {
        if let Some(list) = state.messages_by_room.get_mut(&room_id) {
            list.retain(|m| m.message_id != pid);
        }
    }
    if original_text.trim().is_empty() {
        return false;
    }
    if state.active_room_id == Some(room_id) {
        if state.composer.content.text().trim().is_empty() {
            state.composer.content = text_editor::Content::with_text(original_text);
            return true;
        }
    } else if !state.composer.drafts_by_room.contains_key(&room_id) {
        state
            .composer
            .drafts_by_room
            .insert(room_id, original_text.to_string());
    }
    false
}

fn evaluate_room_active_and_focused(
    active_room_id: Option<u64>,
    room_id: u64,
    window_focused: bool,
    window_hidden: bool,
    os_foreground_matches: Option<bool>,
) -> bool {
    if active_room_id != Some(room_id) || !window_focused || window_hidden {
        return false;
    }
    os_foreground_matches.unwrap_or(true)
}

fn toggle_folder_menu_state(open_id: &mut Option<String>, target: Option<String>) {
    match target {
        Some(id) if open_id.as_deref() == Some(id.as_str()) => *open_id = None,
        other => *open_id = other,
    }
}

fn toggle_message_plugin_menu_state(open_id: &mut Option<String>, target: Option<String>) {
    match target {
        Some(id) if open_id.as_deref() == Some(id.as_str()) => *open_id = None,
        other => *open_id = other,
    }
}

fn build_plugin_template_vars_from_state(
    state: &NativeAppState,
    room_id: Option<u64>,
    message: Option<&ChatMessage>,
) -> PluginTemplateVars {
    let now = Local::now();
    let date = now.format("%Y-%m-%d").to_string();
    let time = now.format("%H:%M").to_string();
    let datetime = now.format("%Y-%m-%d %H:%M").to_string();
    let effective_rid = room_id.or(state.active_room_id).unwrap_or(0);
    let room_name = state
        .rooms
        .iter()
        .find(|r| r.room_id == effective_rid)
        .map(|r| r.name.clone())
        .unwrap_or_default();
    let user_name = state
        .my_profile
        .as_ref()
        .map(|p| p.name.clone())
        .unwrap_or_default();
    let draft = state.composer.content.text();
    let (message_id, sender_name, message_body, message_url) = if let Some(msg) = message {
        let lang_code = resolved_ui_lang_code(state);
        let plain = resolve_plain_text_for_notification(state, &msg.body, lang_code);
        let sender = if !msg.sender_name.trim().is_empty() && !msg.sender_name.starts_with("User #")
        {
            msg.sender_name.clone()
        } else {
            state.resolve_account_name(msg.account_id)
        };
        let url = if effective_rid > 0 && !msg.message_id.trim().is_empty() {
            format!(
                "https://www.chatwork.com/#!rid{effective_rid}-{}",
                msg.message_id
            )
        } else {
            String::new()
        };
        (msg.message_id.clone(), sender, plain, url)
    } else {
        (String::new(), String::new(), String::new(), String::new())
    };
    PluginTemplateVars {
        date,
        time,
        datetime,
        room_id: effective_rid,
        room_name,
        user_name,
        draft,
        message_id,
        sender_name,
        message_body,
        message_url,
    }
}

fn toggle_left_sidebar_collapsed(state: &mut NativeAppState) {
    state.web_sidebar_collapsed = !state.web_sidebar_collapsed;
    if state.web_sidebar_collapsed {
        state.resizing_sidebar = false;
        state.open_folder_menu_id = None;
        state.web_category_dropdown_open = false;
    }
}

fn apply_quick_toggle_theme(config: &mut AppConfig, currently_dark: bool) {
    let current_id = config.active_theme_id.trim();
    if current_id.eq_ignore_ascii_case("chatwork-web-100") {
        config.active_theme_id = "chatwork-web-dark-100".to_string();
        config.theme_mode = ThemeMode::Dark;
    } else if current_id.eq_ignore_ascii_case("chatwork-web-dark-100") {
        config.active_theme_id = "chatwork-web-100".to_string();
        config.theme_mode = ThemeMode::Light;
    } else if currently_dark {
        config.active_theme_id = domain_themes::CHATWORK_LIGHT_ID.to_string();
        config.theme_mode = ThemeMode::Light;
    } else {
        config.active_theme_id = domain_themes::CHATWORK_DARK_ID.to_string();
        config.theme_mode = ThemeMode::Dark;
    }
}

fn apply_legacy_theme_mode(config: &mut AppConfig, mode: ThemeMode) {
    config.theme_mode = mode;
    config.active_theme_id = match mode {
        ThemeMode::System => domain_themes::SYSTEM_THEME_ID,
        ThemeMode::Light => domain_themes::CHATWORK_LIGHT_ID,
        ThemeMode::Dark => domain_themes::CHATWORK_DARK_ID,
    }
    .to_string();
}

fn apply_select_theme_preset(
    config: &mut AppConfig,
    id: &str,
    system_is_dark: bool,
    custom_themes: &[domain_themes::LoadedThemePlugin],
) -> String {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed == domain_themes::SYSTEM_THEME_ID {
        config.active_theme_id = domain_themes::SYSTEM_THEME_ID.to_string();
        config.theme_mode = ThemeMode::System;
        return "Tự động theo hệ thống".to_string();
    }
    let (eff_id, name, pal) =
        theme::resolve_theme_palette(trimmed, config.theme_mode, system_is_dark, custom_themes);
    config.active_theme_id = eff_id;
    config.theme_mode = if pal.is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    name
}

fn build_theme_export_slug(eff_id: &str) -> String {
    let stripped = eff_id
        .strip_prefix(domain_themes::PLUGIN_ID_PREFIX)
        .unwrap_or(eff_id);
    let slug = domain_themes::sanitize_theme_slug(&format!("{stripped}-custom"));
    if slug.is_empty() {
        "thk-custom-theme".to_string()
    } else {
        slug
    }
}

fn parse_valid_mcp_port(raw: &str) -> Option<u16> {
    raw.trim().parse::<u16>().ok().filter(|&p| p >= 1024)
}

fn sanitize_gemini_web_auth_user(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(2)
        .collect()
}

fn provider_supports_model_fetch(provider: crate::config::AiProviderKind) -> bool {
    use crate::config::AiProviderKind;
    matches!(
        provider,
        AiProviderKind::GeminiWeb
            | AiProviderKind::AgyCli
            | AiProviderKind::OpenAi
            | AiProviderKind::Gemini
            | AiProviderKind::Anthropic
            | AiProviderKind::OpenRouter
            | AiProviderKind::Groq
            | AiProviderKind::Ollama
            | AiProviderKind::Cloudflare
            | AiProviderKind::Custom
    )
}

fn build_mcp_workspace_snapshot(
    state: &NativeAppState,
    cached_my_tasks: &[TaskItem],
    cached_bookmarks: &[BookmarkItem],
) -> McpWorkspaceSnapshot {
    let lang_code = resolved_ui_lang_code(state);
    let my_account_id = state.my_account_id();
    let my_name = state
        .my_profile
        .as_ref()
        .map(|p| p.name.clone())
        .unwrap_or_default();

    let rooms: Vec<McpRoomSnapshot> = state
        .rooms
        .iter()
        .map(|r| McpRoomSnapshot {
            room_id: r.room_id,
            name: r.name.clone(),
            room_type: match r.room_type {
                RoomType::Group => "group".to_string(),
                RoomType::Direct => "direct".to_string(),
                RoomType::My => "my".to_string(),
            },
            unread_num: r.unread_num,
            mention_num: r.mention_num,
            task_num: r.task_num,
            pinned: r.sticky,
            description: r.description.clone(),
            readonly: r.is_readonly(),
        })
        .collect();

    let mut messages_by_room: HashMap<u64, Vec<McpMessageSnapshot>> = HashMap::new();
    for (&rid, list) in &state.messages_by_room {
        let filtered: Vec<&ChatMessage> = list.iter().filter(|m| !m.is_deleted).collect();
        let start = filtered.len().saturating_sub(80);
        let mapped: Vec<McpMessageSnapshot> = filtered[start..]
            .iter()
            .map(|m| McpMessageSnapshot {
                message_id: m.message_id.clone(),
                sender_id: m.account_id,
                sender_name: if !m.sender_name.trim().is_empty()
                    && !m.sender_name.starts_with("User #")
                {
                    m.sender_name.clone()
                } else {
                    state.resolve_account_name(m.account_id)
                },
                send_time: m.send_time,
                body_plain: resolve_plain_text_for_notification(state, &m.body, lang_code),
            })
            .collect();
        messages_by_room.insert(rid, mapped);
    }

    let map_task = |t: &TaskItem| McpTaskSnapshot {
        task_id: t.task_id,
        room_id: t.room_id,
        room_name: t.room_name.clone(),
        assignee_id: t.assignee_account_id,
        assignee_name: t.assignee_name.clone(),
        assigned_by_id: t.assigned_by_account_id,
        assigned_by_name: t.assigned_by_name.clone(),
        body_plain: resolve_plain_text_for_notification(state, &t.body, lang_code),
        limit_time: t.limit_time,
        status: match t.status {
            TaskStatus::Open => "open".to_string(),
            TaskStatus::Done => "done".to_string(),
        },
    };

    let tasks_by_room: HashMap<u64, Vec<McpTaskSnapshot>> = state
        .tasks_by_room
        .iter()
        .map(|(&rid, list)| (rid, list.iter().map(map_task).collect()))
        .collect();

    let my_tasks: Vec<McpTaskSnapshot> = cached_my_tasks.iter().map(map_task).collect();

    let bookmarks: Vec<McpBookmarkSnapshot> = cached_bookmarks
        .iter()
        .map(|b| McpBookmarkSnapshot {
            room_id: b.room_id,
            room_name: b.room_name.clone(),
            message_id: b.message_id.clone(),
            sender_name: b.sender_name.clone(),
            body_plain: resolve_plain_text_for_notification(state, &b.body, lang_code),
        })
        .collect();

    let mut accounts_names: HashMap<u64, String> = HashMap::new();
    for (&aid, acc) in &state.known_accounts {
        if !acc.name.trim().is_empty() {
            accounts_names.insert(aid, acc.name.clone());
        }
    }
    if my_account_id > 0 && !my_name.trim().is_empty() {
        accounts_names.insert(my_account_id, my_name.clone());
    }

    McpWorkspaceSnapshot {
        my_account_id,
        my_name,
        active_room_id: state.active_room_id,
        rooms,
        messages_by_room,
        tasks_by_room,
        my_tasks,
        bookmarks,
        accounts_names,
    }
}

fn task_editor_body_id() -> iced::widget::Id {
    iced::widget::Id::new("task-editor-body")
}

fn filter_runtime_event(
    event: Event,
    _status: iced::event::Status,
    id: window::Id,
) -> Option<AppMsg> {
    match event {
        Event::Window(
            window::Event::CloseRequested
            | window::Event::Resized(_)
            | window::Event::Focused
            | window::Event::Unfocused
            | window::Event::FileDropped(_),
        )
        | Event::InputMethod(_)
        | Event::Keyboard(keyboard::Event::KeyPressed { .. }) => {
            Some(AppMsg::Ui(UiMessage::WindowEvent(id, event)))
        }
        _ => None,
    }
}

fn filter_splitter_drag_event(
    event: Event,
    _status: iced::event::Status,
    id: window::Id,
) -> Option<AppMsg> {
    match event {
        Event::Mouse(mouse::Event::CursorMoved { .. })
        | Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            Some(AppMsg::Ui(UiMessage::WindowEvent(id, event)))
        }
        _ => None,
    }
}

fn extract_hwnd(handle: &dyn window::Window) -> isize {
    #[cfg(windows)]
    {
        if let Ok(wh) = handle.window_handle() {
            if let window::raw_window_handle::RawWindowHandle::Win32(win32) = wh.as_raw() {
                return win32.hwnd.get();
            }
        }
        0
    }
    #[cfg(not(windows))]
    {
        let _ = handle;
        0
    }
}

fn load_warm_cache(store: &LocalStorage) -> WarmCacheSnapshot {
    let my_profile = store
        .db
        .get_meta_json::<Account>(crate::storage::META_MY_PROFILE)
        .ok()
        .flatten();
    let rooms = store.db.load_rooms::<Room>().unwrap_or_default();
    let contacts = store.db.load_contacts::<Contact>().unwrap_or_default();
    let categories = store.db.load_categories::<Category>().unwrap_or_default();
    let drafts = store.db.load_all_drafts().unwrap_or_default();
    let last_room_id = store
        .db
        .get_meta(crate::storage::META_LAST_ROOM_ID)
        .ok()
        .flatten()
        .and_then(|s| s.parse::<u64>().ok());
    let folder_prefs = store
        .db
        .get_meta(crate::storage::META_LAST_ACCOUNT_ID)
        .ok()
        .flatten()
        .and_then(|aid| store.db.load_folder_prefs(&aid).ok());
    WarmCacheSnapshot {
        my_profile,
        rooms,
        contacts,
        categories,
        drafts,
        last_room_id,
        folder_prefs,
    }
}

fn api_account_to_ui(a: Account, base_url: &str) -> UserProfile {
    UserProfile {
        account_id: a.account_id,
        name: a.name,
        chatwork_id: a.chatwork_id,
        organization_name: a.organization_name,
        department: a.department,
        title: a.title,
        avatar_url: resolve_chatwork_asset_url(base_url, &a.avatar_image_url),
    }
}

fn api_contact_to_ui(c: Contact, base_url: &str) -> ContactItem {
    ContactItem {
        account_id: c.account_id,
        room_id: c.room_id,
        name: c.name,
        chatwork_id: c.chatwork_id,
        organization_name: c.organization_name,
        department: c.department,
        avatar_url: resolve_chatwork_asset_url(base_url, &c.avatar_image_url),
    }
}

fn api_request_to_ui(r: ContactRequest, base_url: &str) -> ContactRequestItem {
    ContactRequestItem {
        request_id: r.request_id,
        account_id: r.account_id,
        name: r.name,
        chatwork_id: r.chatwork_id,
        organization_name: r.organization_name,
        avatar_url: resolve_chatwork_asset_url(base_url, &r.avatar_image_url),
        message: r.message,
    }
}

fn api_member_to_ui(m: ApiRoomMember, base_url: &str) -> RoomMember {
    RoomMember {
        account_id: m.account_id,
        name: m.name,
        chatwork_id: m.chatwork_id,
        organization_name: m.organization_name,
        department: m.department,
        avatar_url: resolve_chatwork_asset_url(base_url, &m.avatar_image_url),
        role: api_role_to_ui(m.role),
    }
}

fn api_role_to_ui(role: ApiRoomRole) -> RoomRole {
    match role {
        ApiRoomRole::Admin => RoomRole::Admin,
        ApiRoomRole::Member => RoomRole::Member,
        ApiRoomRole::Readonly => RoomRole::Readonly,
    }
}

fn ui_role_to_api(role: RoomRole) -> ApiRoomRole {
    match role {
        RoomRole::Admin => ApiRoomRole::Admin,
        RoomRole::Member => ApiRoomRole::Member,
        RoomRole::Readonly => ApiRoomRole::Readonly,
    }
}

fn seed_room_settings_member_roles(
    loaded_members: &[RoomMember],
    room: &RoomItem,
) -> HashMap<u64, RoomRole> {
    let mut member_roles: HashMap<u64, RoomRole> = HashMap::new();
    for (&aid, &role) in &room.member_roles {
        if aid > 0 {
            member_roles.insert(aid, role);
        }
    }
    for &aid in &room.member_ids {
        if aid > 0 {
            member_roles.entry(aid).or_insert(RoomRole::Member);
        }
    }
    for m in loaded_members {
        if m.account_id > 0 {
            member_roles.insert(m.account_id, m.role);
        }
    }
    member_roles
}

fn apply_invite_link_loaded(
    rooms: &mut [RoomItem],
    active_modal: &mut ActiveModal,
    room_id: u64,
    silent: bool,
    result: Result<InviteLinkInfo, ApiError>,
) {
    match result {
        Ok(info) => {
            let should_apply = !silent || info.enabled || !info.url.is_empty();
            if should_apply {
                if let Some(room) = rooms.iter_mut().find(|r| r.room_id == room_id) {
                    room.invite_enabled = info.enabled;
                    room.invite_url = if info.url.is_empty() {
                        None
                    } else {
                        Some(info.url.clone())
                    };
                    room.invite_need_acceptance = info.need_acceptance;
                }
            }
            if let ActiveModal::RoomSettings(ref mut rs) = active_modal {
                if rs.mode == RoomSettingsMode::EditRoom(room_id) {
                    rs.saving = false;
                    if should_apply {
                        rs.invite_enabled = info.enabled;
                        rs.invite_url = info.url;
                        rs.invite_need_acceptance = info.need_acceptance;
                    }
                    if !silent {
                        rs.error = None;
                    }
                }
            }
        }
        Err(err) => {
            if silent {
                warn!("Silent invite link prefetch for room {room_id} failed: {err}");
            }
            if let ActiveModal::RoomSettings(ref mut rs) = active_modal {
                if rs.mode == RoomSettingsMode::EditRoom(room_id) {
                    rs.saving = false;
                    if !silent {
                        rs.error = Some(err.to_string());
                    }
                }
            }
        }
    }
}

fn reconcile_room_pin_result(
    rooms: &mut [RoomItem],
    room_id: u64,
    sticky: bool,
    prev_sticky: bool,
    result: Result<(), String>,
) -> Result<&'static str, String> {
    match result {
        Ok(()) => Ok(if sticky {
            "Đã ghim phòng."
        } else {
            "Đã bỏ ghim phòng."
        }),
        Err(err) => {
            if let Some(room) = rooms.iter_mut().find(|r| r.room_id == room_id) {
                room.sticky = prev_sticky;
            }
            Err(err)
        }
    }
}

fn reconcile_message_bookmark_result(
    messages_by_room: &mut HashMap<u64, Vec<ChatMessage>>,
    bookmarks: &mut Vec<BookmarkItem>,
    room_id: u64,
    message_id: &str,
    add: bool,
    prev_bookmarked: bool,
    prev_bookmarks: Vec<BookmarkItem>,
    result: Result<(), String>,
) -> Result<&'static str, String> {
    match result {
        Ok(()) => Ok(if add {
            "Đã đánh dấu tin nhắn."
        } else {
            "Đã bỏ đánh dấu tin nhắn."
        }),
        Err(err) => {
            if let Some(msgs) = messages_by_room.get_mut(&room_id) {
                if let Some(m) = msgs.iter_mut().find(|m| m.message_id == message_id) {
                    m.is_bookmarked = prev_bookmarked;
                }
            }
            *bookmarks = prev_bookmarks;
            Err(err)
        }
    }
}

fn reconcile_room_mute_result(
    rooms: &mut [RoomItem],
    muted_room_ids: &mut HashSet<u64>,
    room_id: u64,
    muted: bool,
    prev_muted: bool,
    result: Result<(), String>,
) -> Result<&'static str, String> {
    match result {
        Ok(()) => {
            if muted {
                muted_room_ids.insert(room_id);
            } else {
                muted_room_ids.remove(&room_id);
            }
            Ok(if muted {
                "Đã tắt thông báo phòng."
            } else {
                "Đã bật thông báo phòng."
            })
        }
        Err(err) => {
            if let Some(room) = rooms.iter_mut().find(|r| r.room_id == room_id) {
                room.is_muted = prev_muted;
            }
            if prev_muted {
                muted_room_ids.insert(room_id);
            } else {
                muted_room_ids.remove(&room_id);
            }
            Err(err)
        }
    }
}

fn ensure_direct_room_entry(state: &mut NativeAppState, account_id: u64, room_id: u64) {
    if let Some(c) = state.contacts.iter_mut().find(|c| c.account_id == account_id) {
        c.room_id = Some(room_id);
    }
    if let Some(acc) = state.known_accounts.get_mut(&account_id) {
        acc.room_id = Some(room_id);
    }
    if state.rooms.iter().any(|r| r.room_id == room_id) {
        return;
    }
    let name = state.resolve_account_name(account_id);
    let avatar_url = state.resolve_account_avatar_url(account_id);
    let my_id = state.my_account_id();
    let mut member_ids = Vec::new();
    if my_id > 0 {
        member_ids.push(my_id);
    }
    if account_id > 0 && account_id != my_id {
        member_ids.push(account_id);
    }
    let server_index = state.rooms.len();
    state.rooms.push(RoomItem {
        room_id,
        name,
        room_type: RoomType::Direct,
        role: RoomRole::Member,
        sticky: false,
        unread_num: 0,
        mention_num: 0,
        mytask_num: 0,
        message_num: 0,
        file_num: 0,
        task_num: 0,
        icon_url: avatar_url,
        last_update_time: Local::now().timestamp(),
        description: String::new(),
        is_muted: state.config.muted_room_ids.contains(&room_id),
        direct_partner_id: Some(account_id),
        member_ids,
        member_roles: HashMap::new(),
        invite_enabled: false,
        invite_url: None,
        invite_need_acceptance: false,
        last_message_preview: String::new(),
        server_index,
    });
}

fn latest_numeric_message_id(messages: &[ChatMessage]) -> Option<String> {
    messages
        .iter()
        .rev()
        .find(|m| {
            !m.message_id.is_empty()
                && m.message_id != "0"
                && m.message_id.chars().all(|c| c.is_ascii_digit())
        })
        .map(|m| m.message_id.clone())
}

fn is_tiny_image_handle(handle: &iced::widget::image::Handle) -> bool {
    match handle {
        iced::widget::image::Handle::Rgba { width, height, .. } => (*width).max(*height) < 160,
        _ => false,
    }
}

const MAX_AI_RECENT_RESULTS: usize = 10;

/// Step `(year, month)` by `delta` months with clean Jan <-> Dec year wrap.
fn step_calendar_month(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let clamped_month = month.clamp(1, 12) as i32;
    let total = year * 12 + (clamped_month - 1) + delta;
    let next_year = total.div_euclid(12);
    let next_month = (total.rem_euclid(12) + 1) as u32;
    (next_year, next_month)
}

/// Persist active AI base URL override both on `ai.base_url` and in per-provider `provider_base_urls`.
fn apply_ai_base_url_change(ai: &mut crate::config::AiConfig, url: String) {
    let provider_id = ai.provider.id().to_string();
    let trimmed = url.trim();
    if trimmed.is_empty() {
        ai.provider_base_urls.remove(&provider_id);
    } else {
        ai.provider_base_urls
            .insert(provider_id, trimmed.to_string());
    }
    ai.base_url = url;
}

/// Persist active AI model override both on `ai.model` and in per-provider `provider_models`.
fn apply_ai_model_change(ai: &mut crate::config::AiConfig, model: String) {
    let provider_id = ai.provider.id().to_string();
    let trimmed = model.trim();
    if trimmed.is_empty() {
        ai.provider_models.remove(&provider_id);
    } else {
        ai.provider_models.insert(provider_id, trimmed.to_string());
    }
    ai.model = model;
}

/// Persist active AI CLI command both on `ai.cli_command` and in per-provider `provider_cli_commands`.
fn apply_ai_cli_command_change(ai: &mut crate::config::AiConfig, cmd: String) {
    let provider_id = ai.provider.id().to_string();
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        ai.provider_cli_commands.remove(&provider_id);
    } else {
        ai.provider_cli_commands
            .insert(provider_id, trimmed.to_string());
    }
    ai.cli_command = cmd;
}

/// Persist active AI CLI extra args both on `ai.cli_extra_args` and in per-provider `provider_cli_args`.
fn apply_ai_cli_extra_args_change(ai: &mut crate::config::AiConfig, args: String) {
    let provider_id = ai.provider.id().to_string();
    let trimmed = args.trim();
    if trimmed.is_empty() {
        ai.provider_cli_args.remove(&provider_id);
    } else {
        ai.provider_cli_args
            .insert(provider_id, trimmed.to_string());
    }
    ai.cli_extra_args = args;
}

/// Select an MCP tool and its prompt argument name cleanly.
fn apply_ai_mcp_select_tool(
    ai: &mut crate::config::AiConfig,
    name: String,
    prompt_arg: String,
) {
    ai.mcp_tool_name = name;
    ai.mcp_prompt_arg = prompt_arg;
}

/// Auto-select the first discovered MCP tool when no tool is currently configured.
fn auto_select_first_mcp_tool_if_empty(
    ai: &mut crate::config::AiConfig,
    tools: &[McpToolEntry],
) -> bool {
    if ai.mcp_tool_name.trim().is_empty() {
        if let Some(first) = tools.first() {
            apply_ai_mcp_select_tool(
                ai,
                first.name.clone(),
                first.suggested_prompt_arg.clone(),
            );
            return true;
        }
    }
    false
}

/// Push an AI result into `AiAssistantState`, setting `latest_result` and capping `recent_results`
/// at `MAX_AI_RECENT_RESULTS` (10 newest entries).
fn push_ai_result_entry(ai: &mut AiAssistantState, entry: AiResultEntry) {
    ai.latest_result = Some(entry.clone());
    ai.error = None;
    ai.recent_results.retain(|e| e.id != entry.id);
    ai.recent_results.insert(0, entry);
    if ai.recent_results.len() > MAX_AI_RECENT_RESULTS {
        ai.recent_results.truncate(MAX_AI_RECENT_RESULTS);
    }
}

/// Count authoritative open tasks assigned to `my_id` from a `load_my_task.php` task list.
fn count_authoritative_open_my_tasks(tasks: &[TaskItem], my_id: u64) -> u32 {
    tasks
        .iter()
        .filter(|t| {
            t.status == TaskStatus::Open && (my_id == 0 || t.assignee_account_id == my_id)
        })
        .count() as u32
}

/// Adjust `state.authoritative_my_tasks_count` by `delta` when it has been hydrated from server,
/// keeping `state.total_my_tasks_count` synchronized immediately.
fn adjust_authoritative_my_tasks_count(state: &mut NativeAppState, delta: i32) {
    if delta == 0 {
        return;
    }
    if let Some(cur) = state.authoritative_my_tasks_count {
        let next = if delta > 0 {
            cur.saturating_add(delta as u32)
        } else {
            cur.saturating_sub(delta.unsigned_abs())
        };
        state.authoritative_my_tasks_count = Some(next);
        state.recompute_badge_counts();
    }
}

/// Transition all due `Pending` scheduled messages (`scheduled_at <= now_ts`) into `Sending`
/// and return the claimed items for async dispatch.
fn claim_due_scheduled_messages(
    queue: &mut [ScheduledMessage],
    now_ts: i64,
) -> Vec<ScheduledMessage> {
    let mut due = Vec::new();
    for item in queue.iter_mut() {
        if item.status == ScheduledMessageStatus::Pending && item.scheduled_at <= now_ts {
            item.status = ScheduledMessageStatus::Sending;
            due.push(item.clone());
        }
    }
    due
}

/// Apply the async send result for a scheduled message (`Ok` removes it; `Err` marks `Failed`).
fn apply_scheduled_dispatch_result(
    queue: &mut Vec<ScheduledMessage>,
    id: &str,
    result: Result<(), String>,
) -> bool {
    match result {
        Ok(()) => {
            let before = queue.len();
            queue.retain(|m| m.id != id);
            queue.len() != before
        }
        Err(err) => {
            if let Some(item) = queue.iter_mut().find(|m| m.id == id) {
                item.status = ScheduledMessageStatus::Failed(err);
                true
            } else {
                false
            }
        }
    }
}

fn recompute_room_task_counts(state: &mut NativeAppState, room_id: u64) {
    let my_id = state.my_account_id();
    let (open_total, my_open) = state
        .tasks_by_room
        .get(&room_id)
        .map(|list| {
            let mut open = 0u32;
            let mut mine = 0u32;
            for t in list {
                if t.status == TaskStatus::Open {
                    open = open.saturating_add(1);
                    if my_id > 0 && t.assignee_account_id == my_id {
                        mine = mine.saturating_add(1);
                    }
                }
            }
            (open, mine)
        })
        .unwrap_or((0, 0));
    if let Some(room) = state.rooms.iter_mut().find(|r| r.room_id == room_id) {
        room.task_num = open_total;
        room.mytask_num = my_open;
    }
    state.recompute_badge_counts();
}

fn apply_focus_room_tasks_state(state: &mut NativeAppState) {
    state.config.show_right_panel = true;
    state.room_info.tasks_section_open = true;
}

fn select_priority_room_avatars(
    rooms: &[RoomItem],
    active_room_id: Option<u64>,
    limit: usize,
) -> Vec<(String, bool)> {
    let mut ranked: Vec<&RoomItem> = rooms
        .iter()
        .filter(|r| !r.icon_url.trim().is_empty())
        .collect();
    ranked.sort_by(|a, b| {
        let key = |r: &RoomItem| {
            (
                active_room_id == Some(r.room_id),
                r.sticky,
                r.mention_num > 0,
                r.unread_num > 0,
                r.last_update_time,
            )
        };
        key(b).cmp(&key(a))
    });
    ranked
        .into_iter()
        .take(limit)
        .map(|r| (r.icon_url.clone(), r.room_type == RoomType::Group))
        .collect()
}

fn trim_inactive_room_caches_state(state: &mut NativeAppState, recent_room_order: &[u64]) {
    const MAX_INACTIVE_MESSAGE_ROOMS: usize = 6;
    const MAX_INACTIVE_MESSAGES_PER_ROOM: usize = 50;
    const MAX_RECENT_FILE_ROOMS: usize = 4;
    const MAX_TRANSLATION_ENTRIES: usize = 80;

    let active_id = state.active_room_id;

    // 1. Keep active room's full messages; keep at most 6 recent inactive rooms truncated to latest 50 msgs.
    let mut keep_msg_rooms: HashSet<u64> = HashSet::new();
    if let Some(aid) = active_id {
        keep_msg_rooms.insert(aid);
    }
    let mut inactive_kept = 0usize;
    for &rid in recent_room_order {
        if active_id == Some(rid) {
            continue;
        }
        if state.messages_by_room.contains_key(&rid) && inactive_kept < MAX_INACTIVE_MESSAGE_ROOMS {
            keep_msg_rooms.insert(rid);
            inactive_kept += 1;
        }
    }
    // If messages_by_room contains rooms not yet tracked in recent_room_order, keep up to cap cleanly.
    if inactive_kept < MAX_INACTIVE_MESSAGE_ROOMS {
        let mut extras: Vec<u64> = state
            .messages_by_room
            .keys()
            .copied()
            .filter(|rid| !keep_msg_rooms.contains(rid))
            .collect();
        extras.sort_unstable_by(|a, b| b.cmp(a));
        for rid in extras {
            if inactive_kept >= MAX_INACTIVE_MESSAGE_ROOMS {
                break;
            }
            keep_msg_rooms.insert(rid);
            inactive_kept += 1;
        }
    }
    state
        .messages_by_room
        .retain(|rid, _| keep_msg_rooms.contains(rid));
    for (&rid, msgs) in state.messages_by_room.iter_mut() {
        if active_id != Some(rid) && msgs.len() > MAX_INACTIVE_MESSAGES_PER_ROOM {
            let drain_end = msgs.len() - MAX_INACTIVE_MESSAGES_PER_ROOM;
            msgs.drain(0..drain_end);
        }
    }

    // 2. Evict inactive rooms from files_by_room beyond the 4 most recent rooms.
    let mut keep_file_rooms: HashSet<u64> = HashSet::new();
    if let Some(aid) = active_id {
        keep_file_rooms.insert(aid);
    }
    for &rid in recent_room_order {
        if keep_file_rooms.len() >= MAX_RECENT_FILE_ROOMS {
            break;
        }
        if state.files_by_room.contains_key(&rid) {
            keep_file_rooms.insert(rid);
        }
    }
    state
        .files_by_room
        .retain(|rid, _| keep_file_rooms.contains(rid));

    // 3. Bound message_translations when exceeding 80 entries by keeping active room's messages.
    if state.message_translations.len() > MAX_TRANSLATION_ENTRIES {
        let active_mids: HashSet<String> = active_id
            .and_then(|aid| state.messages_by_room.get(&aid))
            .map(|msgs| msgs.iter().map(|m| m.message_id.clone()).collect())
            .unwrap_or_default();
        state
            .message_translations
            .retain(|mid, _| active_mids.contains(mid));
    }
}

fn resolve_contact_request_account_id(requests: &[ContactRequestItem], req_id: u64) -> u64 {
    requests
        .iter()
        .find(|r| r.request_id == req_id || r.account_id == req_id)
        .map(|r| if r.account_id > 0 { r.account_id } else { req_id })
        .unwrap_or(req_id)
}

fn api_reaction_to_ui(r: Reaction, my_id: u64) -> ReactionItem {
    let reacted_by_me = r.reacted_by_me || (my_id > 0 && r.account_ids.contains(&my_id));
    ReactionItem {
        emoji: reaction_emoji(&r.reaction_type),
        reaction_type: r.reaction_type,
        count: r.count,
        reacted_by_me,
        account_ids: r.account_ids,
    }
}

fn api_reactions_to_ui(reactions: Vec<Reaction>, my_id: u64) -> Vec<ReactionItem> {
    reactions
        .into_iter()
        .filter(|r| r.count > 0)
        .map(|r| api_reaction_to_ui(r, my_id))
        .collect()
}

fn apply_optimistic_reaction_toggle(
    reactions: &mut Vec<ReactionItem>,
    reaction_type: &str,
    my_id: u64,
) -> (bool, Vec<ReactionItem>) {
    let prev = reactions.clone();
    let target = reaction_type.trim();
    let already_selected_this = reactions
        .iter()
        .any(|r| r.reaction_type.eq_ignore_ascii_case(target) && r.reacted_by_me);

    if already_selected_this {
        // Clicking the currently active emoji removes our reaction (`unset_reaction.php`).
        for r in reactions.iter_mut() {
            if r.reaction_type.eq_ignore_ascii_case(target) && r.reacted_by_me {
                r.reacted_by_me = false;
                r.count = r.count.saturating_sub(1);
                r.account_ids.retain(|id| *id != my_id);
            }
        }
        reactions.retain(|r| r.count > 0);
        return (false, prev);
    }

    // Chatwork Web allows 1 reaction per user per message: picking a new emoji via
    // `set_reaction.php` replaces any other emoji we previously reacted with on this message.
    for r in reactions.iter_mut() {
        if !r.reaction_type.eq_ignore_ascii_case(target) && r.reacted_by_me {
            r.reacted_by_me = false;
            r.count = r.count.saturating_sub(1);
            r.account_ids.retain(|id| *id != my_id);
        }
    }

    if let Some(r) = reactions
        .iter_mut()
        .find(|r| r.reaction_type.eq_ignore_ascii_case(target))
    {
        r.reacted_by_me = true;
        r.count = r.count.saturating_add(1);
        if my_id > 0 && !r.account_ids.contains(&my_id) {
            r.account_ids.push(my_id);
        }
    } else {
        reactions.push(ReactionItem {
            emoji: reaction_emoji(target),
            reaction_type: target.to_string(),
            count: 1,
            reacted_by_me: true,
            account_ids: if my_id > 0 { vec![my_id] } else { Vec::new() },
        });
    }
    reactions.retain(|r| r.count > 0);
    (true, prev)
}

fn reconcile_reaction_toggle_result(
    reactions_slot: &mut Vec<ReactionItem>,
    add: bool,
    prev_reactions: Vec<ReactionItem>,
    server_reactions: Option<Vec<Reaction>>,
    my_id: u64,
) {
    match server_reactions {
        Some(reactions) if !reactions.is_empty() => {
            *reactions_slot = api_reactions_to_ui(reactions, my_id);
        }
        Some(_empty) => {
            // Keep optimistic removal when `add == false` (and optimistic addition on minimal
            // `{ success: true }` responses that omit the reaction list).
            let _ = add;
        }
        None => {
            // Request failed — roll back cleanly so no phantom reaction sticks.
            *reactions_slot = prev_reactions;
        }
    }
}

fn reaction_emoji(kind: &str) -> String {
    bbcode::reaction_emoji(kind.trim()).to_string()
}

fn apply_format_to_editor(content: &mut text_editor::Content, tool: ToolbarButtonKind) {
    let text_val = content.text();
    let (start, end) = editor_selection_bytes(content, &text_val);
    let edit = match tool {
        ToolbarButtonKind::Info => formatting::wrap_info(&text_val, start, end, false),
        ToolbarButtonKind::Title => formatting::wrap_info(&text_val, start, end, true),
        ToolbarButtonKind::Code => formatting::wrap_code(&text_val, start, end),
        ToolbarButtonKind::Hr => formatting::insert_hr(&text_val, start, end),
        _ => return,
    };
    *content = text_editor::Content::with_text(&edit.text);
    let pos = byte_offset_to_position(&edit.text, edit.cursor_byte);
    content.move_to(text_editor::Cursor {
        position: pos,
        selection: None,
    });
}

fn editor_selection_bytes(content: &text_editor::Content, text_val: &str) -> (usize, usize) {
    let cursor = content.cursor();
    let a = position_to_byte_offset(text_val, cursor.position);
    let b = cursor
        .selection
        .map(|s| position_to_byte_offset(text_val, s))
        .unwrap_or(a);
    if a <= b { (a, b) } else { (b, a) }
}

/// Convert Iced 0.14 `text_editor::Position` (where `column` is a UTF-8 byte index on the line,
/// matching `cosmic_text::Cursor::index`) into a valid UTF-8 byte offset within `text`.
fn position_to_byte_offset(text: &str, pos: text_editor::Position) -> usize {
    let mut offset = 0usize;
    for (line_idx, segment) in text.split('\n').enumerate() {
        let clean = segment.strip_suffix('\r').unwrap_or(segment);
        if line_idx == pos.line {
            let mut col = pos.column.min(clean.len());
            while col > 0 && !clean.is_char_boundary(col) {
                col -= 1;
            }
            return (offset + col).min(text.len());
        }
        offset += segment.len() + 1;
    }
    text.len()
}

/// Convert a UTF-8 byte offset within `text` into an Iced 0.14 `text_editor::Position`
/// (`column` = UTF-8 byte index on the line, excluding `\r`).
fn byte_offset_to_position(text: &str, byte_offset: usize) -> text_editor::Position {
    let mut clamped = byte_offset.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    let mut line = 0usize;
    let mut line_start = 0usize;
    for (idx, ch) in text.char_indices() {
        if idx >= clamped {
            break;
        }
        if ch == '\n' {
            line += 1;
            line_start = idx + 1;
        }
    }
    let slice = &text[line_start..clamped];
    let col = slice.strip_suffix('\r').unwrap_or(slice).len();
    text_editor::Position { line, column: col }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BuiltinShortcutAction {
    QuitApp,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleShortcutsGuide,
    ToggleGlobalSearch,
    ToggleSettings,
    RefreshAll,
    NavigateBack,
    NavigateForward,
    ToggleComposerExpanded,
}

fn match_builtin_shortcut(
    cmd: bool,
    shift: bool,
    alt: bool,
    kn: &str,
    active_modal: &ActiveModal,
) -> Option<BuiltinShortcutAction> {
    match_builtin_shortcut_for_os(
        cmd,
        shift,
        alt,
        kn,
        active_modal,
        cfg!(target_os = "macos"),
    )
}

fn match_builtin_shortcut_for_os(
    cmd: bool,
    shift: bool,
    alt: bool,
    kn: &str,
    active_modal: &ActiveModal,
    is_macos: bool,
) -> Option<BuiltinShortcutAction> {
    // macOS Quit (`Cmd+Q`): quits cleanly from any modal or login view unless actively recording a shortcut.
    if is_macos && cmd && !shift && !alt && kn.eq_ignore_ascii_case("Q") {
        let is_recording = matches!(
            active_modal,
            ActiveModal::Settings(s) if s.recording_shortcut.is_some()
        );
        if !is_recording {
            return Some(BuiltinShortcutAction::QuitApp);
        }
        return None;
    }
    // Zoom In: allow Shift so `Ctrl++` (`Ctrl+Shift+=`) and `Ctrl+NumpadAdd` work on US/VN keyboards!
    if cmd && !alt && matches!(kn, "=" | "+") {
        return Some(BuiltinShortcutAction::ZoomIn);
    }
    // Zoom Out: allow Shift for `_` / `-` / NumpadSubtract
    if cmd && !alt && matches!(kn, "-" | "_") {
        return Some(BuiltinShortcutAction::ZoomOut);
    }
    // Zoom Reset
    if cmd && !alt && !shift && kn == "0" {
        return Some(BuiltinShortcutAction::ZoomReset);
    }
    // Toggle Shortcuts Guide (`Ctrl+/` / `Ctrl+?` / `Cmd+/` or `F1`)
    if (cmd && !alt && matches!(kn, "/" | "?")) || (!cmd && !alt && !shift && kn == "F1") {
        if matches!(
            active_modal,
            ActiveModal::None | ActiveModal::ShortcutsGuide
        ) {
            return Some(BuiltinShortcutAction::ToggleShortcutsGuide);
        }
        return None;
    }
    // Global Search (`Ctrl+Shift+K` / `Cmd+Shift+K`)
    if cmd && shift && !alt && kn == "K" {
        if matches!(
            active_modal,
            ActiveModal::None | ActiveModal::GlobalSearch(_)
        ) {
            return Some(BuiltinShortcutAction::ToggleGlobalSearch);
        }
        return None;
    }
    // Settings (`Ctrl+,` / `Cmd+,`)
    if cmd && !alt && !shift && kn == "," {
        match active_modal {
            ActiveModal::None => return Some(BuiltinShortcutAction::ToggleSettings),
            ActiveModal::Settings(s) if s.recording_shortcut.is_none() => {
                return Some(BuiltinShortcutAction::ToggleSettings);
            }
            _ => return None,
        }
    }
    // Refresh (`Ctrl+R` / `Cmd+R`)
    if cmd && !alt && !shift && kn == "R" {
        return Some(BuiltinShortcutAction::RefreshAll);
    }
    // Navigation Back / Forward (`Alt+Left` / `Alt+Right`)
    if alt && !cmd && !shift && matches!(active_modal, ActiveModal::None) {
        match kn {
            "Left" => return Some(BuiltinShortcutAction::NavigateBack),
            "Right" => return Some(BuiltinShortcutAction::NavigateForward),
            _ => {}
        }
    }
    // Expand / Collapse Composer (`Ctrl+Shift+E` / `Cmd+Shift+E`)
    if cmd && shift && !alt && kn == "E" && matches!(active_modal, ActiveModal::None) {
        return Some(BuiltinShortcutAction::ToggleComposerExpanded);
    }
    None
}

fn find_builtin_shortcut_conflict(combo: &KeyCombo, lang: Language) -> Option<&'static str> {
    let k = combo.key.as_str();
    if combo.primary && combo.shift && !combo.alt && k.eq_ignore_ascii_case("K") {
        return Some(match lang {
            Language::En => "Global Search",
            Language::Ja => "全体検索",
            Language::Vi => "Tìm kiếm toàn cục",
        });
    }
    if (combo.primary && !combo.alt && matches!(k, "/" | "?"))
        || (!combo.primary && !combo.shift && !combo.alt && k.eq_ignore_ascii_case("F1"))
    {
        return Some(match lang {
            Language::En => "Keyboard Shortcuts",
            Language::Ja => "ショートカット一覧",
            Language::Vi => "Hướng dẫn phím tắt",
        });
    }
    if combo.primary && !combo.shift && !combo.alt && k == "," {
        return Some(match lang {
            Language::En => "Settings",
            Language::Ja => "設定",
            Language::Vi => "Cài đặt",
        });
    }
    if combo.primary && !combo.shift && !combo.alt && k.eq_ignore_ascii_case("R") {
        return Some(match lang {
            Language::En => "Refresh",
            Language::Ja => "更新",
            Language::Vi => "Làm mới dữ liệu",
        });
    }
    if combo.primary && combo.shift && !combo.alt && k.eq_ignore_ascii_case("E") {
        return Some(match lang {
            Language::En => "Expand Composer",
            Language::Ja => "入力欄を拡大",
            Language::Vi => "Mở rộng ô soạn tin",
        });
    }
    if combo.primary && !combo.alt && matches!(k, "=" | "+") {
        return Some(match lang {
            Language::En => "Zoom In",
            Language::Ja => "拡大",
            Language::Vi => "Phóng to",
        });
    }
    if combo.primary && !combo.alt && matches!(k, "-" | "_") {
        return Some(match lang {
            Language::En => "Zoom Out",
            Language::Ja => "縮小",
            Language::Vi => "Thu nhỏ",
        });
    }
    if combo.primary && !combo.shift && !combo.alt && k == "0" {
        return Some(match lang {
            Language::En => "Reset Zoom",
            Language::Ja => "ズームをリセット",
            Language::Vi => "Đặt lại thu phóng",
        });
    }
    if !combo.primary && !combo.shift && combo.alt && matches!(k, "Left" | "Right") {
        return Some(match lang {
            Language::En => "Room Navigation",
            Language::Ja => "チャット履歴移動",
            Language::Vi => "Lùi / Tiến phòng chat",
        });
    }
    None
}

fn iced_key_to_name(key: &keyboard::Key, physical_key: key::Physical) -> Option<String> {
    match key.as_ref() {
        keyboard::Key::Named(named) => {
            let name = match named {
                key::Named::Escape => "Escape",
                key::Named::Enter => "Enter",
                key::Named::Tab => "Tab",
                key::Named::Space => "Space",
                key::Named::Backspace => "Backspace",
                key::Named::Delete => "Delete",
                key::Named::ArrowUp => "Up",
                key::Named::ArrowDown => "Down",
                key::Named::ArrowLeft => "Left",
                key::Named::ArrowRight => "Right",
                key::Named::Home => "Home",
                key::Named::End => "End",
                key::Named::PageUp => "PageUp",
                key::Named::PageDown => "PageDown",
                key::Named::F1 => "F1",
                key::Named::F2 => "F2",
                key::Named::F3 => "F3",
                key::Named::F4 => "F4",
                key::Named::F5 => "F5",
                key::Named::F6 => "F6",
                key::Named::F7 => "F7",
                key::Named::F8 => "F8",
                key::Named::F9 => "F9",
                key::Named::F10 => "F10",
                key::Named::F11 => "F11",
                key::Named::F12 => "F12",
                key::Named::Control
                | key::Named::Shift
                | key::Named::Alt
                | key::Named::AltGraph
                | key::Named::Meta
                | key::Named::Super
                | key::Named::Hyper => return None,
                _ => return physical_key_to_name(physical_key),
            };
            Some(name.to_string())
        }
        keyboard::Key::Character(s) => {
            let has_control = s.chars().any(|c| c.is_control());
            if !has_control && !s.trim().is_empty() && s.is_ascii() {
                if let Some(norm) = shortcuts::normalize_key_name(s) {
                    return Some(norm);
                }
            }
            if let Some(phys) = physical_key_to_name(physical_key) {
                return Some(phys);
            }
            if !has_control {
                shortcuts::normalize_key_name(s)
            } else {
                None
            }
        }
        keyboard::Key::Unidentified => physical_key_to_name(physical_key),
    }
}

fn physical_key_to_name(physical_key: key::Physical) -> Option<String> {
    let key::Physical::Code(code) = physical_key else {
        return None;
    };
    let name = match code {
        key::Code::KeyA => "A",
        key::Code::KeyB => "B",
        key::Code::KeyC => "C",
        key::Code::KeyD => "D",
        key::Code::KeyE => "E",
        key::Code::KeyF => "F",
        key::Code::KeyG => "G",
        key::Code::KeyH => "H",
        key::Code::KeyI => "I",
        key::Code::KeyJ => "J",
        key::Code::KeyK => "K",
        key::Code::KeyL => "L",
        key::Code::KeyM => "M",
        key::Code::KeyN => "N",
        key::Code::KeyO => "O",
        key::Code::KeyP => "P",
        key::Code::KeyQ => "Q",
        key::Code::KeyR => "R",
        key::Code::KeyS => "S",
        key::Code::KeyT => "T",
        key::Code::KeyU => "U",
        key::Code::KeyV => "V",
        key::Code::KeyW => "W",
        key::Code::KeyX => "X",
        key::Code::KeyY => "Y",
        key::Code::KeyZ => "Z",
        key::Code::Digit0 | key::Code::Numpad0 => "0",
        key::Code::Digit1 | key::Code::Numpad1 => "1",
        key::Code::Digit2 | key::Code::Numpad2 => "2",
        key::Code::Digit3 | key::Code::Numpad3 => "3",
        key::Code::Digit4 | key::Code::Numpad4 => "4",
        key::Code::Digit5 | key::Code::Numpad5 => "5",
        key::Code::Digit6 | key::Code::Numpad6 => "6",
        key::Code::Digit7 | key::Code::Numpad7 => "7",
        key::Code::Digit8 | key::Code::Numpad8 => "8",
        key::Code::Digit9 | key::Code::Numpad9 => "9",
        key::Code::Slash | key::Code::NumpadDivide => "/",
        key::Code::Equal | key::Code::NumpadEqual => "=",
        key::Code::NumpadAdd => "+",
        key::Code::Minus | key::Code::NumpadSubtract => "-",
        key::Code::Comma | key::Code::NumpadComma => ",",
        key::Code::Period | key::Code::NumpadDecimal => ".",
        key::Code::F1 => "F1",
        key::Code::F2 => "F2",
        key::Code::F3 => "F3",
        key::Code::F4 => "F4",
        key::Code::F5 => "F5",
        key::Code::F6 => "F6",
        key::Code::F7 => "F7",
        key::Code::F8 => "F8",
        key::Code::F9 => "F9",
        key::Code::F10 => "F10",
        key::Code::F11 => "F11",
        key::Code::F12 => "F12",
        key::Code::ArrowLeft => "Left",
        key::Code::ArrowRight => "Right",
        key::Code::ArrowUp => "Up",
        key::Code::ArrowDown => "Down",
        key::Code::Escape => "Escape",
        key::Code::Enter | key::Code::NumpadEnter => "Enter",
        key::Code::Tab => "Tab",
        key::Code::Space => "Space",
        key::Code::Backspace => "Backspace",
        key::Code::Delete => "Delete",
        key::Code::Home => "Home",
        key::Code::End => "End",
        key::Code::PageUp => "PageUp",
        key::Code::PageDown => "PageDown",
        _ => return None,
    };
    Some(name.to_string())
}

fn parse_task_limit_unix(date: &str, time_hm: &str, limit_type: TaskLimitType) -> Option<i64> {
    if limit_type == TaskLimitType::None || date.trim().is_empty() {
        return None;
    }
    let d = NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").ok()?;
    let t = if limit_type == TaskLimitType::Time && !time_hm.trim().is_empty() {
        NaiveTime::parse_from_str(time_hm.trim(), "%H:%M")
            .unwrap_or_else(|_| NaiveTime::from_hms_opt(23, 59, 0).unwrap())
    } else {
        NaiveTime::from_hms_opt(23, 59, 0).unwrap()
    };
    let naive = NaiveDateTime::new(d, t);
    Local
        .from_local_datetime(&naive)
        .single()
        .map(|dt| dt.timestamp())
}

fn read_clipboard_image_to_temp() -> Result<PendingAttachment, String> {
    let mut clipboard = arboard::Clipboard::new()
        .map_err(|e| format!("Không thể truy cập clipboard: {e}"))?;
    let img = clipboard
        .get_image()
        .map_err(|_| "Clipboard không chứa hình ảnh.".to_string())?;
    let w = img.width as u32;
    let h = img.height as u32;
    let rgba = image::RgbaImage::from_raw(w, h, img.bytes.into_owned())
        .ok_or_else(|| "Dữ liệu ảnh clipboard không hợp lệ.".to_string())?;
    let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let filename = format!("clipboard_{ts}.png");
    let path = crate::downloads::temp_preview_path(&filename)
        .map_err(|e| format!("Không thể tạo file tạm cho ảnh clipboard: {e}"))?;
    rgba.save(&path)
        .map_err(|e| format!("Không thể lưu ảnh clipboard: {e}"))?;
    let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    Ok(PendingAttachment {
        path,
        filename,
        size_bytes,
        is_image: true,
    })
}

/// Strict allowlist of non-executable document/media extensions permitted for `open::that`.
/// Rejects executables, scripts, shortcuts, installers (`.exe`, `.bat`, `.cmd`, `.ps1`, `.vbs`,
/// `.js`, `.lnk`, `.msi`, `.scr`, `.hta`, etc.) so ShellExecuteW can never run untrusted payloads.
fn is_safe_system_open_extension(filename_or_path: &str) -> bool {
    let ext = file_preview::file_extension(filename_or_path);
    matches!(
        ext.as_str(),
        "pdf"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "bmp"
            | "svg"
            | "ico"
            | "mp4"
            | "m4v"
            | "mov"
            | "webm"
            | "mkv"
            | "avi"
            | "mp3"
            | "wav"
            | "ogg"
            | "m4a"
            | "flac"
            | "txt"
            | "log"
            | "md"
            | "csv"
            | "json"
            | "xml"
            | "yaml"
            | "yml"
            | "docx"
            | "xlsx"
            | "pptx"
            | "doc"
            | "xls"
            | "ppt"
            | "rtf"
            | "odt"
            | "ods"
            | "odp"
    )
}

/// Scroll target for the bottom-anchored (`Anchor::End`) chat timeline.
/// In Iced 0.14 `iced_widget::scrollable`, with `Anchor::End` (`theme::thin_scrollbar_bottom()`):
/// - `RelativeOffset::START` (`y = 0.0`) is the **BOTTOM (newest messages)**
/// - `RelativeOffset::END` (`y = 1.0`) / `operation::snap_to_end` is the **TOP (oldest messages)**
fn snap_timeline_to_latest(id: &iced::widget::Id) -> Task<AppMsg> {
    operation::snap_to(
        id.clone(),
        scrollable::RelativeOffset {
            x: None,
            y: Some(0.0),
        },
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TimelineScrollState {
    scrolled_up: bool,
    near_top_expand: bool,
    at_top_load_older: bool,
}

/// Evaluate scroll offsets for a bottom-anchored (`Anchor::End`) timeline scrollable
/// with hysteresis (`show > 140px`, `hide < 40px`) so the "Jump to latest" pill never flickers.
///
/// Under `Anchor::End`:
/// - `abs_y == 0.0`, `rel_y == 0.0` => at the **BOTTOM (newest messages)**
/// - `abs_y > 0.0`, `rel_y -> 1.0` => scrolled UP toward **TOP (older messages)**
fn evaluate_bottom_anchored_scroll(
    abs_y: f32,
    rel_y: f32,
    viewport_height: f32,
    content_height: f32,
    was_scrolled_up: bool,
) -> TimelineScrollState {
    let max_scroll = (content_height - viewport_height).max(0.0);
    if max_scroll <= 1.0 || !abs_y.is_finite() || !rel_y.is_finite() {
        return TimelineScrollState {
            scrolled_up: false,
            near_top_expand: false,
            at_top_load_older: false,
        };
    }
    let clamped_rel = rel_y.clamp(0.0, 1.0);
    let scrolled_up = if was_scrolled_up {
        abs_y >= TIMELINE_SCROLLED_UP_HIDE_PX
    } else {
        abs_y > TIMELINE_SCROLLED_UP_SHOW_PX
    };
    TimelineScrollState {
        scrolled_up,
        near_top_expand: clamped_rel >= TIMELINE_NEAR_TOP_REL,
        at_top_load_older: max_scroll > 40.0 && clamped_rel >= TIMELINE_AUTO_LOAD_OLDER_REL,
    }
}

/// Compute the `Anchor::End` relative Y scroll target (`0.0` = bottom/newest, `1.0` = top/oldest)
/// for jumping directly to message index `idx` within `total` chronological messages and `visible_window`.
fn compute_jump_relative_y(idx: usize, total: usize, visible_window: usize) -> f32 {
    if total <= 1 {
        return 0.0;
    }
    let start_idx = total.saturating_sub(visible_window.max(20));
    let visible_len = total.saturating_sub(start_idx);
    if visible_len <= 1 {
        return 0.0;
    }
    let pos_in_slice = idx.saturating_sub(start_idx).min(visible_len - 1);
    ((visible_len - 1 - pos_in_slice) as f32 / (visible_len - 1) as f32).clamp(0.0, 1.0)
}

/// Apply an Iced `text_editor::Action` in strictly read-only mode (blocking all edits)
/// and mirror the currently highlighted selection into `snippet`.
fn apply_readonly_text_select_action(
    content: &mut text_editor::Content,
    snippet: &mut String,
    action: text_editor::Action,
) {
    if !action.is_edit() {
        content.perform(action);
        *snippet = content.selection().unwrap_or_default();
    }
}

/// Compute the message ID where the red Chatwork "Tin nhắn chưa đọc" divider should appear
/// given chronological `messages` and a room's `unread_count` before marking read.
fn compute_unread_divider_message_id(messages: &[ChatMessage], unread_count: u32) -> Option<String> {
    if unread_count == 0 || messages.is_empty() {
        return None;
    }
    let idx = messages.len().saturating_sub(unread_count as usize);
    messages.get(idx).map(|m| m.message_id.clone())
}

fn format_notification_title(sender_name: &str, room_name: &str) -> String {
    let sender = sender_name.trim();
    let room = room_name.trim();
    if sender.is_empty() {
        if room.is_empty() {
            APP_NAME.to_string()
        } else {
            room.to_string()
        }
    } else if room.is_empty() || room.eq_ignore_ascii_case(sender) {
        sender.to_string()
    } else {
        format!("{sender} — {room}")
    }
}

fn resolve_plain_text_for_notification(
    state: &NativeAppState,
    raw: &str,
    lang: &str,
) -> String {
    bbcode::to_plain_text_resolved(raw, lang, |aid| state.resolve_known_account_name(aid))
}

fn collect_account_ids_from_bbnodes(nodes: &[bbcode::BbNode], out: &mut Vec<u64>) {
    for node in nodes {
        match node {
            bbcode::BbNode::To { account_id }
            | bbcode::BbNode::Reply { account_id, .. }
            | bbcode::BbNode::Picon { account_id, .. }
            | bbcode::BbNode::Pname { account_id } => {
                if *account_id > 0 {
                    out.push(*account_id);
                }
            }
            bbcode::BbNode::Quote {
                author_id, body, ..
            } => {
                if let Some(aid) = author_id {
                    if *aid > 0 {
                        out.push(*aid);
                    }
                }
                collect_account_ids_from_bbnodes(body, out);
            }
            bbcode::BbNode::Info { title, body } => {
                if let Some(t) = title {
                    collect_account_ids_from_bbnodes(t, out);
                }
                collect_account_ids_from_bbnodes(body, out);
            }
            bbcode::BbNode::Task {
                assignee_ids, body, ..
            } => {
                for &aid in assignee_ids {
                    if aid > 0 {
                        out.push(aid);
                    }
                }
                collect_account_ids_from_bbnodes(body, out);
            }
            _ => {}
        }
    }
}

/// Guard room navigation so invalid or inaccessible `#!rid...` links never boot the user
/// out of their current chat room.
fn is_room_accessible_for_navigation(rooms: &[RoomItem], room_id: u64) -> bool {
    if room_id == 0 {
        return false;
    }
    rooms.is_empty() || rooms.iter().any(|r| r.room_id == room_id)
}

/// Validate a `load_chat_around` payload before redirecting to `room_id`/`target_message_id`.
fn validate_jump_link_payload(
    rooms: &[RoomItem],
    room_id: u64,
    target_message_id: &str,
    messages: &[Message],
) -> Result<(), &'static str> {
    if !is_room_accessible_for_navigation(rooms, room_id) {
        return Err(
            "Liên kết không hợp lệ hoặc phòng chat không tồn tại / bạn không có quyền truy cập.",
        );
    }
    if target_message_id.trim().is_empty()
        || !messages.iter().any(|m| m.message_id == target_message_id)
    {
        return Err("Liên kết tin nhắn không tồn tại hoặc đã bị xóa.");
    }
    Ok(())
}

fn merge_validated_jump_messages(
    messages_by_room: &mut HashMap<u64, Vec<ChatMessage>>,
    room_id: u64,
    incoming: Vec<ChatMessage>,
) {
    let entry = messages_by_room.entry(room_id).or_default();
    let mut by_id: HashMap<String, ChatMessage> = entry
        .drain(..)
        .map(|m| (m.message_id.clone(), m))
        .collect();
    for m in incoming {
        by_id.insert(m.message_id.clone(), m);
    }
    *entry = by_id.into_values().collect();
    entry.sort_by_key(|m| (m.send_time, m.message_id.parse::<u64>().unwrap_or(0)));
}

fn delete_ai_recent_result_state(state: &mut NativeAppState, id: u64) -> bool {
    let before = state.ai.recent_results.len();
    state.ai.recent_results.retain(|e| e.id != id);
    let removed = state.ai.recent_results.len() < before;
    if state.ai.latest_result.as_ref().is_some_and(|r| r.id == id) {
        state.ai.latest_result = None;
    }
    if state.ai.recent_results.is_empty() {
        state.room_info.ai_show_recent = false;
    }
    removed
}

fn clear_ai_recent_results_state(state: &mut NativeAppState) {
    state.ai.recent_results.clear();
    state.ai.latest_result = None;
    state.ai.error = None;
    state.room_info.ai_show_recent = false;
}

fn apply_profile_field_change(
    form: &mut MyProfileFormState,
    field: ProfileField,
    value: String,
) {
    form.error = None;
    form.status = None;
    match field {
        ProfileField::Name => form.name = value,
        ProfileField::ChatworkId => {
            form.chatwork_id = value;
            form.cwid_available = None;
        }
        ProfileField::OrganizationName => form.organization_name = value,
        ProfileField::Department => form.department = value,
        ProfileField::Title => form.title = value,
        ProfileField::Address => form.address = value,
        ProfileField::Url => form.url = value,
        ProfileField::Mail => form.mail = value,
        ProfileField::TelOrganization => form.tel_organization = value,
        ProfileField::TelExtension => form.tel_extension = value,
        ProfileField::TelMobile => form.tel_mobile = value,
        ProfileField::Facebook => form.facebook = value,
        ProfileField::Twitter => form.twitter = value,
        ProfileField::Skype => form.skype = value,
    }
}

fn apply_profile_privacy_change(
    form: &mut MyProfileFormState,
    field: ProfilePrivacyField,
    scope: api_profile::ProfilePrivacyScope,
) {
    form.error = None;
    form.status = None;
    match field {
        ProfilePrivacyField::OrganizationName => form.privacy.organization_name = scope,
        ProfilePrivacyField::Department => form.privacy.department = scope,
        ProfilePrivacyField::Title => form.privacy.title = scope,
        ProfilePrivacyField::Address => form.privacy.address = scope,
        ProfilePrivacyField::Url => form.privacy.url = scope,
        ProfilePrivacyField::Mail => form.privacy.mail = scope,
        ProfilePrivacyField::TelOrganization => form.privacy.tel_organization = scope,
        ProfilePrivacyField::TelExtension => form.privacy.tel_extension = scope,
        ProfilePrivacyField::TelMobile => form.privacy.tel_mobile = scope,
        ProfilePrivacyField::Introduction => form.privacy.introduction = scope,
        ProfilePrivacyField::Facebook => form.privacy.facebook = scope,
        ProfilePrivacyField::Twitter => form.privacy.twitter = scope,
        ProfilePrivacyField::Skype => form.privacy.skype = scope,
    }
}

/// Returns `true` when the 80ms animation tick subscription should be active (animated GIFs
/// loaded or any live spinner visible). Callers additionally gate on `window_focused && !window_hidden`
/// so unfocused/minimized windows incur zero idle CPU.
fn should_run_animation_tick_state(state: &NativeAppState) -> bool {
    !state.animated_emoticons.is_empty()
        || matches!(
            state.sync_status,
            SyncStatus::Connecting | SyncStatus::Reconnecting { .. }
        )
        || state.loading_room_messages
        || state.ai.loading
        || matches!(
            state.active_modal,
            ActiveModal::GlobalSearch(ref gs) if gs.loading
        )
        || matches!(
            state.active_modal,
            ActiveModal::MemberAction(ref ma) if ma.loading_profile
        )
        || matches!(
            state.active_modal,
            ActiveModal::Settings(ref s)
                if s.profile_form.loading
                    || s.profile_form.saving
                    || s.profile_form.uploading_avatar
                    || s.profile_form.uploading_cover
                    || s.profile_form.checking_cwid
        )
        || matches!(
            state.active_modal,
            ActiveModal::Update(_)
                if matches!(
                    state.updater_status.phase,
                    "checking" | "downloading" | "installing"
                )
        )
}

fn collect_emoticon_filenames_from_bbnodes(
    nodes: &[bbcode::BbNode],
    out: &mut Vec<&'static str>,
) {
    for node in nodes {
        match node {
            bbcode::BbNode::Emoticon { code, .. } => {
                if let Some(filename) = bbcode::emoticon_asset_filename_for_code(code) {
                    out.push(filename);
                }
            }
            bbcode::BbNode::Quote { body, .. } | bbcode::BbNode::Task { body, .. } => {
                collect_emoticon_filenames_from_bbnodes(body, out);
            }
            bbcode::BbNode::Info { title, body } => {
                if let Some(t) = title {
                    collect_emoticon_filenames_from_bbnodes(t, out);
                }
                collect_emoticon_filenames_from_bbnodes(body, out);
            }
            _ => {}
        }
    }
}

fn collect_emoticon_filenames_from_messages(messages: &[ChatMessage]) -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut seen: HashSet<&'static str> = HashSet::new();
    let mut raw = Vec::new();
    for m in messages {
        raw.clear();
        collect_emoticon_filenames_from_bbnodes(&m.parsed_nodes, &mut raw);
        for f in raw.drain(..) {
            if seen.insert(f) {
                out.push(f);
            }
        }
        for r in &m.reactions {
            if let Some(f) = bbcode::emoticon_asset_filename_for_reaction(&r.reaction_type) {
                if seen.insert(f) {
                    out.push(f);
                }
            }
        }
    }
    out
}

fn build_member_action_modal_state(
    state: &NativeAppState,
    api_contacts: &HashMap<u64, Account>,
    account_id: u64,
    room_id: Option<u64>,
    has_client: bool,
) -> MemberActionModalState {
    let my_id = state.my_account_id();
    let me = state.my_profile.as_ref().filter(|p| p.account_id == account_id);
    let known = state.known_accounts.get(&account_id);
    let api_acc = api_contacts.get(&account_id);
    let contact = state.contacts.iter().find(|c| c.account_id == account_id);
    let room_member = room_id
        .and_then(|rid| state.room_members.get(&rid))
        .and_then(|list| list.iter().find(|m| m.account_id == account_id))
        .or_else(|| {
            state
                .room_members
                .values()
                .find_map(|list| list.iter().find(|m| m.account_id == account_id))
        });

    let pick_str = |candidates: &[Option<&str>]| -> String {
        candidates
            .iter()
            .flatten()
            .map(|s| s.trim())
            .find(|s| !s.is_empty())
            .unwrap_or_default()
            .to_string()
    };

    let name = [
        me.map(|p| p.name.as_str()),
        known.map(|c| c.name.as_str()),
        api_acc.map(|a| a.name.as_str()),
        contact.map(|c| c.name.as_str()),
        room_member.map(|m| m.name.as_str()),
    ]
    .into_iter()
    .flatten()
    .map(str::trim)
    .find(|s| !s.is_empty() && !s.starts_with("User #"))
    .map(str::to_string)
    .unwrap_or_else(|| state.resolve_account_name(account_id));

    let chatwork_id = pick_str(&[
        me.map(|p| p.chatwork_id.as_str()),
        api_acc.map(|a| a.chatwork_id.as_str()),
        known.map(|c| c.chatwork_id.as_str()),
        contact.map(|c| c.chatwork_id.as_str()),
        room_member.map(|m| m.chatwork_id.as_str()),
    ]);
    let organization_name = pick_str(&[
        me.map(|p| p.organization_name.as_str()),
        api_acc.map(|a| a.organization_name.as_str()),
        known.map(|c| c.organization_name.as_str()),
        contact.map(|c| c.organization_name.as_str()),
        room_member.map(|m| m.organization_name.as_str()),
    ]);
    let department = pick_str(&[
        me.map(|p| p.department.as_str()),
        api_acc.map(|a| a.department.as_str()),
        known.map(|c| c.department.as_str()),
        contact.map(|c| c.department.as_str()),
        room_member.map(|m| m.department.as_str()),
    ]);
    let title = pick_str(&[
        me.map(|p| p.title.as_str()),
        api_acc.map(|a| a.title.as_str()),
    ]);
    let introduction = pick_str(&[api_acc.map(|a| a.introduction.as_str())]);
    let mail = pick_str(&[api_acc.map(|a| a.mail.as_str())]);
    let url = pick_str(&[api_acc.map(|a| a.url.as_str())]);
    let raw_avatar = pick_str(&[
        me.map(|p| p.avatar_url.as_str()),
        known.map(|c| c.avatar_url.as_str()),
        api_acc.map(|a| a.avatar_image_url.as_str()),
        contact.map(|c| c.avatar_url.as_str()),
        room_member.map(|m| m.avatar_url.as_str()),
    ]);
    let avatar_url = resolve_chatwork_asset_url(&state.host_url, &raw_avatar);

    let role = room_id.and_then(|rid| {
        state
            .room_members
            .get(&rid)
            .and_then(|list| list.iter().find(|m| m.account_id == account_id))
            .map(|m| m.role)
            .or_else(|| {
                state
                    .rooms
                    .iter()
                    .find(|r| r.room_id == rid)
                    .and_then(|r| r.member_roles.get(&account_id).copied())
            })
    });

    let direct_room_id = if my_id > 0 && account_id == my_id {
        state
            .rooms
            .iter()
            .find(|r| r.room_type == RoomType::My)
            .map(|r| r.room_id)
    } else {
        state
            .rooms
            .iter()
            .find(|r| {
                r.room_type == RoomType::Direct
                    && (r.direct_partner_id == Some(account_id)
                        || r.member_ids.contains(&account_id))
            })
            .map(|r| r.room_id)
            .or_else(|| contact.and_then(|c| c.room_id))
            .or_else(|| known.and_then(|c| c.room_id))
            .or_else(|| api_acc.and_then(|a| a.room_id))
            .filter(|&rid| rid > 0)
    };

    MemberActionModalState {
        account_id,
        room_id,
        name,
        chatwork_id,
        organization_name,
        department,
        title,
        introduction,
        mail,
        url,
        avatar_url,
        role,
        direct_room_id,
        show_full_profile: false,
        loading_profile: has_client,
        error: None,
    }
}

fn apply_loaded_account_to_member_modal(
    modal: &mut MemberActionModalState,
    acc: &Account,
    resolved_avatar: &str,
) {
    modal.loading_profile = false;
    modal.error = None;
    let clean_name = acc.name.trim();
    if !clean_name.is_empty() && !clean_name.starts_with("User #") {
        modal.name = clean_name.to_string();
    }
    if !acc.chatwork_id.trim().is_empty() {
        modal.chatwork_id = acc.chatwork_id.trim().to_string();
    }
    if !acc.organization_name.trim().is_empty() {
        modal.organization_name = acc.organization_name.trim().to_string();
    }
    if !acc.department.trim().is_empty() {
        modal.department = acc.department.trim().to_string();
    }
    if !acc.title.trim().is_empty() {
        modal.title = acc.title.trim().to_string();
    }
    if !acc.introduction.trim().is_empty() {
        modal.introduction = acc.introduction.trim().to_string();
    }
    if !acc.mail.trim().is_empty() {
        modal.mail = acc.mail.trim().to_string();
    }
    if !acc.url.trim().is_empty() {
        modal.url = acc.url.trim().to_string();
    }
    if !resolved_avatar.trim().is_empty() {
        modal.avatar_url = resolved_avatar.trim().to_string();
    }
    if let Some(rid) = acc.room_id.filter(|&r| r > 0) {
        if modal.direct_room_id.is_none() {
            modal.direct_room_id = Some(rid);
        }
    }
}

fn resolved_ui_language(state: &NativeAppState) -> Language {
    let setting = LanguageSetting::from_code(state.config.language.code());
    Language::resolve(setting, state.config.local_language.as_deref())
}

fn resolved_ui_lang_code(state: &NativeAppState) -> &'static str {
    match resolved_ui_language(state) {
        Language::Vi => "vi",
        Language::Ja => "ja",
        Language::En => "en",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bottom_anchored_scroll_semantics_never_invert() {
        // At BOTTOM (newest messages): abs_y = 0, rel_y = 0 -> NOT scrolled up, do NOT load older!
        let at_bottom = evaluate_bottom_anchored_scroll(0.0, 0.0, 600.0, 3000.0, false);
        assert!(!at_bottom.scrolled_up);
        assert!(!at_bottom.near_top_expand);
        assert!(!at_bottom.at_top_load_older);

        // Slightly up (100px, below 140px show threshold) -> pill stays hidden
        let slight_up = evaluate_bottom_anchored_scroll(100.0, 100.0 / 2400.0, 600.0, 3000.0, false);
        assert!(!slight_up.scrolled_up);
        assert!(!slight_up.near_top_expand);

        // Scrolled up 200px (> 140px) toward older messages -> show "Jump to latest" pill
        let mid_up = evaluate_bottom_anchored_scroll(200.0, 200.0 / 2400.0, 600.0, 3000.0, false);
        assert!(mid_up.scrolled_up);
        assert!(!mid_up.near_top_expand);
        assert!(!mid_up.at_top_load_older);

        // Hysteresis: while shown, staying at 100px (>= 40px) keeps pill visible; dropping to 30px hides it
        let hold_pill = evaluate_bottom_anchored_scroll(100.0, 100.0 / 2400.0, 600.0, 3000.0, true);
        assert!(hold_pill.scrolled_up);
        let hide_pill = evaluate_bottom_anchored_scroll(30.0, 30.0 / 2400.0, 600.0, 3000.0, true);
        assert!(!hide_pill.scrolled_up);

        // Near TOP (oldest messages, rel_y = 0.91) -> expand visible window, don't auto-fetch yet
        let near_top = evaluate_bottom_anchored_scroll(2184.0, 0.91, 600.0, 3000.0, true);
        assert!(near_top.scrolled_up);
        assert!(near_top.near_top_expand);
        assert!(!near_top.at_top_load_older);

        // At TOP (oldest messages, rel_y = 0.94, even on moderately tall 680px content) -> trigger LoadOlderMessages!
        let at_top = evaluate_bottom_anchored_scroll(2256.0, 0.94, 600.0, 3000.0, true);
        assert!(at_top.scrolled_up);
        assert!(at_top.near_top_expand);
        assert!(at_top.at_top_load_older);
        let modest_top = evaluate_bottom_anchored_scroll(76.0, 0.95, 600.0, 680.0, false);
        assert!(modest_top.at_top_load_older);

        // Non-scrollable short room (NaN rel_y) -> safe false across all flags
        let short_room = evaluate_bottom_anchored_scroll(0.0, f32::NAN, 600.0, 400.0, true);
        assert!(!short_room.scrolled_up);
        assert!(!short_room.near_top_expand);
        assert!(!short_room.at_top_load_older);
    }

    #[test]
    fn notification_title_deduplicates_dm_name() {
        assert_eq!(format_notification_title("Binh", "Binh"), "Binh");
        assert_eq!(
            format_notification_title("Binh", "THK Dev Team"),
            "Binh — THK Dev Team"
        );
        assert_eq!(format_notification_title("", "THK Dev Team"), "THK Dev Team");
        assert_eq!(format_notification_title("", ""), APP_NAME);
    }

    #[test]
    fn jump_relative_y_and_readonly_text_selection_work_accurately() {
        // Under Anchor::End: newest message -> 0.0 (bottom), oldest visible -> 1.0 (top), middle -> 0.5
        assert!((compute_jump_relative_y(99, 100, 35) - 0.0).abs() < 1e-5);
        assert!((compute_jump_relative_y(65, 100, 35) - 1.0).abs() < 1e-5);
        assert!((compute_jump_relative_y(82, 100, 35) - 0.5).abs() < 1e-5);
        assert!((compute_jump_relative_y(0, 1, 35) - 0.0).abs() < 1e-5);

        // Read-only text selection blocks all edits while allowing selection and tracking `selection()`
        let original = "Xin chào team THK!";
        let mut content: text_editor::Content = text_editor::Content::with_text(original);
        let mut snippet = String::new();

        // Attempting to insert or backspace must be blocked
        apply_readonly_text_select_action(
            &mut content,
            &mut snippet,
            text_editor::Action::Edit(text_editor::Edit::Insert('X')),
        );
        apply_readonly_text_select_action(
            &mut content,
            &mut snippet,
            text_editor::Action::Edit(text_editor::Edit::Backspace),
        );
        assert_eq!(content.text().trim(), original);
        assert!(snippet.is_empty());

        // SelectAll must succeed and populate `snippet`
        apply_readonly_text_select_action(&mut content, &mut snippet, text_editor::Action::SelectAll);
        assert_eq!(snippet, original);
        assert_eq!(content.text().trim(), original);
    }

    #[test]
    fn switching_rooms_discards_files_and_invalidates_pending_picks() {
        let mut state = NativeAppState::new(AppConfig::default());
        state.set_composer_room(Some(1));
        state.composer.pending_attachments.push(PendingAttachment {
            path: PathBuf::from("report.txt"),
            filename: "report.txt".into(),
            size_bytes: 10,
            is_image: false,
        });
        let original = state.composer_room_generation;
        state.set_composer_room(Some(1));
        assert_eq!(state.composer_room_generation, original);
        assert_eq!(state.composer.pending_attachments.len(), 1);

        state.set_composer_room(Some(2));
        assert!(state.composer.pending_attachments.is_empty());
        state.set_composer_room(Some(1));
        assert_ne!(state.composer_room_generation, original);
        assert!(state.composer.pending_attachments.is_empty());
    }

    #[test]
    fn task_quote_cursor_can_append_text_after_closing_tag() {
        let quoted = formatting::format_task_quote(5, 42, "Nội dung gốc");
        let mut body: text_editor::Content = text_editor::Content::with_text(&quoted);
        body.move_to(text_editor::Cursor {
            position: byte_offset_to_position(&quoted, quoted.len()),
            selection: None,
        });
        body.perform(text_editor::Action::Edit(text_editor::Edit::Insert('ệ')));
        assert_eq!(body.text(), quoted + "ệ");
    }

    #[test]
    fn composer_mention_trigger_works_on_live_iced_text_editor_content() {
        let mut content: text_editor::Content = text_editor::Content::new();
        for ch in "Chào bạn @nguy".chars() {
            content.perform(text_editor::Action::Edit(text_editor::Edit::Insert(ch)));
        }
        let text = content.text();
        let pos = content.cursor().position;
        let cursor_byte = position_to_byte_offset(&text, pos);
        let q = mention::detect_mention_trigger(&text, cursor_byte)
            .expect("live Iced text_editor should trigger @ mention after Vietnamese text");
        assert_eq!(q.query, "nguy");

        let members = vec![
            (
                42u64,
                "Nguyễn Văn A".to_string(),
                "nguyenvana".to_string(),
                String::new(),
            ),
            (
                99u64,
                "Trần Thị B".to_string(),
                "tranthib".to_string(),
                String::new(),
            ),
        ];
        let cands = mention::filter_mention_candidates_with_ids(&members, &q.query, &text, 1);
        assert_eq!(cands.len(), 1);
        assert_eq!(cands[0].account_id, Some(42));
        assert_eq!(cands[0].chatwork_id, "nguyenvana");

        let (applied, new_cursor_byte) = mention::apply_mention(&text, &q, &cands[0]);
        assert!(applied.contains("[To:42]Nguyễn Văn A\n"));
        let new_pos = byte_offset_to_position(&applied, new_cursor_byte);
        assert_eq!(position_to_byte_offset(&applied, new_pos), new_cursor_byte);

        // Verify unread divider helper picks the exact first unread message
        let msgs: Vec<ChatMessage> = (1..=5)
            .map(|i| ChatMessage {
                message_id: i.to_string(),
                ..Default::default()
            })
            .collect();
        assert_eq!(compute_unread_divider_message_id(&msgs, 0), None);
        assert_eq!(
            compute_unread_divider_message_id(&msgs, 2),
            Some("4".to_string())
        );
        assert_eq!(
            compute_unread_divider_message_id(&msgs, 10),
            Some("1".to_string())
        );
    }

    #[test]
    fn position_byte_offset_roundtrip_handles_vietnamese_utf8() {
        let text = "Chào bạn @nguyễn\nDòng thứ hai @trần";
        // End of line 0 ("Chào bạn @nguyễn") — multi-byte Vietnamese chars!
        let line0 = "Chào bạn @nguyễn";
        let pos0 = text_editor::Position {
            line: 0,
            column: line0.len(),
        };
        let off0 = position_to_byte_offset(text, pos0);
        assert_eq!(off0, line0.len());
        assert_eq!(byte_offset_to_position(text, off0), pos0);
        let q0 = mention::detect_mention_trigger(text, off0).expect("detect mention after Vietnamese text");
        assert_eq!(q0.query, "nguyễn");

        // Mid-char byte column safely snaps down to a valid UTF-8 boundary (never panics)
        let mid_pos = text_editor::Position { line: 0, column: 3 }; // inside 'à' (bytes 2..4)
        let mid_off = position_to_byte_offset(text, mid_pos);
        assert!(text.is_char_boundary(mid_off));
        assert_eq!(mid_off, 2);

        // End of line 1 ("Dòng thứ hai @trần")
        let line1 = "Dòng thứ hai @trần";
        let pos1 = text_editor::Position {
            line: 1,
            column: line1.len(),
        };
        let off1 = position_to_byte_offset(text, pos1);
        assert_eq!(off1, text.len());
        assert_eq!(byte_offset_to_position(text, off1), pos1);
        let q1 = mention::detect_mention_trigger(text, off1).expect("detect mention on line 1");
        assert_eq!(q1.query, "trần");
    }

    #[test]
    fn preparsed_bbcode_extracts_nested_account_ids_and_pure_system_flag() {
        let mut msg = ChatMessage {
            body: "[To:101]Alice [rp aid=202 to=1-2]Bob [pname:909] [info][title][piconname:303][/title][qt][qtmeta aid=404 time=1700000000]hi[/qt][task aid=606,707 lt=1700000000 tt=date][To:808]Review[/task][/info]".to_string(),
            ..Default::default()
        };
        msg.refresh_parsed_bbcode();
        assert!(!msg.is_pure_system);
        assert!(!msg.parsed_nodes.is_empty());

        let mut ids = Vec::new();
        collect_account_ids_from_bbnodes(&msg.parsed_nodes, &mut ids);
        assert_eq!(ids, vec![101, 202, 909, 303, 404, 606, 707, 808]);

        let mut sys = ChatMessage {
            body: "[piconname:505][dtext:chatroom_added]".to_string(),
            ..Default::default()
        };
        sys.refresh_parsed_bbcode();
        assert!(sys.is_pure_system);

        let mut sys_pname = ChatMessage {
            body: "[pname:505][dtext:task_added]".to_string(),
            ..Default::default()
        };
        sys_pname.refresh_parsed_bbcode();
        assert!(sys_pname.is_pure_system);
    }

    #[test]
    fn system_open_extension_allowlist_blocks_executables_and_allows_documents() {
        for safe in [
            "report.pdf",
            "slide.PPTX",
            "sheet.xlsx",
            "spec.docx",
            "photo.png",
            "clip.mp4",
            "notes.txt",
            "C:\\temp\\preview\\archive_data.csv",
        ] {
            assert!(is_safe_system_open_extension(safe), "expected safe: {safe}");
        }
        for dangerous in [
            "payload.exe",
            "run.bat",
            "script.cmd",
            "hack.ps1",
            "macro.vbs",
            "evil.js",
            "shortcut.lnk",
            "installer.msi",
            "screen.scr",
            "app.hta",
            "binary.com",
            "shell.sh",
            "file_without_extension",
            "report.pdf.exe",
        ] {
            assert!(
                !is_safe_system_open_extension(dangerous),
                "expected blocked: {dangerous}"
            );
        }
    }

    #[test]
    fn reaction_toggle_optimistic_rollback_and_reconcile_behave_cleanly() {
        let my_id = 42;
        // 1. Add reaction optimistically -> error rolls back cleanly (no stuck phantom reaction)
        let mut list: Vec<ReactionItem> = Vec::new();
        let (add, prev) = apply_optimistic_reaction_toggle(&mut list, "thumbsup", my_id);
        assert!(add);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].count, 1);
        assert!(list[0].reacted_by_me);
        reconcile_reaction_toggle_result(&mut list, add, prev, None, my_id);
        assert!(list.is_empty(), "failed add must roll back to empty");

        // 2. Add reaction -> server returns authoritative reactions
        let (add, prev) = apply_optimistic_reaction_toggle(&mut list, "roger", my_id);
        assert!(add);
        reconcile_reaction_toggle_result(
            &mut list,
            add,
            prev,
            Some(vec![Reaction {
                reaction_type: "roger".to_string(),
                count: 2,
                reacted_by_me: false,
                account_ids: vec![7, my_id],
            }]),
            my_id,
        );
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].count, 2);
        assert!(
            list[0].reacted_by_me,
            "my_id in account_ids must mark reacted_by_me"
        );

        // 3. Remove reaction -> error restores previous count & reacted_by_me
        let (add, prev) = apply_optimistic_reaction_toggle(&mut list, "roger", my_id);
        assert!(!add);
        assert_eq!(list[0].count, 1);
        assert!(!list[0].reacted_by_me);
        reconcile_reaction_toggle_result(&mut list, add, prev, None, my_id);
        assert_eq!(list[0].count, 2);
        assert!(list[0].reacted_by_me);

        // 4. Switching emoji replaces our previous emoji (1 reaction per user per message)
        //    and Ok(vec![]) keeps the optimistic update intact for add == true!
        let (add, prev) = apply_optimistic_reaction_toggle(&mut list, "bow", my_id);
        assert!(add);
        assert_eq!(list.len(), 2);
        let roger = list.iter().find(|r| r.reaction_type == "roger").unwrap();
        let bow = list.iter().find(|r| r.reaction_type == "bow").unwrap();
        assert_eq!(roger.count, 1);
        assert!(!roger.reacted_by_me);
        assert_eq!(bow.count, 1);
        assert!(bow.reacted_by_me);
        reconcile_reaction_toggle_result(&mut list, add, prev, Some(Vec::new()), my_id);
        assert_eq!(list.len(), 2, "Ok(empty) on add == true must keep optimistic state");
        assert!(
            list.iter()
                .find(|r| r.reaction_type == "bow")
                .unwrap()
                .reacted_by_me
        );

        // 5. Remove last reaction -> Ok(vec![]) keeps optimistic removal cleanly
        let mut single = vec![ReactionItem {
            emoji: "👍".to_string(),
            reaction_type: "thumbsup".to_string(),
            count: 1,
            reacted_by_me: true,
            account_ids: vec![my_id],
        }];
        let (add, prev) = apply_optimistic_reaction_toggle(&mut single, "thumbsup", my_id);
        assert!(!add);
        assert!(single.is_empty());
        reconcile_reaction_toggle_result(&mut single, add, prev, Some(Vec::new()), my_id);
        assert!(
            single.is_empty(),
            "Ok(empty) on add == false must keep optimistic removal"
        );
    }

    #[test]
    fn shortcuts_audit_zero_collisions_zoom_guide_and_physical_fallback() {
        let none_modal = ActiveModal::None;

        // 1. ZERO collisions between all default THK Toolkit shortcuts and built-in app shortcuts
        let default_map = ShortcutMap::new();
        for action in ShortcutAction::ALL {
            let combo = default_map.get(action);
            assert!(
                find_builtin_shortcut_conflict(&combo, Language::Vi).is_none(),
                "default THK shortcut {action:?} ({}) must not collide with built-in shortcuts",
                combo.format_canonical()
            );
            assert!(
                match_builtin_shortcut(
                    combo.primary,
                    combo.shift,
                    combo.alt,
                    &combo.key,
                    &none_modal
                )
                .is_none(),
                "default THK shortcut {action:?} must not trigger a built-in app shortcut"
            );
        }

        // 2. Ctrl+Shift+= (Ctrl++), Ctrl+=, Ctrl+NumpadAdd all trigger ZoomIn; Ctrl+-/_ ZoomOut; Ctrl+0 ZoomReset
        assert_eq!(
            match_builtin_shortcut(true, true, false, "=", &none_modal),
            Some(BuiltinShortcutAction::ZoomIn)
        );
        assert_eq!(
            match_builtin_shortcut(true, true, false, "+", &none_modal),
            Some(BuiltinShortcutAction::ZoomIn)
        );
        assert_eq!(
            match_builtin_shortcut(true, false, false, "+", &none_modal),
            Some(BuiltinShortcutAction::ZoomIn)
        );
        assert_eq!(
            match_builtin_shortcut(true, true, false, "_", &none_modal),
            Some(BuiltinShortcutAction::ZoomOut)
        );
        assert_eq!(
            match_builtin_shortcut(true, false, false, "-", &none_modal),
            Some(BuiltinShortcutAction::ZoomOut)
        );
        assert_eq!(
            match_builtin_shortcut(true, false, false, "0", &none_modal),
            Some(BuiltinShortcutAction::ZoomReset)
        );

        // 3. Ctrl+/ and F1 toggle ActiveModal::ShortcutsGuide (and respect blocking modals)
        assert_eq!(
            match_builtin_shortcut(true, false, false, "/", &none_modal),
            Some(BuiltinShortcutAction::ToggleShortcutsGuide)
        );
        assert_eq!(
            match_builtin_shortcut(true, true, false, "?", &none_modal),
            Some(BuiltinShortcutAction::ToggleShortcutsGuide)
        );
        assert_eq!(
            match_builtin_shortcut(false, false, false, "F1", &none_modal),
            Some(BuiltinShortcutAction::ToggleShortcutsGuide)
        );
        assert_eq!(
            match_builtin_shortcut(true, false, false, "/", &ActiveModal::ShortcutsGuide),
            Some(BuiltinShortcutAction::ToggleShortcutsGuide)
        );
        assert_eq!(
            match_builtin_shortcut(false, false, false, "F1", &ActiveModal::ShortcutsGuide),
            Some(BuiltinShortcutAction::ToggleShortcutsGuide)
        );
        assert_eq!(
            match_builtin_shortcut(true, false, false, "/", &ActiveModal::About),
            None
        );

        // 4. Ctrl+Shift+K toggles GlobalSearch (NOT Ctrl+K, which belongs to THK Code); Ctrl+, respects recording
        assert_eq!(
            match_builtin_shortcut(true, true, false, "K", &none_modal),
            Some(BuiltinShortcutAction::ToggleGlobalSearch)
        );
        assert_eq!(
            match_builtin_shortcut(true, false, false, "K", &none_modal),
            None
        );
        assert_eq!(
            default_map.find_match(true, false, false, false, "K"),
            Some(ShortcutAction::Code)
        );
        let mut settings_recording = SettingsModalState::default();
        settings_recording.recording_shortcut = Some("info".to_string());
        assert_eq!(
            match_builtin_shortcut(
                true,
                false,
                false,
                ",",
                &ActiveModal::Settings(settings_recording)
            ),
            None
        );
        assert_eq!(
            match_builtin_shortcut(
                true,
                false,
                false,
                ",",
                &ActiveModal::Settings(SettingsModalState::default())
            ),
            Some(BuiltinShortcutAction::ToggleSettings)
        );
        assert_eq!(
            match_builtin_shortcut(true, true, false, "E", &none_modal),
            Some(BuiltinShortcutAction::ToggleComposerExpanded)
        );

        // 5. iced_key_to_name Physical::Code fallback handles Windows/IME control bytes & Numpad keys
        assert_eq!(
            iced_key_to_name(
                &keyboard::Key::Character("\u{000b}".into()),
                key::Physical::Code(key::Code::KeyK)
            ),
            Some("K".to_string())
        );
        assert_eq!(
            iced_key_to_name(
                &keyboard::Key::Character("\u{001f}".into()),
                key::Physical::Code(key::Code::Slash)
            ),
            Some("/".to_string())
        );
        assert_eq!(
            iced_key_to_name(
                &keyboard::Key::Character("ê".into()),
                key::Physical::Code(key::Code::KeyE)
            ),
            Some("E".to_string())
        );
        assert_eq!(
            iced_key_to_name(
                &keyboard::Key::Unidentified,
                key::Physical::Code(key::Code::NumpadAdd)
            ),
            Some("+".to_string())
        );
        assert_eq!(
            iced_key_to_name(
                &keyboard::Key::Unidentified,
                key::Physical::Code(key::Code::NumpadSubtract)
            ),
            Some("-".to_string())
        );
        assert_eq!(
            iced_key_to_name(
                &keyboard::Key::Unidentified,
                key::Physical::Code(key::Code::NumpadDivide)
            ),
            Some("/".to_string())
        );
        assert_eq!(
            iced_key_to_name(
                &keyboard::Key::Unidentified,
                key::Physical::Code(key::Code::F1)
            ),
            Some("F1".to_string())
        );
        assert_eq!(
            iced_key_to_name(
                &keyboard::Key::Named(key::Named::Control),
                key::Physical::Code(key::Code::ControlLeft)
            ),
            None
        );

        // 6. Built-in conflict detector catches every reserved app shortcut & default override clears cleanly
        for reserved in [
            KeyCombo::new(true, true, false, "K"),
            KeyCombo::new(true, false, false, "/"),
            KeyCombo::new(false, false, false, "F1"),
            KeyCombo::new(true, false, false, ","),
            KeyCombo::new(true, false, false, "R"),
            KeyCombo::new(true, true, false, "E"),
            KeyCombo::new(true, false, false, "+"),
            KeyCombo::new(true, false, false, "-"),
            KeyCombo::new(true, false, false, "0"),
            KeyCombo::new(false, false, true, "Left"),
            KeyCombo::new(false, false, true, "Right"),
        ] {
            assert!(
                find_builtin_shortcut_conflict(&reserved, Language::En).is_some(),
                "expected built-in conflict for {}",
                reserved.format_canonical()
            );
        }
        let mut smap = ShortcutMap::new();
        smap.set_custom(ShortcutAction::Info, KeyCombo::new(true, true, false, "M"));
        assert!(smap.to_legacy_map().contains_key("info"));
        smap.set_custom(ShortcutAction::Info, ShortcutAction::Info.default_combo());
        assert!(
            !smap.to_legacy_map().contains_key("info"),
            "recording default combo must clear custom override"
        );
    }

    #[test]
    fn continuous_mention_typing_and_navigation_preserves_active_query() {
        let members = vec![
            (101u64, "Trần Văn An".to_string(), "tran.an".to_string(), String::new()),
            (102u64, "Trần Thị Bình".to_string(), "tran.binh".to_string(), String::new()),
            (103u64, "Nguyễn Cường".to_string(), "ng.cuong".to_string(), String::new()),
        ];
        let mut content: text_editor::Content = text_editor::Content::new();
        let mut selected_idx: usize = 0;

        // Simulate continuous typing inside composer: "Hi @" -> "Hi @t" -> "Hi @tr" -> "Hi @tra" -> "Hi @tran"
        for ch in ['H', 'i', ' ', '@', 't', 'r', 'a', 'n'] {
            content.perform(text_editor::Action::Edit(text_editor::Edit::Insert(ch)));
        }
        let text_val = content.text();
        let cursor_byte = position_to_byte_offset(&text_val, content.cursor().position);
        let q = mention::detect_mention_trigger(&text_val, cursor_byte)
            .expect("active @tran mention query must stay open during continuous typing");
        assert_eq!(q.query, "tran");

        let candidates = mention::filter_mention_candidates_with_ids(&members, &q.query, &text_val, 999);
        assert_eq!(candidates.len(), 2, "both Trần members should match @tran");

        // Navigate Next -> Next (wrap) -> Prev (wrap) without losing active query or candidates
        selected_idx = (selected_idx + 1) % candidates.len();
        assert_eq!(selected_idx, 1);
        selected_idx = (selected_idx + 1) % candidates.len();
        assert_eq!(selected_idx, 0);
        selected_idx = if selected_idx == 0 {
            candidates.len() - 1
        } else {
            selected_idx - 1
        };
        assert_eq!(selected_idx, 1);

        // Continue typing " b" -> narrows directly to Trần Thị Bình without resetting active query
        for ch in [' ', 'b'] {
            content.perform(text_editor::Action::Edit(text_editor::Edit::Insert(ch)));
        }
        let text_val2 = content.text();
        let cursor_byte2 = position_to_byte_offset(&text_val2, content.cursor().position);
        let q2 = mention::detect_mention_trigger(&text_val2, cursor_byte2)
            .expect("multi-word mention query '@tran b' must remain active");
        assert_eq!(q2.query, "tran b");
        let narrowed =
            mention::filter_mention_candidates_with_ids(&members, &q2.query, &text_val2, 999);
        assert_eq!(narrowed.len(), 1);
        assert_eq!(narrowed[0].account_id, Some(102));
        let clamped_idx = selected_idx.min(narrowed.len().saturating_sub(1));
        assert_eq!(clamped_idx, 0);
    }

    #[test]
    fn room_settings_silent_invite_errors_and_member_seeding_work_cleanly() {
        let mut room_roles = HashMap::new();
        room_roles.insert(10, RoomRole::Admin);
        room_roles.insert(20, RoomRole::Readonly);
        let room = RoomItem {
            room_id: 777,
            room_type: RoomType::Group,
            role: RoomRole::Admin,
            member_ids: vec![10, 20, 30],
            member_roles: room_roles,
            invite_enabled: true,
            invite_url: Some("https://www.chatwork.com/g/existing".to_string()),
            invite_need_acceptance: true,
            ..Default::default()
        };
        let loaded = vec![RoomMember {
            account_id: 40,
            role: RoomRole::Admin,
            ..Default::default()
        }];
        let seeded = seed_room_settings_member_roles(&loaded, &room);
        assert_eq!(seeded.get(&10), Some(&RoomRole::Admin));
        assert_eq!(seeded.get(&20), Some(&RoomRole::Readonly));
        assert_eq!(seeded.get(&30), Some(&RoomRole::Member));
        assert_eq!(seeded.get(&40), Some(&RoomRole::Admin));

        let mut rooms = vec![room.clone()];
        let mut modal = ActiveModal::RoomSettings(RoomSettingsModalState {
            mode: RoomSettingsMode::EditRoom(777),
            active_tab: RoomSettingsTab::General,
            name: "Dev Team".to_string(),
            description_editor: text_editor::Content::new(),
            member_roles: seeded,
            member_search: String::new(),
            invite_enabled: true,
            invite_url: "https://www.chatwork.com/g/existing".to_string(),
            invite_need_acceptance: true,
            confirm_leave_or_delete: false,
            saving: true,
            error: None,
        });

        // 1. Silent prefetch error must NOT set rs.error or wipe invite_url
        apply_invite_link_loaded(
            &mut rooms,
            &mut modal,
            777,
            true,
            Err(ApiError::GatewayError {
                code: "404".to_string(),
                message: "not found".to_string(),
            }),
        );
        if let ActiveModal::RoomSettings(ref rs) = modal {
            assert!(!rs.saving);
            assert!(rs.error.is_none(), "silent prefetch error must not pollute rs.error");
            assert_eq!(rs.invite_url, "https://www.chatwork.com/g/existing");
        } else {
            panic!("expected RoomSettings modal");
        }

        // 2. Silent empty default response must NOT wipe a valid init_load invite URL
        apply_invite_link_loaded(
            &mut rooms,
            &mut modal,
            777,
            true,
            Ok(InviteLinkInfo::default()),
        );
        if let ActiveModal::RoomSettings(ref rs) = modal {
            assert!(rs.invite_enabled);
            assert_eq!(rs.invite_url, "https://www.chatwork.com/g/existing");
        }
        assert!(rooms[0].invite_enabled);

        // 3. Explicit (non-silent) error DOES surface rs.error
        apply_invite_link_loaded(
            &mut rooms,
            &mut modal,
            777,
            false,
            Err(ApiError::GatewayError {
                code: "403".to_string(),
                message: "forbidden".to_string(),
            }),
        );
        if let ActiveModal::RoomSettings(ref rs) = modal {
            assert!(rs.error.as_deref().is_some_and(|e| e.contains("forbidden")));
        }

        // 4. Explicit (non-silent) disable DOES clear invite_enabled, invite_url, and rs.error
        apply_invite_link_loaded(
            &mut rooms,
            &mut modal,
            777,
            false,
            Ok(InviteLinkInfo {
                enabled: false,
                ..Default::default()
            }),
        );
        if let ActiveModal::RoomSettings(ref rs) = modal {
            assert!(!rs.invite_enabled);
            assert!(rs.invite_url.is_empty());
            assert!(rs.error.is_none());
        }
        assert!(!rooms[0].invite_enabled);
        assert!(rooms[0].invite_url.is_none());
    }

    #[test]
    fn room_pin_and_message_bookmark_rollback_cleanly_on_error() {
        // 1. RoomPinToggled: Ok keeps new sticky state; Err restores prev_sticky
        let mut rooms = vec![RoomItem {
            room_id: 501,
            sticky: false,
            ..Default::default()
        }];
        rooms[0].sticky = true;
        let ok = reconcile_room_pin_result(&mut rooms, 501, true, false, Ok(()));
        assert_eq!(ok.unwrap(), "Đã ghim phòng.");
        assert!(rooms[0].sticky);

        rooms[0].sticky = false;
        let err = reconcile_room_pin_result(
            &mut rooms,
            501,
            false,
            true,
            Err("sticky.php failed".to_string()),
        );
        assert!(err.is_err());
        assert!(rooms[0].sticky, "failed unpin must roll back to sticky=true");

        // 2. MessageBookmarkToggled: Ok keeps new state; Err restores message flag & bookmarks list
        let mut messages_by_room: HashMap<u64, Vec<ChatMessage>> = HashMap::new();
        messages_by_room.insert(
            501,
            vec![ChatMessage {
                message_id: "9001".to_string(),
                room_id: 501,
                is_bookmarked: false,
                ..Default::default()
            }],
        );
        let prev_bookmarks = vec![BookmarkItem {
            bookmark_id: "501-8000".to_string(),
            room_id: 501,
            room_name: "Dev".to_string(),
            message_id: "8000".to_string(),
            account_id: 1,
            sender_name: "Alice".to_string(),
            body: "existing".to_string(),
            send_time: 100,
        }];
        let mut bookmarks = prev_bookmarks.clone();

        // Simulate optimistic bookmark add that fails on server
        messages_by_room.get_mut(&501).unwrap()[0].is_bookmarked = true;
        bookmarks.insert(
            0,
            BookmarkItem {
                bookmark_id: "501-9001".to_string(),
                room_id: 501,
                room_name: "Dev".to_string(),
                message_id: "9001".to_string(),
                account_id: 2,
                sender_name: "Bob".to_string(),
                body: "new".to_string(),
                send_time: 200,
            },
        );
        let bm_err = reconcile_message_bookmark_result(
            &mut messages_by_room,
            &mut bookmarks,
            501,
            "9001",
            true,
            false,
            prev_bookmarks.clone(),
            Err("add_bookmark.php failed".to_string()),
        );
        assert!(bm_err.is_err());
        assert!(
            !messages_by_room[&501][0].is_bookmarked,
            "failed bookmark add must roll back message flag"
        );
        assert_eq!(
            bookmarks.len(),
            1,
            "failed bookmark add must restore previous bookmarks list"
        );
        assert_eq!(bookmarks[0].message_id, "8000");

        // Simulate optimistic bookmark add that succeeds
        messages_by_room.get_mut(&501).unwrap()[0].is_bookmarked = true;
        let bm_ok = reconcile_message_bookmark_result(
            &mut messages_by_room,
            &mut bookmarks,
            501,
            "9001",
            true,
            false,
            prev_bookmarks,
            Ok(()),
        );
        assert_eq!(bm_ok.unwrap(), "Đã đánh dấu tin nhắn.");
        assert!(messages_by_room[&501][0].is_bookmarked);
    }

    #[test]
    fn official_reactions_mute_rollback_direct_chat_and_contact_aid_work_cleanly() {
        // 1. Official Chatwork Web QUICK_REACTIONS (6 presets) & ALL_REACTIONS (no invalid flex/cry)
        let quick_keys: Vec<&str> = state::QUICK_REACTIONS.iter().map(|&(k, _, _)| k).collect();
        assert_eq!(
            quick_keys,
            vec!["roger", "bow", "cracker", "dance", "clap", "yes"]
        );
        let all_keys: Vec<&str> = state::ALL_REACTIONS.iter().map(|&(k, _, _)| k).collect();
        assert!(!all_keys.contains(&"flex"), "flex is rejected by Chatwork Web");
        assert!(!all_keys.contains(&"cry"), "cry is rejected by Chatwork Web");
        for required in ["muscle", "tears", "dance", "clap", "moreSmile", "quick"] {
            assert!(
                all_keys.contains(&required),
                "expected official reaction key {required}"
            );
        }
        assert_eq!(reaction_emoji("moreSmile"), "😄");
        assert_eq!(reaction_emoji("muscle"), "💪");
        assert_eq!(reaction_emoji("tears"), "😢");

        // 2. Room mute optimistic toggle + clean rollback on error
        let mut rooms = vec![RoomItem {
            room_id: 909,
            is_muted: false,
            ..Default::default()
        }];
        let mut muted_ids: HashSet<u64> = HashSet::new();
        rooms[0].is_muted = true;
        muted_ids.insert(909);
        let mute_err = reconcile_room_mute_result(
            &mut rooms,
            &mut muted_ids,
            909,
            true,
            false,
            Err("update_mute_setting.php failed".to_string()),
        );
        assert!(mute_err.is_err());
        assert!(!rooms[0].is_muted, "failed mute must roll back room.is_muted");
        assert!(
            !muted_ids.contains(&909),
            "failed mute must roll back config.muted_room_ids"
        );
        rooms[0].is_muted = true;
        let mute_ok = reconcile_room_mute_result(&mut rooms, &mut muted_ids, 909, true, false, Ok(()));
        assert_eq!(mute_ok.unwrap(), "Đã tắt thông báo phòng.");
        assert!(rooms[0].is_muted);
        assert!(muted_ids.contains(&909));

        // 3. Direct chat creation synthesizes RoomType::Direct & links contact.room_id
        let mut app_state = NativeAppState::new(AppConfig::default());
        app_state.contacts.push(ContactItem {
            account_id: 555,
            name: "Trần Minh".to_string(),
            avatar_url: "https://appdata.chatwork.com/avatar/555.png".to_string(),
            ..Default::default()
        });
        ensure_direct_room_entry(&mut app_state, 555, 8888);
        let dm = app_state
            .rooms
            .iter()
            .find(|r| r.room_id == 8888)
            .expect("synthesized direct room");
        assert_eq!(dm.room_type, RoomType::Direct);
        assert_eq!(dm.direct_partner_id, Some(555));
        assert_eq!(dm.name, "Trần Minh");
        assert_eq!(app_state.contacts[0].room_id, Some(8888));

        // 4. Contact approve/reject resolves account_id (not request_id)
        let reqs = vec![ContactRequestItem {
            request_id: 99999,
            account_id: 12345,
            name: "Alice".to_string(),
            ..Default::default()
        }];
        assert_eq!(resolve_contact_request_account_id(&reqs, 99999), 12345);
        assert_eq!(resolve_contact_request_account_id(&reqs, 77777), 77777);
    }

    #[test]
    fn bounded_media_handle_lru_and_inactive_room_cache_trim_work_accurately() {
        // 1. Bounded byte-budgeted LRU for avatar_handles with alias dedup & protected handles
        let mut st = NativeAppState::new(AppConfig::default());
        st.my_profile = Some(UserProfile {
            account_id: 1,
            name: "Me".to_string(),
            avatar_url: "https://cdn.example/me.png".to_string(),
            ..Default::default()
        });
        st.rooms.push(RoomItem {
            room_id: 10,
            icon_url: "https://cdn.example/active_room.png".to_string(),
            ..Default::default()
        });
        st.active_room_id = Some(10);

        let make_rgba = |bytes_len: usize| {
            let pixels = vec![255u8; bytes_len];
            let side = ((bytes_len / 4) as u32).max(1);
            iced::widget::image::Handle::from_rgba(side, 1, pixels)
        };

        // Insert protected handles (1000 bytes each)
        st.insert_media_handle("https://cdn.example/me.png".to_string(), make_rgba(1000));
        st.insert_media_handle(
            "https://cdn.example/active_room.png".to_string(),
            make_rgba(1000),
        );

        // Insert aliased handle shared across 2 keys (must only count 2000 bytes once, evict both together!)
        let shared = make_rgba(2000);
        st.insert_media_handle("old_a".to_string(), shared.clone());
        st.insert_media_handle("old_a_alias".to_string(), shared);

        // Insert newer handles
        st.insert_media_handle("mid_b".to_string(), make_rgba(2000));
        st.insert_media_handle("new_c".to_string(), make_rgba(2000));

        // Trim to 4000 bytes / 4 unique handles: must evict old_a (+ old_a_alias) & mid_b, keeping protected + new_c!
        st.trim_media_handles_to(4000, 4);
        assert!(st.avatar_handles.contains_key("https://cdn.example/me.png"));
        assert!(st
            .avatar_handles
            .contains_key("https://cdn.example/active_room.png"));
        assert!(!st.avatar_handles.contains_key("old_a"));
        assert!(!st.avatar_handles.contains_key("old_a_alias"));
        assert!(!st.avatar_handles.contains_key("mid_b"));
        assert!(st.avatar_handles.contains_key("new_c"));

        // 1b. 2-tier isolation: inserting 25 large "file:*" inline chat images trims inline handles to <= 20
        //     and NEVER evicts a single avatar; trim_inline_media_handles(0, 0) drops inline media while keeping avatars!
        for i in 0..25 {
            st.insert_media_handle(format!("https://cdn.example/av_{i}.png"), make_rgba(4096));
        }
        for i in 0..25 {
            st.insert_media_handle(format!("file:{i}"), make_rgba(200_000));
        }
        // Every single avatar must still be present
        for i in 0..25 {
            assert!(
                st.avatar_handles
                    .contains_key(&format!("https://cdn.example/av_{i}.png")),
                "inline chat images must NEVER evict avatar {i}"
            );
        }
        let inline_count = st
            .avatar_handles
            .keys()
            .filter(|k| k.starts_with("file:"))
            .count();
        assert!(
            inline_count <= 20,
            "inline tier must stay capped at <= 20 unique handles, got {inline_count}"
        );
        st.trim_inline_media_handles(0, 0);
        assert_eq!(
            st.avatar_handles
                .keys()
                .filter(|k| k.starts_with("file:"))
                .count(),
            0,
            "trim_inline_media_handles(0, 0) must drop all inline chat images"
        );
        for i in 0..25 {
            assert!(
                st.avatar_handles
                    .contains_key(&format!("https://cdn.example/av_{i}.png")),
                "trim_inline_media_handles(0, 0) must preserve all avatars"
            );
        }

        // 2. Startup avatar prefetch prioritizes active -> pinned -> mention -> unread -> recent
        //    and returns ALL rooms when limit = usize::MAX
        let mut many_rooms: Vec<RoomItem> = (1..=80)
            .map(|i| RoomItem {
                room_id: i,
                icon_url: format!("https://cdn.example/r{i}.png"),
                last_update_time: i as i64,
                sticky: i == 3,
                unread_num: if i == 5 { 2 } else { 0 },
                mention_num: if i == 4 { 1 } else { 0 },
                ..Default::default()
            })
            .collect();
        many_rooms[0].last_update_time = 1;
        let all_prioritized = select_priority_room_avatars(&many_rooms, Some(1), usize::MAX);
        assert_eq!(all_prioritized.len(), 80);
        assert_eq!(all_prioritized[0].0, "https://cdn.example/r1.png"); // active first
        assert_eq!(all_prioritized[1].0, "https://cdn.example/r3.png"); // pinned second
        assert_eq!(all_prioritized[2].0, "https://cdn.example/r4.png"); // mention third
        assert_eq!(all_prioritized[3].0, "https://cdn.example/r5.png"); // unread fourth

        // 3. trim_inactive_room_caches_state keeps active room full, caps inactive rooms to 6 x 50 msgs,
        //    files_by_room to 4 rooms, and message_translations > 80 to active room only!
        let mut st2 = NativeAppState::new(AppConfig::default());
        st2.active_room_id = Some(100);
        let recent = vec![100, 101, 102, 103, 104, 105, 106, 107, 108];
        for &rid in &recent {
            let msgs: Vec<ChatMessage> = (0..70)
                .map(|j| ChatMessage {
                    message_id: format!("{rid}_{j}"),
                    room_id: rid,
                    ..Default::default()
                })
                .collect();
            st2.messages_by_room.insert(rid, msgs);
            st2.files_by_room.insert(rid, vec![FileItem::default()]);
        }
        for i in 0..90 {
            let key = if i < 5 {
                format!("100_{i}")
            } else {
                format!("999_{i}")
            };
            st2.message_translations.insert(
                key,
                InlineTranslation {
                    source_lang: "ja".to_string(),
                    translated_text: "vi".to_string(),
                    ..Default::default()
                },
            );
        }

        trim_inactive_room_caches_state(&mut st2, &recent);

        // Active room 100 retains all 70 messages
        assert_eq!(st2.messages_by_room[&100].len(), 70);
        // 6 most recent inactive rooms (101..=106) kept, each truncated to latest 50 msgs (20..70)
        assert_eq!(st2.messages_by_room.len(), 7);
        for rid in 101..=106 {
            let msgs = &st2.messages_by_room[&rid];
            assert_eq!(msgs.len(), 50);
            assert_eq!(msgs[0].message_id, format!("{rid}_20"));
            assert_eq!(msgs[49].message_id, format!("{rid}_69"));
        }
        assert!(!st2.messages_by_room.contains_key(&107));
        assert!(!st2.messages_by_room.contains_key(&108));

        // files_by_room keeps only 4 most recent rooms (100..=103)
        assert_eq!(st2.files_by_room.len(), 4);
        assert!(st2.files_by_room.contains_key(&100));
        assert!(st2.files_by_room.contains_key(&103));
        assert!(!st2.files_by_room.contains_key(&104));

        // message_translations > 80 trimmed to only active room 100's 5 entries
        assert_eq!(st2.message_translations.len(), 5);
        assert!(st2.message_translations.contains_key("100_0"));
        assert!(!st2.message_translations.contains_key("999_10"));
    }

    #[test]
    fn responsive_panel_widths_and_room_task_counts_work_accurately() {
        // 1. Responsive layout width clamping across 900px, 1024px, 1280px, 1920px
        for &(win_w, sb_cfg, rp_cfg, show_rp) in &[
            (900.0_f32, 280.0_f32, 300.0_f32, true),
            (900.0, 420.0, 520.0, true),
            (1024.0, 280.0, 300.0, true),
            (1280.0, 280.0, 300.0, true),
            (1920.0, 280.0, 300.0, true),
            (900.0, 320.0, 300.0, false),
        ] {
            let mut cfg = AppConfig::default();
            cfg.sidebar_width = sb_cfg;
            cfg.right_panel_width = rp_cfg;
            cfg.show_right_panel = show_rp;
            let mut st = NativeAppState::new(cfg);
            st.window_size = Size::new(win_w, 720.0);

            let sb = st.effective_sidebar_width();
            let rp = st.effective_right_panel_width();
            let center = st.effective_center_width();
            let splitters = if show_rp { 8.0 } else { 4.0 };

            assert!(
                center >= 400.0,
                "center width must stay >= 400px at win_w={win_w}, got {center} (sb={sb}, rp={rp})"
            );
            assert!(
                (sb + rp + splitters + center - win_w).abs() < 0.01,
                "panel widths must sum cleanly to win_w={win_w}: sb={sb} rp={rp} center={center}"
            );
            assert!(sb >= 185.0 && sb <= 420.0);
            if show_rp {
                assert!(rp >= 210.0 && rp <= 520.0);
            } else {
                assert_eq!(rp, 0.0);
            }
        }

        // 2. RoomTasksRaw count reconciliation + FocusRoomTasks state transition
        let mut cfg = AppConfig::default();
        cfg.show_right_panel = false;
        let mut st = NativeAppState::new(cfg);
        st.my_profile = Some(UserProfile {
            account_id: 77,
            name: "Me".to_string(),
            ..Default::default()
        });
        st.rooms.push(RoomItem {
            room_id: 300,
            room_type: RoomType::Group,
            ..Default::default()
        });
        st.tasks_by_room.insert(
            300,
            vec![
                TaskItem {
                    task_id: 1,
                    room_id: 300,
                    assignee_account_id: 77,
                    assigned_by_account_id: 88,
                    status: TaskStatus::Open,
                    ..Default::default()
                },
                TaskItem {
                    task_id: 2,
                    room_id: 300,
                    assignee_account_id: 99,
                    assigned_by_account_id: 77,
                    status: TaskStatus::Open,
                    ..Default::default()
                },
                TaskItem {
                    task_id: 3,
                    room_id: 300,
                    assignee_account_id: 77,
                    assigned_by_account_id: 88,
                    status: TaskStatus::Done,
                    ..Default::default()
                },
            ],
        );
        recompute_room_task_counts(&mut st, 300);
        assert_eq!(st.rooms[0].task_num, 2);
        assert_eq!(st.rooms[0].mytask_num, 1);
        assert_eq!(st.total_my_tasks_count, 1);

        st.room_info.tasks_section_open = false;
        apply_focus_room_tasks_state(&mut st);
        assert!(st.config.show_right_panel);
        assert!(st.room_info.tasks_section_open);
    }

    #[test]
    fn mark_read_numeric_selection_tiny_image_guard_and_task_preparse_work() {
        // 1. latest_numeric_message_id ignores local/optimistic/zero IDs and selects newest server ID
        let msgs = vec![
            ChatMessage {
                message_id: "100200".to_string(),
                ..Default::default()
            },
            ChatMessage {
                message_id: "0".to_string(),
                ..Default::default()
            },
            ChatMessage {
                message_id: "local-1700000001".to_string(),
                ..Default::default()
            },
            ChatMessage {
                message_id: String::new(),
                ..Default::default()
            },
        ];
        assert_eq!(latest_numeric_message_id(&msgs).as_deref(), Some("100200"));
        let only_local = vec![ChatMessage {
            message_id: "tmp_99".to_string(),
            ..Default::default()
        }];
        assert_eq!(latest_numeric_message_id(&only_local), None);

        // 2. is_tiny_image_handle detects < 160px placeholder thumbnails vs crisp previews
        let tiny = iced::widget::image::Handle::from_rgba(80, 60, vec![0u8; 80 * 60 * 4]);
        let borderline_tiny =
            iced::widget::image::Handle::from_rgba(159, 120, vec![0u8; 159 * 120 * 4]);
        let crisp = iced::widget::image::Handle::from_rgba(160, 90, vec![0u8; 160 * 90 * 4]);
        assert!(is_tiny_image_handle(&tiny));
        assert!(is_tiny_image_handle(&borderline_tiny));
        assert!(!is_tiny_image_handle(&crisp));

        // 3. RoomInfoState pagination default & pre-parsed TaskItem nodes
        let ri = state::RoomInfoState::default();
        assert_eq!(ri.tasks_visible_limit, 20);
        let parsed = bbcode::parse_bbcode("[To:101]Alice\nReview PR");
        assert!(!parsed.is_empty());
    }

    #[test]
    fn notification_preview_resolves_pname_piconname_and_to_without_leaking_tags() {
        let mut st = NativeAppState::new(AppConfig::default());
        st.known_accounts.insert(
            55,
            ContactItem {
                account_id: 55,
                name: "Nguyễn Văn A".to_string(),
                ..Default::default()
            },
        );
        st.known_accounts.insert(
            77,
            ContactItem {
                account_id: 77,
                name: "Trần Thị B".to_string(),
                ..Default::default()
            },
        );

        let p1 = resolve_plain_text_for_notification(
            &st,
            "[pname:55] đã tạo task cho [pname:77]",
            "vi",
        );
        assert_eq!(p1, "Nguyễn Văn A đã tạo task cho Trần Thị B");
        assert!(!p1.contains("pname"));

        let p2 = resolve_plain_text_for_notification(&st, "[piconname:55][dtext:task_added]", "vi");
        assert!(p2.contains("Nguyễn Văn A"), "got: {p2}");
        assert!(!p2.contains("piconname") && !p2.contains("dtext"));

        let p3 = resolve_plain_text_for_notification(
            &st,
            "[picon:55][pname:55] đã tham gia nhóm",
            "vi",
        );
        assert_eq!(p3.matches("Nguyễn Văn A").count(), 1, "got: {p3}");
        assert!(!p3.contains("pname") && !p3.contains("picon"));

        let p4 = resolve_plain_text_for_notification(&st, "[To:55]Kiểm tra giúp mình", "vi");
        assert!(p4.contains("TO Nguyễn Văn A"), "got: {p4}");

        let p5 = resolve_plain_text_for_notification(
            &st,
            "[To:55]Nguyễn Văn A\nKiểm tra giúp mình",
            "vi",
        );
        assert_eq!(
            p5.matches("Nguyễn Văn A").count(),
            1,
            "dedup [To:55]Name must not double name, got: {p5}"
        );

        let p6 = resolve_plain_text_for_notification(&st, "[pname:99999] đã gửi tin", "vi");
        assert!(
            !p6.contains("pname"),
            "unknown pname must never leak raw tag: {p6}"
        );
    }

    #[test]
    fn calendar_month_stepping_wraps_year_boundaries_cleanly() {
        assert_eq!(step_calendar_month(2026, 1, -1), (2025, 12));
        assert_eq!(step_calendar_month(2026, 12, 1), (2027, 1));
        assert_eq!(step_calendar_month(2026, 6, 1), (2026, 7));
        assert_eq!(step_calendar_month(2026, 6, -1), (2026, 5));
        assert_eq!(step_calendar_month(2026, 1, -13), (2024, 12));
        assert_eq!(step_calendar_month(2026, 12, 13), (2028, 1));
    }

    #[test]
    fn ai_result_history_is_capped_at_ten_newest_entries() {
        let mut ai = AiAssistantState::default();
        for id in 1..=14u64 {
            push_ai_result_entry(
                &mut ai,
                AiResultEntry {
                    id,
                    room_id: 100,
                    room_name: "Dev".to_string(),
                    title: format!("Result #{id}"),
                    content: format!("Content {id}"),
                    provider_label: "OpenAI".to_string(),
                    model: "gpt-4o-mini".to_string(),
                    created_at: 1_700_000_000 + id as i64,
                    latency_ms: 120,
                    insertable: true,
                },
            );
        }
        assert_eq!(ai.recent_results.len(), MAX_AI_RECENT_RESULTS);
        assert_eq!(ai.recent_results[0].id, 14);
        assert_eq!(ai.recent_results[9].id, 5);
        assert_eq!(ai.latest_result.as_ref().map(|r| r.id), Some(14));
    }

    #[test]
    fn scheduled_dispatch_transitions_due_ok_failed_and_leaves_future_pending() {
        let now = 1_800_000_000i64;
        let mut queue = vec![
            ScheduledMessage {
                id: "due-ok".to_string(),
                room_id: 1,
                room_name: "General".to_string(),
                body: "Good morning".to_string(),
                scheduled_at: now - 5,
                created_at: now - 100,
                status: ScheduledMessageStatus::Pending,
            },
            ScheduledMessage {
                id: "due-fail".to_string(),
                room_id: 2,
                room_name: "Ops".to_string(),
                body: "Deploy check".to_string(),
                scheduled_at: now,
                created_at: now - 100,
                status: ScheduledMessageStatus::Pending,
            },
            ScheduledMessage {
                id: "future".to_string(),
                room_id: 3,
                room_name: "Team".to_string(),
                body: "Later".to_string(),
                scheduled_at: now + 600,
                created_at: now - 100,
                status: ScheduledMessageStatus::Pending,
            },
            ScheduledMessage {
                id: "missed".to_string(),
                room_id: 4,
                room_name: "Old".to_string(),
                body: "Missed".to_string(),
                scheduled_at: now - 3600,
                created_at: now - 7200,
                status: ScheduledMessageStatus::Missed,
            },
        ];

        let claimed = claim_due_scheduled_messages(&mut queue, now);
        assert_eq!(claimed.len(), 2);
        assert_eq!(claimed[0].id, "due-ok");
        assert_eq!(claimed[1].id, "due-fail");
        assert_eq!(queue[0].status, ScheduledMessageStatus::Sending);
        assert_eq!(queue[1].status, ScheduledMessageStatus::Sending);
        assert_eq!(queue[2].status, ScheduledMessageStatus::Pending);
        assert_eq!(queue[3].status, ScheduledMessageStatus::Missed);

        // Second tick before completion must NOT double-claim Sending items
        let second_claim = claim_due_scheduled_messages(&mut queue, now + 5);
        assert!(second_claim.is_empty());

        // Ok removes item from queue; Err transitions to Failed(reason)
        assert!(apply_scheduled_dispatch_result(&mut queue, "due-ok", Ok(())));
        assert!(apply_scheduled_dispatch_result(
            &mut queue,
            "due-fail",
            Err("network timeout".to_string())
        ));
        assert!(!queue.iter().any(|m| m.id == "due-ok"));
        assert_eq!(
            queue.iter().find(|m| m.id == "due-fail").map(|m| &m.status),
            Some(&ScheduledMessageStatus::Failed("network timeout".to_string()))
        );
        assert_eq!(
            queue.iter().find(|m| m.id == "future").map(|m| &m.status),
            Some(&ScheduledMessageStatus::Pending)
        );
    }

    #[test]
    fn authoritative_my_tasks_count_overrides_stale_room_sum_and_tracks_deltas() {
        let mut st = NativeAppState::new(AppConfig::default());
        st.my_profile = Some(UserProfile {
            account_id: 77,
            name: "Me".to_string(),
            ..Default::default()
        });
        st.rooms.push(RoomItem {
            room_id: 10,
            name: "Stale Room".to_string(),
            mytask_num: 17, // stale server sum
            ..Default::default()
        });
        st.recompute_badge_counts();
        assert_eq!(st.total_my_tasks_count, 17);

        let api_tasks = vec![
            TaskItem {
                task_id: 1,
                room_id: 10,
                assignee_account_id: 77,
                status: TaskStatus::Open,
                ..Default::default()
            },
            TaskItem {
                task_id: 2,
                room_id: 10,
                assignee_account_id: 77,
                status: TaskStatus::Open,
                ..Default::default()
            },
            TaskItem {
                task_id: 3,
                room_id: 10,
                assignee_account_id: 77,
                status: TaskStatus::Done,
                ..Default::default()
            },
            TaskItem {
                task_id: 4,
                room_id: 10,
                assignee_account_id: 99, // teammate's task must not inflate my count
                status: TaskStatus::Open,
                ..Default::default()
            },
        ];

        let auth_count = count_authoritative_open_my_tasks(&api_tasks, 77);
        assert_eq!(auth_count, 2);
        st.authoritative_my_tasks_count = Some(auth_count);
        st.recompute_badge_counts();
        assert_eq!(st.total_my_tasks_count, 2);

        adjust_authoritative_my_tasks_count(&mut st, -1);
        assert_eq!(st.total_my_tasks_count, 1);

        adjust_authoritative_my_tasks_count(&mut st, 2);
        assert_eq!(st.total_my_tasks_count, 3);

        // Saturates cleanly at 0
        adjust_authoritative_my_tasks_count(&mut st, -10);
        assert_eq!(st.total_my_tasks_count, 0);
    }

    #[test]
    fn switching_ai_providers_preserves_custom_model_and_base_url_per_provider() {
        use crate::config::{AiConfig, AiProviderKind};

        let mut ai = AiConfig::default();
        assert_eq!(ai.provider, AiProviderKind::OpenAi);

        // Configure custom OpenAI model & proxy URL
        apply_ai_model_change(&mut ai, "gpt-4.1".to_string());
        apply_ai_base_url_change(&mut ai, "https://proxy.example/v1".to_string());
        assert_eq!(ai.effective_model(), "gpt-4.1");
        assert_eq!(ai.effective_base_url(), "https://proxy.example/v1");

        // Switch to Gemini -> defaults apply, OpenAI values remain stored per-provider
        ai.select_provider(AiProviderKind::Gemini);
        assert_eq!(ai.provider, AiProviderKind::Gemini);
        assert_eq!(ai.effective_model(), AiProviderKind::Gemini.default_model());
        assert_eq!(
            ai.effective_base_url(),
            AiProviderKind::Gemini.default_base_url()
        );

        // Configure custom Gemini model & URL
        apply_ai_model_change(&mut ai, "gemini-2.5-pro".to_string());
        apply_ai_base_url_change(&mut ai, "https://gemini-proxy.example/v1beta".to_string());

        // Switch back to OpenAI -> custom OpenAI model & base URL are restored intact!
        ai.select_provider(AiProviderKind::OpenAi);
        assert_eq!(ai.model, "gpt-4.1");
        assert_eq!(ai.base_url, "https://proxy.example/v1");
        assert_eq!(ai.effective_model(), "gpt-4.1");
        assert_eq!(ai.effective_base_url(), "https://proxy.example/v1");

        // Switch back to Gemini -> custom Gemini model & base URL are restored intact!
        ai.select_provider(AiProviderKind::Gemini);
        assert_eq!(ai.effective_model(), "gemini-2.5-pro");
        assert_eq!(
            ai.effective_base_url(),
            "https://gemini-proxy.example/v1beta"
        );

        // Clearing overrides removes per-provider map entries and falls back to provider defaults
        apply_ai_model_change(&mut ai, "   ".to_string());
        apply_ai_base_url_change(&mut ai, "".to_string());
        assert!(!ai.provider_models.contains_key("gemini"));
        assert!(!ai.provider_base_urls.contains_key("gemini"));
        assert_eq!(ai.effective_model(), AiProviderKind::Gemini.default_model());

        // Clamping matches AiConfig::clamp_values() (0.0..=1.5 and 5..=80)
        ai.temperature = 2.0;
        ai.max_context_messages = 100;
        ai.clamp_values();
        assert!((ai.temperature - 1.5).abs() < f32::EPSILON);
        assert_eq!(ai.max_context_messages, 80);
    }

    #[test]
    fn ai_cli_and_mcp_settings_transitions_persist_per_provider() {
        use crate::config::{AiConfig, AiProviderKind};

        let mut ai = AiConfig::default();

        // Configure AgyCli custom binary & extra args
        ai.select_provider(AiProviderKind::AgyCli);
        apply_ai_cli_command_change(&mut ai, "C:\\tools\\agy.exe".to_string());
        apply_ai_cli_extra_args_change(&mut ai, "--model-tier fast".to_string());
        assert_eq!(ai.effective_cli_command(), "C:\\tools\\agy.exe");
        assert_eq!(ai.effective_cli_extra_args(), "--model-tier fast");

        // Switch to CodexCli -> defaults apply, AgyCli custom values stay preserved
        ai.select_provider(AiProviderKind::CodexCli);
        assert_eq!(ai.effective_cli_command(), "codex");
        assert_eq!(ai.effective_cli_extra_args(), "");
        apply_ai_cli_extra_args_change(&mut ai, "--effort low".to_string());

        // Switch back to AgyCli -> AgyCli binary & args restored intact
        ai.select_provider(AiProviderKind::AgyCli);
        assert_eq!(ai.effective_cli_command(), "C:\\tools\\agy.exe");
        assert_eq!(ai.effective_cli_extra_args(), "--model-tier fast");

        // Clearing command override removes map entry and falls back to provider default ("agy")
        apply_ai_cli_command_change(&mut ai, "   ".to_string());
        assert!(!ai.provider_cli_commands.contains_key("agy-cli"));
        assert_eq!(ai.effective_cli_command(), "agy");

        // Switch to CodexCli -> "--effort low" still intact
        ai.select_provider(AiProviderKind::CodexCli);
        assert_eq!(ai.effective_cli_extra_args(), "--effort low");

        // MCP tool discovery auto-selects first tool only when empty, and explicit select overrides
        ai.select_provider(AiProviderKind::McpHttp);
        let tools = vec![
            McpToolEntry {
                name: "ask_ai".to_string(),
                description: "Ask assistant".to_string(),
                suggested_prompt_arg: "query".to_string(),
            },
            McpToolEntry {
                name: "summarize".to_string(),
                description: "Summarize text".to_string(),
                suggested_prompt_arg: "text".to_string(),
            },
        ];
        assert!(auto_select_first_mcp_tool_if_empty(&mut ai, &tools));
        assert_eq!(ai.mcp_tool_name, "ask_ai");
        assert_eq!(ai.effective_mcp_prompt_arg(), "query");

        // Second discovery must NOT overwrite already-selected tool
        assert!(!auto_select_first_mcp_tool_if_empty(&mut ai, &tools));
        assert_eq!(ai.mcp_tool_name, "ask_ai");

        // Explicit user tool selection updates both name and prompt_arg
        apply_ai_mcp_select_tool(&mut ai, "summarize".to_string(), "text".to_string());
        assert_eq!(ai.mcp_tool_name, "summarize");
        assert_eq!(ai.effective_mcp_prompt_arg(), "text");
    }

    #[test]
    fn mcp_server_snapshot_and_port_parsing_work_cleanly() {
        assert_eq!(parse_valid_mcp_port("3847"), Some(3847));
        assert_eq!(parse_valid_mcp_port(" 8080 "), Some(8080));
        assert_eq!(parse_valid_mcp_port("80"), None);
        assert_eq!(parse_valid_mcp_port("1023"), None);
        assert_eq!(parse_valid_mcp_port("abc"), None);
        assert_eq!(parse_valid_mcp_port("70000"), None);

        let mut st = NativeAppState::new(AppConfig::default());
        st.my_profile = Some(UserProfile {
            account_id: 42,
            name: "Alice".to_string(),
            ..Default::default()
        });
        st.known_accounts.insert(
            77,
            ContactItem {
                account_id: 77,
                name: "Bob".to_string(),
                ..Default::default()
            },
        );
        st.rooms.push(RoomItem {
            room_id: 1001,
            name: "Dev Team".to_string(),
            room_type: RoomType::Group,
            sticky: true,
            unread_num: 3,
            mention_num: 1,
            task_num: 2,
            role: RoomRole::Member,
            ..Default::default()
        });
        st.active_room_id = Some(1001);
        st.messages_by_room.insert(
            1001,
            vec![ChatMessage {
                message_id: "501".to_string(),
                room_id: 1001,
                account_id: 77,
                sender_name: "Bob".to_string(),
                body: "[pname:77] pinged [To:42]Alice".to_string(),
                send_time: 1_700_000_123,
                ..Default::default()
            }],
        );
        let bookmarks = vec![BookmarkItem {
            bookmark_id: "1001-501".to_string(),
            room_id: 1001,
            room_name: "Dev Team".to_string(),
            message_id: "501".to_string(),
            account_id: 77,
            sender_name: "Bob".to_string(),
            body: "[pname:77] bookmarked".to_string(),
            send_time: 1_700_000_123,
        }];
        let snap = build_mcp_workspace_snapshot(&st, &[], &bookmarks);
        assert_eq!(snap.my_account_id, 42);
        assert_eq!(snap.my_name, "Alice");
        assert_eq!(snap.active_room_id, Some(1001));
        assert_eq!(snap.rooms.len(), 1);
        assert_eq!(snap.rooms[0].room_type, "group");
        assert!(snap.rooms[0].pinned);
        assert!(!snap.rooms[0].readonly);
        let room_msgs = snap.messages_by_room.get(&1001).expect("room msgs");
        assert_eq!(room_msgs.len(), 1);
        assert!(room_msgs[0].body_plain.contains("Bob"));
        assert!(!room_msgs[0].body_plain.contains("[pname:"));
        assert_eq!(snap.bookmarks.len(), 1);
        assert!(snap.bookmarks[0].body_plain.contains("Bob"));
        assert_eq!(snap.accounts_names.get(&42).map(String::as_str), Some("Alice"));
        assert_eq!(snap.accounts_names.get(&77).map(String::as_str), Some("Bob"));
    }

    #[test]
    fn gemini_web_settings_auth_user_temp_chats_and_cookie_parse_work_cleanly() {
        use crate::config::{AiConfig, AiProviderKind};

        assert_eq!(sanitize_gemini_web_auth_user(""), "");
        assert_eq!(sanitize_gemini_web_auth_user("  0  "), "0");
        assert_eq!(sanitize_gemini_web_auth_user("/u/1"), "1");
        assert_eq!(sanitize_gemini_web_auth_user("12345"), "12");
        assert_eq!(sanitize_gemini_web_auth_user("abc"), "");

        let mut ai = AiConfig::default();
        assert!(ai.gemini_web_temporary_chats);
        ai.select_provider(AiProviderKind::GeminiWeb);
        assert_eq!(ai.effective_model(), "gemini-3.6-flash");
        ai.gemini_web_auth_user = sanitize_gemini_web_auth_user(" 1 ");
        ai.gemini_web_temporary_chats = false;
        assert_eq!(ai.gemini_web_auth_user, "1");
        assert!(!ai.gemini_web_temporary_chats);

        // Empty or invalid cookie text returns a clean error without panicking
        assert!(api_ai::parse_gemini_web_cookie_input("   ").is_err());
        assert!(api_ai::parse_gemini_web_cookie_input("not-a-valid-cookie").is_err());

        // Valid raw Cookie header parses cleanly with SAPISID & PSID flags
        let parsed = api_ai::parse_gemini_web_cookie_input(
            "Cookie: SAPISID=abc123/xyz; __Secure-1PSID=psid_val",
        )
        .expect("valid cookie header must parse");
        assert_eq!(parsed.cookie_count, 2);
        assert!(parsed.has_sapisid);
        assert!(parsed.has_psid);
        assert!(!parsed.to_storage_json().is_empty());

        // Dynamic model fetching support matrix
        assert!(provider_supports_model_fetch(AiProviderKind::GeminiWeb));
        assert!(provider_supports_model_fetch(AiProviderKind::AgyCli));
        assert!(provider_supports_model_fetch(AiProviderKind::OpenAi));
        assert!(provider_supports_model_fetch(AiProviderKind::Cloudflare));
        assert!(!provider_supports_model_fetch(AiProviderKind::CodexCli));
        assert!(!provider_supports_model_fetch(AiProviderKind::McpHttp));
    }

    #[test]
    fn optimistic_send_inserts_replaces_dedups_and_rolls_back_with_draft_restore() {
        let mut st = NativeAppState::new(AppConfig::default());
        st.active_room_id = Some(500);

        // 1. Insert optimistic pending message
        let pending_id = "pending-500-1".to_string();
        insert_optimistic_message(
            &mut st.messages_by_room,
            500,
            ChatMessage {
                message_id: pending_id.clone(),
                room_id: 500,
                account_id: 42,
                body: "Hello realtime!".to_string(),
                send_time: 1_800_000_010,
                ..Default::default()
            },
        );
        assert_eq!(st.messages_by_room[&500].len(), 1);
        assert_eq!(st.messages_by_room[&500][0].message_id, pending_id);

        // 2. Replace pending message with real server `new_message_id`
        reconcile_optimistic_send_ok(
            &mut st.messages_by_room,
            500,
            Some(&pending_id),
            Some(ChatMessage {
                message_id: "2185999".to_string(),
                room_id: 500,
                account_id: 42,
                body: "Hello realtime!".to_string(),
                send_time: 1_800_000_010,
                ..Default::default()
            }),
        );
        assert_eq!(st.messages_by_room[&500].len(), 1);
        assert_eq!(st.messages_by_room[&500][0].message_id, "2185999");

        // 3. Dedup when Pusher/sync already delivered the real message BEFORE HTTP `send_chat` finished
        let pending2 = "pending-500-2".to_string();
        insert_optimistic_message(
            &mut st.messages_by_room,
            500,
            ChatMessage {
                message_id: pending2.clone(),
                room_id: 500,
                account_id: 42,
                body: "Second msg".to_string(),
                send_time: 1_800_000_020,
                ..Default::default()
            },
        );
        st.messages_by_room.get_mut(&500).unwrap().push(ChatMessage {
            message_id: "2186000".to_string(),
            room_id: 500,
            account_id: 42,
            body: "Second msg".to_string(),
            send_time: 1_800_000_020,
            ..Default::default()
        });
        reconcile_optimistic_send_ok(
            &mut st.messages_by_room,
            500,
            Some(&pending2),
            Some(ChatMessage {
                message_id: "2186000".to_string(),
                room_id: 500,
                account_id: 42,
                body: "Second msg".to_string(),
                send_time: 1_800_000_020,
                ..Default::default()
            }),
        );
        assert_eq!(st.messages_by_room[&500].len(), 2);
        assert!(!st.messages_by_room[&500]
            .iter()
            .any(|m| m.message_id == pending2));
        assert!(st.messages_by_room[&500]
            .iter()
            .any(|m| m.message_id == "2186000"));

        // 4. Error rolls back pending message and restores text to empty active composer
        let pending3 = "pending-500-3".to_string();
        insert_optimistic_message(
            &mut st.messages_by_room,
            500,
            ChatMessage {
                message_id: pending3.clone(),
                room_id: 500,
                account_id: 42,
                body: "Failed draft".to_string(),
                send_time: 1_800_000_030,
                ..Default::default()
            },
        );
        st.composer.content = text_editor::Content::new();
        let restored =
            reconcile_optimistic_send_err(&mut st, 500, Some(&pending3), "Failed draft");
        assert!(restored);
        assert_eq!(st.composer.content.text(), "Failed draft");
        assert!(!st.messages_by_room[&500]
            .iter()
            .any(|m| m.message_id == pending3));

        // 5. Synthesized empty `message_id` from `send_chat` never clobbers pending or inserts a ghost duplicate
        let pending4 = "pending-500-4".to_string();
        insert_optimistic_message(
            &mut st.messages_by_room,
            500,
            ChatMessage {
                message_id: pending4.clone(),
                room_id: 500,
                account_id: 42,
                body: "No id returned".to_string(),
                send_time: 1_800_000_040,
                ..Default::default()
            },
        );
        let count_before_empty = st.messages_by_room[&500].len();
        reconcile_optimistic_send_ok(
            &mut st.messages_by_room,
            500,
            Some(&pending4),
            Some(ChatMessage {
                message_id: String::new(),
                room_id: 500,
                account_id: 42,
                body: "No id returned".to_string(),
                send_time: 1_800_000_040,
                ..Default::default()
            }),
        );
        assert_eq!(st.messages_by_room[&500].len(), count_before_empty);
        assert!(st.messages_by_room[&500]
            .iter()
            .any(|m| m.message_id == pending4));
        assert!(!st.messages_by_room[&500]
            .iter()
            .any(|m| m.message_id.is_empty()));

        // 6. Cache persistence filter excludes optimistic and empty IDs
        assert!(is_persistable_message_id("2185999"));
        assert!(!is_persistable_message_id(""));
        assert!(!is_persistable_message_id("   "));
        assert!(!is_persistable_message_id(&pending4));
    }

    #[test]
    fn theme_presets_export_slug_and_folder_menu_toggle_work_cleanly() {
        let mut cfg = AppConfig::default();

        // Legacy ThemeMode maps to canonical active_theme_id
        apply_legacy_theme_mode(&mut cfg, ThemeMode::Dark);
        assert_eq!(cfg.active_theme_id, domain_themes::CHATWORK_DARK_ID);
        apply_legacy_theme_mode(&mut cfg, ThemeMode::Light);
        assert_eq!(cfg.active_theme_id, domain_themes::CHATWORK_LIGHT_ID);
        apply_legacy_theme_mode(&mut cfg, ThemeMode::System);
        assert_eq!(cfg.active_theme_id, domain_themes::SYSTEM_THEME_ID);

        // Selecting built-in curated themes syncs active_theme_id & theme_mode
        let name = apply_select_theme_preset(&mut cfg, "tokyo-night", false, &[]);
        assert_eq!(name, "Tokyo Night");
        assert_eq!(cfg.active_theme_id, "tokyo-night");
        assert_eq!(cfg.theme_mode, ThemeMode::Dark);

        let light_name = apply_select_theme_preset(&mut cfg, "github-light", true, &[]);
        assert_eq!(light_name, "GitHub Clean");
        assert_eq!(cfg.active_theme_id, "github-light");
        assert_eq!(cfg.theme_mode, ThemeMode::Light);

        let sys_name =
            apply_select_theme_preset(&mut cfg, domain_themes::SYSTEM_THEME_ID, false, &[]);
        assert_eq!(sys_name, "Tự động theo hệ thống");
        assert_eq!(cfg.active_theme_id, domain_themes::SYSTEM_THEME_ID);
        assert_eq!(cfg.theme_mode, ThemeMode::System);

        // Windows-safe export slug never contains ':' from "plugin:" prefix
        let export_slug = build_theme_export_slug("plugin:my-neon");
        assert_eq!(export_slug, "my-neon-custom");
        assert!(!export_slug.contains(':'));

        // Folder dropdown toggle opens, toggles closed on second click, switches cleanly
        let mut open_id: Option<String> = None;
        toggle_folder_menu_state(&mut open_id, Some("cat-1".to_string()));
        assert_eq!(open_id.as_deref(), Some("cat-1"));
        toggle_folder_menu_state(&mut open_id, Some("cat-1".to_string()));
        assert_eq!(open_id, None);
        toggle_folder_menu_state(&mut open_id, Some("cat-2".to_string()));
        assert_eq!(open_id.as_deref(), Some("cat-2"));
        toggle_folder_menu_state(&mut open_id, None);
        assert_eq!(open_id, None);
    }

    #[test]
    fn plugin_template_vars_slash_dispatch_and_menu_toggles_work_cleanly() {
        let mut st = NativeAppState::new(AppConfig::default());
        st.my_profile = Some(UserProfile {
            account_id: 42,
            name: "Alice".to_string(),
            ..Default::default()
        });
        st.rooms.push(RoomItem {
            room_id: 9001,
            name: "DevOps".to_string(),
            ..Default::default()
        });
        st.active_room_id = Some(9001);
        st.composer.content = text_editor::Content::with_text("/standup");
        let msg = ChatMessage {
            message_id: "777".to_string(),
            room_id: 9001,
            account_id: 42,
            sender_name: "Alice".to_string(),
            body: "Deploy done".to_string(),
            ..Default::default()
        };
        let vars = build_plugin_template_vars_from_state(&st, Some(9001), Some(&msg));
        assert_eq!(vars.room_id, 9001);
        assert_eq!(vars.room_name, "DevOps");
        assert_eq!(vars.user_name, "Alice");
        assert_eq!(vars.draft, "/standup");
        assert_eq!(vars.message_id, "777");
        assert_eq!(vars.sender_name, "Alice");
        assert_eq!(vars.message_body, "Deploy done");
        assert_eq!(vars.message_url, "https://www.chatwork.com/#!rid9001-777");
        assert_eq!(vars.date.len(), 10);
        assert_eq!(vars.time.len(), 5);

        // Built-in native module slash command matches cleanly when enabled, ignored when disabled
        let builtins = crate::plugins::ModuleRegistry::with_builtin_modules().list_manifests();
        let mut disabled = HashSet::new();
        let matched = domain_plugins::find_matching_slash_command("/standup", &builtins, &disabled);
        assert!(matched.is_some());
        let (p, a) = matched.unwrap();
        assert_eq!(p.id, crate::plugins::sample_module::MODULE_ID);
        assert_eq!(a.id, crate::plugins::sample_module::ACTION_INSERT_STANDUP);

        disabled.insert(p.id.clone());
        assert!(
            domain_plugins::find_matching_slash_command("/standup", &builtins, &disabled).is_none()
        );

        // Message plugin menu toggle
        let mut msg_menu: Option<String> = None;
        toggle_message_plugin_menu_state(&mut msg_menu, Some("777".to_string()));
        assert_eq!(msg_menu.as_deref(), Some("777"));
        toggle_message_plugin_menu_state(&mut msg_menu, Some("777".to_string()));
        assert_eq!(msg_menu, None);
    }

    #[test]
    fn active_room_focus_guard_respects_os_foreground_and_hidden_state() {
        // Active room + focused + OS foreground matches -> suppress duplicate toast
        assert!(evaluate_room_active_and_focused(
            Some(100),
            100,
            true,
            false,
            Some(true)
        ));
        // Even if winit `window_focused` stayed true, if OS foreground is another app -> MUST notify (false)!
        assert!(!evaluate_room_active_and_focused(
            Some(100),
            100,
            true,
            false,
            Some(false)
        ));
        // Background room never suppressed
        assert!(!evaluate_room_active_and_focused(
            Some(100),
            200,
            true,
            false,
            Some(true)
        ));
        // Hidden to tray never suppressed
        assert!(!evaluate_room_active_and_focused(
            Some(100),
            100,
            true,
            true,
            Some(true)
        ));
        // Non-Windows / pre-HWND falls back cleanly to winit focus
        assert!(evaluate_room_active_and_focused(
            Some(100),
            100,
            true,
            false,
            None
        ));
        assert!(!evaluate_room_active_and_focused(
            Some(100),
            100,
            false,
            false,
            None
        ));
    }

    #[test]
    fn reaction_scroll_hover_guard_backfill_case_insensitive_and_edit_preserve_work() {
        // 1. BUG U1: Stationary TimelineScrolled (e.g. reaction picker / pill bar height change)
        //    preserves `hovered_message_id` and does not arm scroll-hover suppression; real scroll clears it.
        let mut st = NativeAppState::new(AppConfig::default());
        st.hovered_message_id = Some("9001".to_string());
        let t0 = Instant::now();

        // First layout event after room open records baseline without clearing hover
        assert!(!apply_timeline_scroll_hover_guard(&mut st, 0.0, t0));
        assert_eq!(st.last_timeline_scroll_y, Some(0.0));
        assert!(st.last_timeline_scroll_at.is_none());
        assert_eq!(st.hovered_message_id.as_deref(), Some("9001"));

        // Stationary content_bounds reflow (0.0 -> 0.5 within 1.0px tolerance) keeps hover intact
        assert!(!apply_timeline_scroll_hover_guard(&mut st, 0.5, t0));
        assert!(st.last_timeline_scroll_at.is_none());
        assert_eq!(st.hovered_message_id.as_deref(), Some("9001"));

        // Genuine scroll (> 1.0px delta) clears hover and records scroll timestamp
        assert!(apply_timeline_scroll_hover_guard(&mut st, 48.0, t0));
        assert_eq!(st.last_timeline_scroll_y, Some(48.0));
        assert_eq!(st.last_timeline_scroll_at, Some(t0));
        assert_eq!(st.hovered_message_id, None);

        // Room-switch reset restores baseline behavior
        st.last_timeline_scroll_y = None;
        st.last_timeline_scroll_at = None;
        st.hovered_message_id = Some("9002".to_string());
        assert!(!apply_timeline_scroll_hover_guard(&mut st, 120.0, t0));
        assert_eq!(st.hovered_message_id.as_deref(), Some("9002"));

        // 2. BUG S2: `api_message_to_ui_from_state` backfills `reacted_by_me` and filters `count == 0`
        st.my_profile = Some(UserProfile {
            account_id: 100001,
            name: "Tester".to_string(),
            ..Default::default()
        });
        let raw_msg = Message {
            message_id: "55501".to_string(),
            room_id: 700,
            account_id: 200002,
            body: "Ship it".to_string(),
            send_time: 1_700_000_000,
            update_time: 0,
            reactions: vec![
                Reaction {
                    reaction_type: "roger".to_string(),
                    count: 2,
                    account_ids: vec![200002, 100001],
                    reacted_by_me: false,
                },
                Reaction {
                    reaction_type: "bow".to_string(),
                    count: 1,
                    account_ids: vec![200002],
                    reacted_by_me: false,
                },
                Reaction {
                    reaction_type: "clap".to_string(),
                    count: 0,
                    account_ids: vec![],
                    reacted_by_me: false,
                },
            ],
            is_deleted: false,
            is_bookmarked: false,
        };
        let ui_msg = api_message_to_ui_from_state(&st, &HashMap::new(), raw_msg);
        assert_eq!(ui_msg.reactions.len(), 2, "count == 0 reactions must be filtered out");
        let roger = ui_msg
            .reactions
            .iter()
            .find(|r| r.reaction_type == "roger")
            .unwrap();
        assert!(
            roger.reacted_by_me,
            "my_id present in account_ids must backfill reacted_by_me = true"
        );
        let bow = ui_msg
            .reactions
            .iter()
            .find(|r| r.reaction_type == "bow")
            .unwrap();
        assert!(!bow.reacted_by_me);

        // 3. BUG S3: Case-insensitive optimistic toggle & pending-ID guard
        let mut reactions = vec![ReactionItem {
            reaction_type: "moresmile".to_string(),
            emoji: reaction_emoji("moreSmile"),
            count: 2,
            reacted_by_me: true,
            account_ids: vec![200002, 100001],
        }];
        let (add, _prev) = apply_optimistic_reaction_toggle(&mut reactions, "moreSmile", 100001);
        assert!(
            !add,
            "clicking 'moreSmile' when 'moresmile' is already active must unset instead of duplicating"
        );
        assert_eq!(reactions.len(), 1);
        assert_eq!(reactions[0].count, 1);
        assert!(!reactions[0].reacted_by_me);

        let (add2, _prev2) = apply_optimistic_reaction_toggle(&mut reactions, "ROGER", 100001);
        assert!(add2);
        let (add3, _prev3) = apply_optimistic_reaction_toggle(&mut reactions, "roger", 100001);
        assert!(!add3, "case-insensitive toggle must remove 'ROGER' via 'roger'");

        assert!(can_toggle_reaction_for_message_id("2185999"));
        assert!(!can_toggle_reaction_for_message_id("pending-700-1"));
        assert!(!can_toggle_reaction_for_message_id(""));
        assert!(!can_toggle_reaction_for_message_id("   "));

        // 4. BUG S3: Edit reconciliation preserves existing reactions when edit_chat omits reactions
        let mut by_room: HashMap<u64, Vec<ChatMessage>> = HashMap::new();
        by_room.insert(700, vec![ui_msg.clone()]);
        let mut edited = ui_msg.clone();
        edited.body = "Ship it (edited)".to_string();
        edited.is_edited = true;
        edited.reactions.clear();
        reconcile_optimistic_send_ok(&mut by_room, 700, None, Some(edited));
        assert_eq!(by_room[&700][0].body, "Ship it (edited)");
        assert_eq!(
            by_room[&700][0].reactions.len(),
            2,
            "editing a message must preserve existing reactions when server response omits them"
        );
    }

    #[test]
    fn animated_emoticon_pipeline_tick_gate_and_member_action_modal_work_cleanly() {
        let mut st = NativeAppState::new(AppConfig::default());
        assert_eq!(st.header_search_input_id, iced::widget::Id::new("thk_header_search_input"));
        assert_eq!(st.global_search_input_id, iced::widget::Id::new("thk_global_search_input"));

        // 1. Animation tick gate: idle = false; spinners / loaded animated emoticons = true
        assert!(!should_run_animation_tick_state(&st));
        st.sync_status = SyncStatus::Connecting;
        assert!(should_run_animation_tick_state(&st));
        st.sync_status = SyncStatus::Connected;
        st.loading_room_messages = true;
        assert!(should_run_animation_tick_state(&st));
        st.loading_room_messages = false;
        st.active_modal = ActiveModal::GlobalSearch(GlobalSearchModalState {
            loading: true,
            ..Default::default()
        });
        assert!(should_run_animation_tick_state(&st));
        st.active_modal = ActiveModal::MemberAction(MemberActionModalState {
            account_id: 200002,
            loading_profile: true,
            ..Default::default()
        });
        assert!(should_run_animation_tick_state(&st));
        st.active_modal = ActiveModal::None;
        assert!(!should_run_animation_tick_state(&st));

        // 2. Animated frame lookup by reaction key & emoticon code + smooth spin radians
        let h0 = iced::widget::image::Handle::from_rgba(1, 1, vec![255, 0, 0, 255]);
        let h1 = iced::widget::image::Handle::from_rgba(1, 1, vec![0, 255, 0, 255]);
        st.animated_emoticons.insert(
            "emo_roger.gif".to_string(),
            AnimatedMedia {
                frames: vec![
                    crate::storage::media_cache::AnimatedFrame {
                        handle: h0.clone(),
                        delay_ms: 100,
                    },
                    crate::storage::media_cache::AnimatedFrame {
                        handle: h1.clone(),
                        delay_ms: 100,
                    },
                ],
                width: 1,
                height: 1,
                total_duration_ms: 200,
            },
        );
        assert!(should_run_animation_tick_state(&st));
        st.animation_elapsed_ms = 20;
        assert_eq!(
            st.animated_icon_frame_for_reaction("roger").unwrap().id(),
            h0.id()
        );
        assert_eq!(
            st.animated_icon_frame_for_code("(roger)").unwrap().id(),
            h0.id()
        );
        st.animation_elapsed_ms = 120;
        assert_eq!(
            st.animated_icon_frame_for_reaction("ROGER").unwrap().id(),
            h1.id()
        );
        st.animation_elapsed_ms = 600;
        assert!((st.animation_spin_radians().0 - std::f32::consts::PI).abs() < 1e-4);

        // 3. Collect emoticon & reaction filenames from nested BBCode + reactions
        let mut msg = ChatMessage {
            message_id: "100".to_string(),
            room_id: 50,
            body: "Hi :) [qt][qtmeta aid=200002 time=1]Thanks (bow)[/qt]".to_string(),
            reactions: vec![ReactionItem {
                reaction_type: "moreSmile".to_string(),
                emoji: "😄".to_string(),
                count: 1,
                reacted_by_me: false,
                account_ids: vec![200002],
            }],
            ..Default::default()
        };
        msg.refresh_parsed_bbcode();
        let files = collect_emoticon_filenames_from_messages(&[msg]);
        assert!(files.contains(&"emo_smile.gif"));
        assert!(files.contains(&"emo_bow.gif"));
        assert!(files.contains(&"emo_more_smile.gif"));

        // 4. MemberActionModalState hydration from known_accounts, rooms, and loaded profile
        st.my_profile = Some(UserProfile {
            account_id: 100001,
            name: "Me".to_string(),
            ..Default::default()
        });
        st.rooms.push(RoomItem {
            room_id: 900,
            room_type: RoomType::My,
            ..Default::default()
        });
        st.rooms.push(RoomItem {
            room_id: 901,
            room_type: RoomType::Direct,
            direct_partner_id: Some(200002),
            ..Default::default()
        });
        st.room_members.insert(
            777,
            vec![RoomMember {
                account_id: 200002,
                name: "Bob".to_string(),
                role: RoomRole::Admin,
                ..Default::default()
            }],
        );
        let self_modal =
            build_member_action_modal_state(&st, &HashMap::new(), 100001, Some(777), false);
        assert_eq!(self_modal.direct_room_id, Some(900));

        let mut peer_modal =
            build_member_action_modal_state(&st, &HashMap::new(), 200002, Some(777), true);
        assert_eq!(peer_modal.name, "Bob");
        assert_eq!(peer_modal.role, Some(RoomRole::Admin));
        assert_eq!(peer_modal.direct_room_id, Some(901));
        assert!(peer_modal.loading_profile);

        let full_acc = Account {
            account_id: 200002,
            name: "Bob Nguyen".to_string(),
            chatwork_id: "bob_dev".to_string(),
            organization_name: "THK".to_string(),
            department: "Engineering".to_string(),
            title: "Lead".to_string(),
            introduction: "Rust builder".to_string(),
            mail: "bob@example.com".to_string(),
            url: "https://example.com".to_string(),
            avatar_image_url: "/avatar/bob.jpg".to_string(),
            room_id: Some(901),
            ..Default::default()
        };
        apply_loaded_account_to_member_modal(
            &mut peer_modal,
            &full_acc,
            "https://appdata.chatwork.com/avatar/bob.jpg",
        );
        assert!(!peer_modal.loading_profile);
        assert_eq!(peer_modal.name, "Bob Nguyen");
        assert_eq!(peer_modal.chatwork_id, "bob_dev");
        assert_eq!(peer_modal.title, "Lead");
        assert_eq!(peer_modal.introduction, "Rust builder");
        assert_eq!(peer_modal.mail, "bob@example.com");
        assert_eq!(peer_modal.url, "https://example.com");
        assert_eq!(
            peer_modal.avatar_url,
            "https://appdata.chatwork.com/avatar/bob.jpg"
        );
    }

    #[test]
    fn broken_jump_link_guard_preserves_active_room_and_ai_history_deletion_works() {
        // 1. Room accessibility & pre-redirect jump link validation
        let mut st = NativeAppState::new(AppConfig::default());
        st.rooms.push(RoomItem {
            room_id: 100,
            name: "Active Room".to_string(),
            ..Default::default()
        });
        st.active_room_id = Some(100);

        // Unknown room_id or room_id == 0 must be rejected without touching active_room_id
        assert!(!is_room_accessible_for_navigation(&st.rooms, 0));
        assert!(!is_room_accessible_for_navigation(&st.rooms, 423665366));
        assert!(is_room_accessible_for_navigation(&st.rooms, 100));
        assert_eq!(st.active_room_id, Some(100));

        // Valid room but missing target_message_id in `load_chat_around` response -> rejected, stays in room 100
        let sample_msg = Message {
            message_id: "1111".to_string(),
            room_id: 100,
            account_id: 100001,
            body: "Hello".to_string(),
            send_time: 1_700_000_000,
            update_time: 0,
            reactions: Vec::new(),
            is_deleted: false,
            is_bookmarked: false,
        };
        assert!(validate_jump_link_payload(
            &st.rooms,
            423665366,
            "2185653120070463488",
            std::slice::from_ref(&sample_msg)
        )
        .is_err());
        assert!(validate_jump_link_payload(
            &st.rooms,
            100,
            "2185653120070463488",
            std::slice::from_ref(&sample_msg)
        )
        .is_err());
        assert_eq!(st.active_room_id, Some(100));

        // Valid room + target_message_id present -> passes validation and merges chronologically
        assert!(validate_jump_link_payload(
            &st.rooms,
            100,
            "1111",
            std::slice::from_ref(&sample_msg)
        )
        .is_ok());
        merge_validated_jump_messages(
            &mut st.messages_by_room,
            100,
            vec![
                ChatMessage {
                    message_id: "1112".to_string(),
                    room_id: 100,
                    send_time: 1_700_000_010,
                    ..Default::default()
                },
                ChatMessage {
                    message_id: "1111".to_string(),
                    room_id: 100,
                    send_time: 1_700_000_000,
                    ..Default::default()
                },
            ],
        );
        assert_eq!(st.messages_by_room[&100].len(), 2);
        assert_eq!(st.messages_by_room[&100][0].message_id, "1111");
        assert_eq!(st.messages_by_room[&100][1].message_id, "1112");

        // 2. AI result history single-entry deletion & full clear
        let e1 = AiResultEntry {
            id: 1,
            room_id: 100,
            room_name: "Active Room".to_string(),
            title: "Tóm tắt".to_string(),
            content: "Summary 1".to_string(),
            provider_label: "Gemini".to_string(),
            model: "gemini-2.5-flash".to_string(),
            created_at: 1_700_000_000,
            latency_ms: 120,
            insertable: false,
        };
        let e2 = AiResultEntry {
            id: 2,
            room_id: 100,
            room_name: "Active Room".to_string(),
            title: "Soạn phản hồi".to_string(),
            content: "Draft 2".to_string(),
            provider_label: "Gemini".to_string(),
            model: "gemini-2.5-flash".to_string(),
            created_at: 1_700_000_300,
            latency_ms: 150,
            insertable: true,
        };
        st.ai.recent_results = vec![e2.clone(), e1.clone()];
        st.ai.latest_result = Some(e2.clone());
        st.room_info.ai_show_recent = true;

        // Deleting non-latest entry preserves latest_result & keeps drawer open
        assert!(delete_ai_recent_result_state(&mut st, 1));
        assert_eq!(st.ai.recent_results.len(), 1);
        assert_eq!(st.ai.latest_result.as_ref().map(|r| r.id), Some(2));
        assert!(st.room_info.ai_show_recent);

        // Deleting last entry clears matching latest_result and closes recent drawer
        assert!(delete_ai_recent_result_state(&mut st, 2));
        assert!(st.ai.recent_results.is_empty());
        assert!(st.ai.latest_result.is_none());
        assert!(!st.room_info.ai_show_recent);

        // Clearing all history empties recent_results, latest_result, error, and ai_show_recent
        st.ai.recent_results = vec![e2.clone(), e1];
        st.ai.latest_result = Some(e2);
        st.ai.error = Some("stale err".to_string());
        st.room_info.ai_show_recent = true;
        clear_ai_recent_results_state(&mut st);
        assert!(st.ai.recent_results.is_empty());
        assert!(st.ai.latest_result.is_none());
        assert!(st.ai.error.is_none());
        assert!(!st.room_info.ai_show_recent);
    }

    #[test]
    fn macos_cmd_q_builtin_shortcut_quits_from_any_modal_without_hijacking_windows() {
        let settings_open = ActiveModal::Settings(SettingsModalState::default());
        let mut recording_state = SettingsModalState::default();
        recording_state.recording_shortcut = Some("info".to_string());
        let settings_recording = ActiveModal::Settings(recording_state);

        // macOS: Cmd+Q matches QuitApp across workspace, Settings, and About modals
        assert_eq!(
            match_builtin_shortcut_for_os(true, false, false, "Q", &ActiveModal::None, true),
            Some(BuiltinShortcutAction::QuitApp)
        );
        assert_eq!(
            match_builtin_shortcut_for_os(true, false, false, "Q", &settings_open, true),
            Some(BuiltinShortcutAction::QuitApp)
        );
        assert_eq!(
            match_builtin_shortcut_for_os(true, false, false, "Q", &ActiveModal::About, true),
            Some(BuiltinShortcutAction::QuitApp)
        );
        // Respects active shortcut recording & modifier specificity
        assert_eq!(
            match_builtin_shortcut_for_os(true, false, false, "Q", &settings_recording, true),
            None
        );
        assert_eq!(
            match_builtin_shortcut_for_os(true, true, false, "Q", &ActiveModal::None, true),
            None
        );
        // Non-macOS (Windows/Linux): Ctrl+Q is never hijacked
        assert_eq!(
            match_builtin_shortcut_for_os(true, false, false, "Q", &ActiveModal::None, false),
            None
        );
        assert_eq!(
            match_builtin_shortcut_for_os(true, false, false, "Q", &settings_open, false),
            None
        );
    }

    #[test]
    fn quick_toggle_theme_preserves_chatwork_web_100_ui_mode_pair() {
        let mut cfg = AppConfig::default();

        // Chatwork Web 100% Light <-> Chatwork Web Dark 100% toggle preserves Web UI mode
        cfg.active_theme_id = "chatwork-web-100".to_string();
        cfg.theme_mode = ThemeMode::Light;
        apply_quick_toggle_theme(&mut cfg, false);
        assert_eq!(cfg.active_theme_id, "chatwork-web-dark-100");
        assert_eq!(cfg.theme_mode, ThemeMode::Dark);

        apply_quick_toggle_theme(&mut cfg, true);
        assert_eq!(cfg.active_theme_id, "chatwork-web-100");
        assert_eq!(cfg.theme_mode, ThemeMode::Light);

        // Non-Web-UI themes keep classic Chatwork Light <-> Chatwork Dark toggle behavior
        cfg.active_theme_id = "tokyo-night".to_string();
        cfg.theme_mode = ThemeMode::Dark;
        apply_quick_toggle_theme(&mut cfg, true);
        assert_eq!(cfg.active_theme_id, domain_themes::CHATWORK_LIGHT_ID);
        assert_eq!(cfg.theme_mode, ThemeMode::Light);

        apply_quick_toggle_theme(&mut cfg, false);
        assert_eq!(cfg.active_theme_id, domain_themes::CHATWORK_DARK_ID);
        assert_eq!(cfg.theme_mode, ThemeMode::Dark);
    }

    #[test]
    fn my_profile_form_state_sync_field_edits_privacy_and_tick_gate_work_cleanly() {
        let mut form = MyProfileFormState::default();
        let profile = UserProfile {
            account_id: 100001,
            name: "Seed Name".to_string(),
            chatwork_id: "seed_cwid".to_string(),
            organization_name: "Seed Org".to_string(),
            department: "Dev".to_string(),
            title: "Engineer".to_string(),
            avatar_url: String::new(),
        };
        form.seed_from_user(&profile);
        assert_eq!(form.name, "Seed Name");
        assert_eq!(form.chatwork_id, "seed_cwid");
        assert_eq!(form.cwid_original, "seed_cwid");

        let detail = api_profile::MyProfileDetail {
            account: Account {
                account_id: 100001,
                name: "Alice".to_string(),
                chatwork_id: "alice_cw".to_string(),
                organization_name: "THK".to_string(),
                department: "Platform".to_string(),
                title: "Lead".to_string(),
                address: "Tokyo".to_string(),
                url: "https://example.com".to_string(),
                introduction: "Hello Chatwork".to_string(),
                mail: "alice@example.com".to_string(),
                tel_organization: "03-0000-0000".to_string(),
                tel_extension: "101".to_string(),
                tel_mobile: "090-0000-0000".to_string(),
                facebook: "alice.fb".to_string(),
                twitter: "alice_tw".to_string(),
                skype: "alice.sk".to_string(),
                cover_image_url: "cover_123.jpg".to_string(),
                ..Default::default()
            },
            allow_search: true,
            privacy: api_profile::ProfilePrivacySettings {
                mail: api_profile::ProfilePrivacyScope::Contact,
                avatar: api_profile::ProfilePrivacyScope::Public,
                ..Default::default()
            },
            uneditable_items: vec!["orgname".to_string(), "Department".to_string()],
        };
        form.apply_detail(&detail);
        assert!(form.loaded);
        assert!(!form.loading);
        assert!(form.allow_search);
        assert!(form.is_editable("name"));
        assert!(!form.is_editable("orgname"));
        assert!(!form.is_editable("department"));
        assert_eq!(form.privacy.mail, api_profile::ProfilePrivacyScope::Contact);

        // Editing Chatwork ID clears prior availability check result
        form.cwid_available = Some(true);
        apply_profile_field_change(&mut form, ProfileField::ChatworkId, "alice_new".to_string());
        assert_eq!(form.chatwork_id, "alice_new");
        assert_eq!(form.cwid_available, None);

        // Updating privacy field & converting to UpdateMyProfileRequest
        apply_profile_privacy_change(
            &mut form,
            ProfilePrivacyField::Introduction,
            api_profile::ProfilePrivacyScope::Contact,
        );
        let req = form.to_update_request("Updated bio".to_string());
        assert_eq!(req.name, "Alice");
        assert_eq!(req.chatwork_id, "alice_new");
        assert_eq!(req.introduction, "Updated bio");
        assert!(req.allow_search);
        assert_eq!(
            req.privacy.introduction,
            api_profile::ProfilePrivacyScope::Contact
        );
        assert!(api_profile::validate_profile_request(&req).is_ok());

        // Animation tick gate activates while profile form is loading/saving
        let mut st = NativeAppState::new(AppConfig::default());
        let mut settings = SettingsModalState::default();
        settings.profile_form.saving = true;
        st.active_modal = ActiveModal::Settings(settings);
        assert!(should_run_animation_tick_state(&st));
    }

    #[test]
    fn collapsing_left_sidebar_widens_center_pane_across_all_themes() {
        let mut cfg = AppConfig::default();
        cfg.sidebar_width = 280.0;
        cfg.right_panel_width = 300.0;
        cfg.show_right_panel = true;
        let mut st = NativeAppState::new(cfg);
        st.window_size = Size::new(1280.0, 820.0);

        let before_sb = st.effective_sidebar_width();
        let before_center = st.effective_center_width();
        assert!(!st.web_sidebar_collapsed);
        assert!((before_sb - 280.0).abs() < 0.01);

        toggle_left_sidebar_collapsed(&mut st);
        assert!(st.web_sidebar_collapsed);
        assert!((st.effective_sidebar_width() - 0.0).abs() < 0.01);
        assert!(
            (st.effective_center_width() - (before_center + before_sb + 4.0)).abs() < 0.01,
            "collapsing left sidebar must widen center pane by sidebar_width + 4px splitter"
        );

        toggle_left_sidebar_collapsed(&mut st);
        assert!(!st.web_sidebar_collapsed);
        assert!((st.effective_sidebar_width() - before_sb).abs() < 0.01);
        assert!((st.effective_center_width() - before_center).abs() < 0.01);
    }
}
