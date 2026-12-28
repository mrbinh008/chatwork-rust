//! Shared UI State & Message Contract for THK-Chat Native UI (Iced 0.14).
//!
//! Owned by `@app-shell`. Consumed by `@ui-core` (`src/ui/{login_view,header,sidebar,timeline,message_card,composer,room_info}.rs`)
//! and `@ui-modals` (`src/ui/modals/*.rs`).

#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use chrono::Datelike;
use iced::widget::{image, scrollable, text_editor, Id};
use iced::{Event, Size, window};

use crate::app::{ATTENDANCE_ROOM_KEYWORD, HostEvent};
use crate::config::{
    AiProviderKind, AiResponseLanguage, AppConfig, AppIconVariant, AppLanguage, ThemeMode,
    ToolbarButtonKind,
};
use crate::domain::bbcode::{self, BbNode};
use crate::domain::folders::{CategoryRecord, FolderNode, FolderPreferences, ImportPreview};
use crate::domain::i18n::Language;
use crate::domain::mention::{ActiveMentionQuery, MentionCandidate};
use crate::domain::plugins::LoadedPlugin;
use crate::domain::scheduled::{
    format_local_date_time, ScheduledMessage, ScheduledMessageStatus,
};
use crate::domain::themes::{LoadedThemePlugin, SYSTEM_THEME_ID};

// ============================================================================
// Authentication & Realtime Sync Status
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthState {
    CheckingSession,
    LoggedOut { error: Option<String> },
    LoggingIn { host: String },
    Authenticated,
    SessionExpired { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncStatus {
    Disconnected,
    Connecting,
    Connected,
    Reconnecting { attempt: u32 },
    Error(String),
}

// ============================================================================
// Chatwork UI View-Models
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UserProfile {
    pub account_id: u64,
    pub name: String,
    pub chatwork_id: String,
    pub organization_name: String,
    pub department: String,
    pub title: String,
    pub avatar_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RoomType {
    My,
    Direct,
    #[default]
    Group,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RoomRole {
    Admin,
    #[default]
    Member,
    Readonly,
}

impl RoomRole {
    pub const ALL: &'static [Self] = &[Self::Admin, Self::Member, Self::Readonly];

    pub fn label(self) -> &'static str {
        match self {
            Self::Admin => "Admin",
            Self::Member => "Member",
            Self::Readonly => "Read-only",
        }
    }

    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Member => "member",
            Self::Readonly => "readonly",
        }
    }
}

impl std::fmt::Display for RoomRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.label())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RoomItem {
    pub room_id: u64,
    pub name: String,
    pub room_type: RoomType,
    pub role: RoomRole,
    pub sticky: bool,
    pub unread_num: u32,
    pub mention_num: u32,
    pub mytask_num: u32,
    pub message_num: u32,
    pub file_num: u32,
    pub task_num: u32,
    pub icon_url: String,
    pub description: String,
    pub last_update_time: i64,
    pub last_message_preview: String,
    pub is_muted: bool,
    pub server_index: usize,
    pub member_ids: Vec<u64>,
    pub member_roles: HashMap<u64, RoomRole>,
    pub direct_partner_id: Option<u64>,
    pub invite_url: Option<String>,
    pub invite_enabled: bool,
    pub invite_need_acceptance: bool,
}

impl RoomItem {
    pub fn is_readonly(&self) -> bool {
        self.role == RoomRole::Readonly
    }

    pub fn is_attendance_room(&self) -> bool {
        self.name
            .to_ascii_lowercase()
            .contains(&ATTENDANCE_ROOM_KEYWORD.to_ascii_lowercase())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RoomMember {
    pub account_id: u64,
    pub name: String,
    pub chatwork_id: String,
    pub organization_name: String,
    pub department: String,
    pub avatar_url: String,
    pub role: RoomRole,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReactionItem {
    /// Chatwork reaction key (e.g., `"roger"`, `"yes"`, `"bow"`, `"cracker"`, `"heart"`, `"smile"`)
    pub reaction_type: String,
    /// Rendered emoji / glyph
    pub emoji: String,
    pub count: u32,
    pub reacted_by_me: bool,
    pub account_ids: Vec<u64>,
}

/// Official 6 quick reactions shown on the hover action bar (1:1 parity with Chatwork Web)
pub const QUICK_REACTIONS: &[(&str, &str, &str)] = &[
    ("roger", "🫡", "Roger"),
    ("bow", "🙇", "Bow"),
    ("cracker", "🎉", "Cracker"),
    ("dance", "💃", "Dance"),
    ("clap", "👏", "Clap"),
    ("yes", "👍", "Yes"),
];

/// Extended official reaction catalog shown when pressing `+` on the hover action bar.
/// Every key is verified against Chatwork Web's official `all_reaction_types` catalog.
pub const ALL_REACTIONS: &[(&str, &str, &str)] = &[
    ("roger", "🫡", "Roger"),
    ("bow", "🙇", "Bow"),
    ("cracker", "🎉", "Cracker"),
    ("dance", "💃", "Dance"),
    ("clap", "👏", "Clap"),
    ("yes", "👍", "Yes"),
    ("heart", "❤️", "Heart"),
    ("smile", "😊", "Smile"),
    ("moreSmile", "😄", "More Smile"),
    ("muscle", "💪", "Muscle"),
    ("lightbulb", "💡", "Idea"),
    ("think", "🤔", "Think"),
    ("please", "🙏", "Please"),
    ("sweat", "😅", "Sweat"),
    ("tears", "😢", "Tears"),
    ("gogo", "🔥", "GoGo"),
    ("coffee", "☕", "Coffee"),
    ("beer", "🍺", "Beer"),
    ("handshake", "🤝", "Handshake"),
    ("star", "⭐", "Star"),
    ("cake", "🎂", "Cake"),
    ("love", "😍", "Love"),
    ("surprise", "😮", "Surprise"),
    ("nod", "😌", "Nod"),
    ("blush", "☺️", "Blush"),
    ("quick", "⚡", "Quick"),
];

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChatMessage {
    pub message_id: String,
    pub room_id: u64,
    pub account_id: u64,
    pub sender_name: String,
    pub sender_avatar_url: String,
    pub body: String,
    pub send_time: i64,
    pub update_time: i64,
    pub is_deleted: bool,
    pub is_bookmarked: bool,
    pub is_edited: bool,
    pub mentions_me: bool,
    pub reactions: Vec<ReactionItem>,
    pub file_attachments: Vec<FileItem>,
    /// Pre-parsed BBCode AST computed once on message creation/load/edit (ZERO parsing during `view()`).
    pub parsed_nodes: Vec<BbNode>,
    /// True when the message is a pure Chatwork system notice (e.g. `[dtext:chatroom_added]`).
    pub is_pure_system: bool,
}

impl ChatMessage {
    /// Re-parse `self.body` into `self.parsed_nodes` and recompute `self.is_pure_system`.
    /// Call once whenever a message is constructed, loaded, or edited so `view()` never runs BBCode regexes.
    pub fn refresh_parsed_bbcode(&mut self) {
        if self.is_deleted {
            self.parsed_nodes = vec![BbNode::Deleted];
            self.is_pure_system = false;
            return;
        }
        let nodes = bbcode::parse_bbcode(&self.body);
        let has_system = nodes.iter().any(|n| matches!(n, BbNode::SystemText { .. }));
        let pure_system = has_system
            && self.file_attachments.is_empty()
            && nodes.iter().all(|n| match n {
                BbNode::SystemText { .. }
                | BbNode::Picon { .. }
                | BbNode::Pname { .. }
                | BbNode::LineBreak => true,
                BbNode::Text(t) => t.trim().is_empty() || t.chars().count() <= 8,
                _ => false,
            });
        self.parsed_nodes = nodes;
        self.is_pure_system = pure_system;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TaskStatus {
    #[default]
    Open,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TaskLimitType {
    #[default]
    None,
    Date,
    Time,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TaskGroupMember {
    pub task_id: u64,
    pub account_id: u64,
    pub name: String,
    pub avatar_url: String,
    pub status: TaskStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TaskItem {
    pub task_id: u64,
    pub room_id: u64,
    pub room_name: String,
    pub assigned_by_account_id: u64,
    pub assigned_by_name: String,
    pub assignee_account_id: u64,
    pub assignee_name: String,
    pub assignee_avatar_url: String,
    pub message_id: String,
    pub body: String,
    /// Pre-parsed BBCode AST for `body` (populated once on creation so `room_info::view` does zero per-frame regex parsing).
    pub parsed_nodes: Vec<BbNode>,
    pub limit_time: Option<i64>,
    pub limit_type: TaskLimitType,
    pub status: TaskStatus,
    pub group_key: String,
    pub group_assignments: Vec<TaskGroupMember>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FileCategory {
    #[default]
    All,
    Images,
    Documents,
    Videos,
    Other,
}

impl FileCategory {
    pub const ALL: &'static [Self] = &[
        Self::All,
        Self::Images,
        Self::Documents,
        Self::Videos,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Tất cả",
            Self::Images => "Ảnh",
            Self::Documents => "Tài liệu",
            Self::Videos => "Video",
            Self::Other => "Khác",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileItem {
    pub file_id: u64,
    pub room_id: u64,
    pub message_id: String,
    pub filename: String,
    pub filesize: u64,
    pub upload_time: i64,
    pub account_id: u64,
    pub uploader_name: String,
    pub category: FileCategory,
    pub mime_type: String,
    pub thumbnail_url: Option<String>,
    pub download_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BookmarkItem {
    pub bookmark_id: String,
    pub room_id: u64,
    pub room_name: String,
    pub message_id: String,
    pub account_id: u64,
    pub sender_name: String,
    pub body: String,
    pub send_time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContactItem {
    pub account_id: u64,
    pub room_id: Option<u64>,
    pub name: String,
    pub chatwork_id: String,
    pub organization_name: String,
    pub department: String,
    pub avatar_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContactRequestItem {
    pub request_id: u64,
    pub account_id: u64,
    pub name: String,
    pub chatwork_id: String,
    pub organization_name: String,
    pub avatar_url: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchHit {
    pub room_id: u64,
    pub room_name: String,
    pub message_id: String,
    pub account_id: u64,
    pub sender_name: String,
    pub snippet: String,
    pub send_time: i64,
}

// ============================================================================
// Sidebar, Composer, Room Info, Translation & Toast Sub-States
// ============================================================================

/// Top-level 2-tab sidebar switcher: Group (`Nhóm`) vs User (`Người dùng`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarTab {
    #[default]
    Group,
    User,
}

/// Top-level 3-tab sidebar switcher for the dedicated 100% Chatwork Web UI (`src/ui/web_classic/`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WebSidebarMode {
    #[default]
    Chat,
    Mentions,
    Bookmark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RoomFilter {
    #[default]
    All,
    Unread,
    Mention,
    Pinned,
    Direct,
    Group,
    MyChat,
}

impl RoomFilter {
    pub const ALL: &'static [Self] = &[
        Self::All,
        Self::Unread,
        Self::Mention,
        Self::Pinned,
        Self::Direct,
        Self::Group,
        Self::MyChat,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAttachment {
    pub path: PathBuf,
    pub filename: String,
    pub size_bytes: u64,
    pub is_image: bool,
}

#[derive(Debug)]
pub struct ComposerState {
    pub content: text_editor::Content,
    pub drafts_by_room: HashMap<u64, String>,
    /// When editing an existing message: `(room_id, message_id)`
    pub editing_message: Option<(u64, String)>,
    pub pending_attachments: Vec<PendingAttachment>,
    pub sending: bool,
    pub editor_height: f32,
    /// When true, the composer expands to ~75% of the center workspace so long messages can be viewed & edited comfortably.
    pub expanded: bool,
    pub show_emoji_picker: bool,
    pub emoji_picker_recents: Vec<String>,
    pub show_to_picker: bool,
    pub mention_query: Option<ActiveMentionQuery>,
    pub mention_candidates: Vec<MentionCandidate>,
    pub mention_selected_index: usize,
    pub editor_id: Id,
}

impl Default for ComposerState {
    fn default() -> Self {
        Self {
            content: text_editor::Content::new(),
            drafts_by_room: HashMap::new(),
            editing_message: None,
            pending_attachments: Vec::new(),
            sending: false,
            editor_height: 96.0,
            expanded: false,
            show_emoji_picker: false,
            emoji_picker_recents: Vec::new(),
            show_to_picker: false,
            mention_query: None,
            mention_candidates: Vec::new(),
            mention_selected_index: 0,
            editor_id: Id::new("thk_composer_editor"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RoomTaskFilter {
    #[default]
    Open,
    Mine,
    AssignedByMe,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AiDraftTone {
    #[default]
    Professional,
    Friendly,
    Concise,
    JapaneseKeigo,
    English,
}

impl AiDraftTone {
    pub const ALL: &'static [Self] = &[
        Self::Professional,
        Self::Friendly,
        Self::Concise,
        Self::JapaneseKeigo,
        Self::English,
    ];

    pub fn label(self, lang: Language) -> &'static str {
        match (self, lang) {
            (Self::Professional, Language::Vi) => "Chuyên nghiệp",
            (Self::Professional, Language::En) => "Professional",
            (Self::Professional, Language::Ja) => "ビジネス",
            (Self::Friendly, Language::Vi) => "Thân thiện",
            (Self::Friendly, Language::En) => "Friendly",
            (Self::Friendly, Language::Ja) => "親しみやすく",
            (Self::Concise, Language::Vi) => "Ngắn gọn",
            (Self::Concise, Language::En) => "Concise",
            (Self::Concise, Language::Ja) => "簡潔",
            (Self::JapaneseKeigo, Language::Vi) => "Tiếng Nhật (Keigo)",
            (Self::JapaneseKeigo, Language::En) => "Japanese (Keigo)",
            (Self::JapaneseKeigo, Language::Ja) => "日本語（敬語）",
            (Self::English, Language::Vi) => "Tiếng Anh",
            (Self::English, Language::En) => "English",
            (Self::English, Language::Ja) => "英語",
        }
    }

    pub fn prompt_hint(self) -> &'static str {
        match self {
            Self::Professional => "Clear, polite, professional workplace tone.",
            Self::Friendly => "Warm, collaborative, friendly teammate tone.",
            Self::Concise => "Brief, structured, straight to the point.",
            Self::JapaneseKeigo => {
                "Write in natural, polite Japanese business Keigo (敬語・です/ます)."
            }
            Self::English => "Write in natural, clear professional English.",
        }
    }
}

impl fmt::Display for AiDraftTone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label(Language::Vi))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiResultEntry {
    pub id: u64,
    pub room_id: u64,
    pub room_name: String,
    pub title: String,
    pub content: String,
    pub provider_label: String,
    pub model: String,
    pub created_at: i64,
    pub latency_ms: u64,
    pub insertable: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AiAssistantState {
    pub loading: bool,
    pub active_label: String,
    pub latest_result: Option<AiResultEntry>,
    pub recent_results: Vec<AiResultEntry>,
    pub error: Option<String>,
    pub api_keys: HashMap<String, String>,
}

#[derive(Debug)]
pub struct RoomInfoState {
    pub description_expanded: bool,
    pub editing_description: bool,
    pub description_editor: text_editor::Content,
    pub saving_description: bool,
    pub task_filter: RoomTaskFilter,
    pub tasks_loading: bool,
    pub tasks_visible_limit: usize,
    pub expanded_task_group_ids: HashSet<u64>,
    pub ai_section_open: bool,
    pub ai_draft_prompt: String,
    pub ai_draft_tone: AiDraftTone,
    pub ai_show_draft_box: bool,
    pub ai_show_recent: bool,
    pub member_search: String,
    pub tasks_section_open: bool,
    pub files_section_open: bool,
    pub members_section_open: bool,
}

impl Default for RoomInfoState {
    fn default() -> Self {
        Self {
            description_expanded: false,
            editing_description: false,
            description_editor: text_editor::Content::new(),
            saving_description: false,
            task_filter: RoomTaskFilter::Open,
            tasks_loading: false,
            tasks_visible_limit: 20,
            expanded_task_group_ids: HashSet::new(),
            ai_section_open: true,
            ai_draft_prompt: String::new(),
            ai_draft_tone: AiDraftTone::default(),
            ai_show_draft_box: false,
            ai_show_recent: false,
            member_search: String::new(),
            tasks_section_open: true,
            files_section_open: true,
            members_section_open: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderErrorDetail {
    pub provider: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InlineTranslation {
    pub source_lang: String,
    pub translated_text: String,
    pub loading: bool,
    pub error: Option<String>,
    pub provider_errors: Vec<ProviderErrorDetail>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FullPageTranslateState {
    pub active: bool,
    pub hide_original: bool,
    pub in_progress: usize,
    pub translated_count: usize,
    pub skipped_vi_count: usize,
    pub error_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TranslatePopoverState {
    pub source_text: String,
    pub source_lang: Option<String>,
    pub translated_text: Option<String>,
    pub loading: bool,
    pub provider_errors: Vec<ProviderErrorDetail>,
    pub target_room_id: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastItem {
    pub id: u64,
    pub message: String,
    pub kind: ToastKind,
}

// ============================================================================
// Modal States (`ActiveModal`)
// ============================================================================

#[derive(Debug, Clone, Default)]
pub struct GlobalSearchModalState {
    pub chatwork_ai: Option<ChatworkAiSearch>,
    pub query: String,
    pub room_filter_id: Option<u64>,
    pub sender_filter_id: Option<u64>,
    pub loading: bool,
    pub results: Vec<SearchHit>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ChatworkAiSearch {
    pub question: String,
    pub status: ChatworkAiStatus,
}

#[derive(Debug, Clone)]
pub enum ChatworkAiStatus {
    Idle,
    Loading {
        request_id: iced::widget::Id,
        _task: iced::task::Handle,
    },
    Ready(crate::api::ai_search::Answer),
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub struct XlsxSheetData {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
pub enum FilePreviewContent {
    Loading,
    Image {
        handle: image::Handle,
        width: u32,
        height: u32,
        zoom: f32,
        rotation_deg: u16,
    },
    Text {
        text: String,
        line_count: usize,
        truncated: bool,
    },
    Docx {
        paragraphs: Vec<String>,
    },
    Pptx {
        slides: Vec<(usize, String)>,
        current_slide: usize,
    },
    Xlsx {
        sheets: Vec<XlsxSheetData>,
        active_sheet: usize,
    },
    ExternalOnly {
        kind_label: String,
        note: String,
    },
    Error(String),
}

#[derive(Debug, Clone, Default)]
pub struct FileManagerState {
    pub room_id: u64,
    pub room_name: String,
    pub category: FileCategory,
    pub search_query: String,
    pub uploader_filter: Option<u64>,
    pub month_filter: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub files: Vec<FileItem>,
    pub previewing_file: Option<FileItem>,
    pub preview_content: Option<FilePreviewContent>,
    pub downloading_file_id: Option<u64>,
    pub download_progress: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderEditorMode {
    CreateSubfolder { parent_id: String },
    EditFolder { folder_id: String },
    Reparent { folder_id: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FolderRoomPickerFilter {
    #[default]
    All,
    Groups,
    People,
    MyChat,
}

impl FolderRoomPickerFilter {
    pub const ALL: &'static [Self] = &[Self::All, Self::Groups, Self::People, Self::MyChat];
}

#[derive(Debug, Clone)]
pub struct FolderEditorState {
    pub mode: FolderEditorMode,
    pub name: String,
    /// `""` means root level
    pub parent_id: String,
    /// 1-based sibling display position (clamped during save)
    pub position: usize,
    pub selected_room_ids: HashSet<u64>,
    pub picker_filter: FolderRoomPickerFilter,
    pub picker_search: String,
    pub pending_contact_notice: Option<String>,
    pub saving: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewTarget {
    Composer,
    RoomDescription,
    RoomSettingsDescription,
}

#[derive(Debug, Clone)]
pub struct MessagePreviewState {
    pub body: String,
    pub show_raw: bool,
    pub target: PreviewTarget,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TasksGlobalTab {
    #[default]
    AssignedToMe,
    CreatedByMe,
    Completed,
    Bookmarks,
}

impl TasksGlobalTab {
    pub const ALL: &'static [Self] = &[
        Self::AssignedToMe,
        Self::CreatedByMe,
        Self::Completed,
        Self::Bookmarks,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TasksGlobalViewMode {
    #[default]
    List,
    Calendar,
}

#[derive(Debug, Clone)]
pub struct TasksGlobalModalState {
    pub active_tab: TasksGlobalTab,
    pub view_mode: TasksGlobalViewMode,
    pub calendar_year: i32,
    pub calendar_month: u32,
    pub calendar_selected_day: Option<(i32, u32, u32)>,
    pub show_undated_in_calendar: bool,
    pub search_query: String,
    pub loading: bool,
    pub my_tasks: Vec<TaskItem>,
    pub bookmarks: Vec<BookmarkItem>,
    pub error: Option<String>,
}

impl Default for TasksGlobalModalState {
    fn default() -> Self {
        let today = chrono::Local::now().date_naive();
        Self {
            active_tab: TasksGlobalTab::default(),
            view_mode: TasksGlobalViewMode::default(),
            calendar_year: today.year(),
            calendar_month: today.month(),
            calendar_selected_day: Some((today.year(), today.month(), today.day())),
            show_undated_in_calendar: false,
            search_query: String::new(),
            loading: false,
            my_tasks: Vec::new(),
            bookmarks: Vec::new(),
            error: None,
        }
    }
}

#[derive(Debug)]
pub struct TaskEditorModalState {
    pub room_id: u64,
    pub task_id: Option<u64>,
    pub body: text_editor::Content,
    pub assignee_ids: HashSet<u64>,
    pub assignee_search: String,
    /// `YYYY-MM-DD` (empty = no limit)
    pub limit_date: String,
    /// `HH:MM` (empty = date-only)
    pub limit_time_hm: String,
    pub limit_type: TaskLimitType,
    pub saving: bool,
    pub error: Option<String>,
}

impl TaskEditorModalState {
    pub fn new_for_room(room_id: u64, initial_body: &str, default_assignee: Option<u64>) -> Self {
        let mut assignee_ids = HashSet::new();
        if let Some(id) = default_assignee {
            assignee_ids.insert(id);
        }
        Self {
            room_id,
            task_id: None,
            body: text_editor::Content::with_text(initial_body),
            assignee_ids,
            assignee_search: String::new(),
            limit_date: String::new(),
            limit_time_hm: String::new(),
            limit_type: TaskLimitType::None,
            saving: false,
            error: None,
        }
    }

    pub fn new_for_edit(task: &TaskItem) -> Self {
        let mut assignee_ids = HashSet::new();
        for member in &task.group_assignments {
            if member.account_id > 0 {
                assignee_ids.insert(member.account_id);
            }
        }
        if task.assignee_account_id > 0 {
            assignee_ids.insert(task.assignee_account_id);
        }

        let (limit_date, limit_time_hm, limit_type) = match task.limit_time {
            Some(ts) if ts > 0 => {
                let (d, hm) = format_local_date_time(ts);
                match task.limit_type {
                    TaskLimitType::Time => (d, hm, TaskLimitType::Time),
                    TaskLimitType::Date | TaskLimitType::None => {
                        (d, String::new(), TaskLimitType::Date)
                    }
                }
            }
            _ => (String::new(), String::new(), TaskLimitType::None),
        };

        Self {
            room_id: task.room_id,
            task_id: Some(task.task_id),
            body: text_editor::Content::with_text(&task.body),
            assignee_ids,
            assignee_search: String::new(),
            limit_date,
            limit_time_hm,
            limit_type,
            saving: false,
            error: None,
        }
    }

    pub fn new_for_room_with_date(
        room_id: u64,
        date_ymd: &str,
        default_assignee: Option<u64>,
    ) -> Self {
        let mut state = Self::new_for_room(room_id, "", default_assignee);
        let trimmed = date_ymd.trim();
        if !trimmed.is_empty() {
            state.limit_date = trimmed.to_string();
            state.limit_type = TaskLimitType::Date;
        }
        state
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ContactsTab {
    #[default]
    Directory,
    IncomingRequests,
    AddContact,
}

#[derive(Debug, Clone, Default)]
pub struct ContactsModalState {
    pub active_tab: ContactsTab,
    pub search_query: String,
    pub user_search_query: String,
    pub user_search_results: Vec<ContactItem>,
    pub request_message: String,
    pub loading: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomSettingsMode {
    CreateGroup,
    EditRoom(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RoomSettingsTab {
    #[default]
    General,
    Members,
    InviteLink,
    DangerZone,
}

#[derive(Debug)]
pub struct RoomSettingsModalState {
    pub mode: RoomSettingsMode,
    pub active_tab: RoomSettingsTab,
    pub name: String,
    pub description_editor: text_editor::Content,
    pub member_roles: HashMap<u64, RoomRole>,
    pub member_search: String,
    pub invite_enabled: bool,
    pub invite_url: String,
    pub invite_need_acceptance: bool,
    pub confirm_leave_or_delete: bool,
    pub saving: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SettingsTab {
    #[default]
    General,
    Appearance,
    Toolbar,
    Shortcuts,
    Folders,
    Ai,
    Plugins,
    ApiUsage,
    Account,
}

impl SettingsTab {
    pub const ALL: &'static [Self] = &[
        Self::General,
        Self::Appearance,
        Self::Toolbar,
        Self::Shortcuts,
        Self::Folders,
        Self::Ai,
        Self::Plugins,
        Self::ApiUsage,
        Self::Account,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ToolbarScope {
    #[default]
    Global,
    CurrentRoom,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpToolEntry {
    pub name: String,
    pub description: String,
    pub suggested_prompt_arg: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileField {
    Name,
    ChatworkId,
    OrganizationName,
    Department,
    Title,
    Address,
    Url,
    Mail,
    TelOrganization,
    TelExtension,
    TelMobile,
    Facebook,
    Twitter,
    Skype,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfilePrivacyField {
    OrganizationName,
    Department,
    Title,
    Address,
    Url,
    Mail,
    TelOrganization,
    TelExtension,
    TelMobile,
    Introduction,
    Facebook,
    Twitter,
    Skype,
}

#[derive(Debug, Clone, Default)]
pub struct MyProfileFormState {
    pub editing: bool,
    pub loading: bool,
    pub saving: bool,
    pub uploading_avatar: bool,
    pub uploading_cover: bool,
    pub checking_cwid: bool,
    pub loaded: bool,
    pub cwid_original: String,
    pub cwid_available: Option<bool>,
    pub uneditable_items: Vec<String>,
    pub name: String,
    pub chatwork_id: String,
    pub allow_search: bool,
    pub organization_name: String,
    pub department: String,
    pub title: String,
    pub address: String,
    pub url: String,
    pub mail: String,
    pub tel_organization: String,
    pub tel_extension: String,
    pub tel_mobile: String,
    pub facebook: String,
    pub twitter: String,
    pub skype: String,
    pub cover_image_url: String,
    pub privacy: crate::api::profile::ProfilePrivacySettings,
    pub error: Option<String>,
    pub status: Option<String>,
}

impl MyProfileFormState {
    /// Returns `true` if `item` (e.g. `"name"`, `"orgname"`, `"department"`, `"title"`)
    /// is NOT locked by the user's organization administrator.
    pub fn is_editable(&self, item: &str) -> bool {
        !self
            .uneditable_items
            .iter()
            .any(|locked| locked.eq_ignore_ascii_case(item))
    }

    pub fn seed_from_user(&mut self, u: &UserProfile) {
        if self.name.trim().is_empty() {
            self.name = u.name.clone();
        }
        if self.chatwork_id.trim().is_empty() {
            self.chatwork_id = u.chatwork_id.clone();
            self.cwid_original = u.chatwork_id.clone();
        }
        if self.organization_name.trim().is_empty() {
            self.organization_name = u.organization_name.clone();
        }
        if self.department.trim().is_empty() {
            self.department = u.department.clone();
        }
        if self.title.trim().is_empty() {
            self.title = u.title.clone();
        }
    }

    pub fn apply_detail(&mut self, detail: &crate::api::profile::MyProfileDetail) {
        self.loading = false;
        self.loaded = true;
        self.error = None;
        self.uneditable_items = detail.uneditable_items.clone();
        self.name = detail.account.name.clone();
        self.chatwork_id = detail.account.chatwork_id.clone();
        self.cwid_original = detail.account.chatwork_id.clone();
        self.cwid_available = None;
        self.allow_search = detail.allow_search;
        self.organization_name = detail.account.organization_name.clone();
        self.department = detail.account.department.clone();
        self.title = detail.account.title.clone();
        self.address = detail.account.address.clone();
        self.url = detail.account.url.clone();
        self.mail = detail.account.mail.clone();
        self.tel_organization = detail.account.tel_organization.clone();
        self.tel_extension = detail.account.tel_extension.clone();
        self.tel_mobile = detail.account.tel_mobile.clone();
        self.facebook = detail.account.facebook.clone();
        self.twitter = detail.account.twitter.clone();
        self.skype = detail.account.skype.clone();
        self.cover_image_url = detail.account.cover_image_url.clone();
        self.privacy = detail.privacy.clone();
    }

    pub fn to_update_request(
        &self,
        introduction: String,
    ) -> crate::api::profile::UpdateMyProfileRequest {
        crate::api::profile::UpdateMyProfileRequest {
            name: self.name.clone(),
            allow_search: self.allow_search,
            chatwork_id: self.chatwork_id.clone(),
            introduction,
            organization_name: self.organization_name.clone(),
            department: self.department.clone(),
            title: self.title.clone(),
            address: self.address.clone(),
            url: self.url.clone(),
            mail: self.mail.clone(),
            tel_organization: self.tel_organization.clone(),
            tel_extension: self.tel_extension.clone(),
            tel_mobile: self.tel_mobile.clone(),
            facebook: self.facebook.clone(),
            twitter: self.twitter.clone(),
            skype: self.skype.clone(),
            privacy: self.privacy.clone(),
            use_common_orgname: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SettingsModalState {
    pub active_tab: SettingsTab,
    pub expanded_api_operation: Option<String>,
    pub toolbar_scope: ToolbarScope,
    /// Action ID currently listening for a key combination (e.g. `"info"`, `"translate"`)
    pub recording_shortcut: Option<String>,
    pub pr_project_input: String,
    pub import_json_text: String,
    pub import_preview: Option<ImportPreview>,
    pub import_error: Option<String>,
    pub status_notice: Option<String>,
    pub ai_api_key_input: String,
    pub ai_show_api_key: bool,
    pub ai_testing: bool,
    pub ai_test_result: Option<Result<String, String>>,
    pub detected_ai_clis: HashMap<String, String>,
    pub mcp_tools_loading: bool,
    pub mcp_tools: Vec<McpToolEntry>,
    pub mcp_tools_error: Option<String>,
    pub mcp_server_port_input: String,
    pub gemini_web_cookie_input: String,
    pub gemini_web_import_status: Option<Result<String, String>>,
    pub ai_models_loading: bool,
    pub ai_fetched_models: HashMap<String, Vec<String>>,
    pub ai_models_error: Option<String>,
    pub theme_import_status: Option<Result<String, String>>,
    pub plugin_status: Option<Result<String, String>>,
    pub profile_form: MyProfileFormState,
}

impl Default for SettingsModalState {
    fn default() -> Self {
        Self {
            active_tab: SettingsTab::default(),
            expanded_api_operation: None,
            toolbar_scope: ToolbarScope::default(),
            recording_shortcut: None,
            pr_project_input: String::new(),
            import_json_text: String::new(),
            import_preview: None,
            import_error: None,
            status_notice: None,
            ai_api_key_input: String::new(),
            ai_show_api_key: false,
            ai_testing: false,
            ai_test_result: None,
            detected_ai_clis: HashMap::new(),
            mcp_tools_loading: false,
            mcp_tools: Vec::new(),
            mcp_tools_error: None,
            mcp_server_port_input: "3847".to_string(),
            gemini_web_cookie_input: String::new(),
            gemini_web_import_status: None,
            ai_models_loading: false,
            ai_fetched_models: HashMap::new(),
            ai_models_error: None,
            theme_import_status: None,
            plugin_status: None,
            profile_form: MyProfileFormState::default(),
        }
    }
}

#[derive(Debug)]
pub struct ScheduleMessageModalState {
    pub editing_id: Option<String>,
    pub room_id: u64,
    pub room_name: String,
    pub body: text_editor::Content,
    pub date_str: String,
    pub time_str: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ScheduledListModalState {
    pub filter_current_room_only: bool,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateModalState {
    pub checking_requested: bool,
}

#[derive(Debug, Clone, Default)]
pub struct MemberActionModalState {
    pub account_id: u64,
    pub room_id: Option<u64>,
    pub name: String,
    pub chatwork_id: String,
    pub organization_name: String,
    pub department: String,
    pub title: String,
    pub introduction: String,
    pub mail: String,
    pub url: String,
    pub avatar_url: String,
    pub role: Option<RoomRole>,
    pub direct_room_id: Option<u64>,
    pub show_full_profile: bool,
    pub loading_profile: bool,
    pub error: Option<String>,
}

/// Active top-level modal / dialog overlay
#[derive(Debug, Default)]
pub enum ActiveModal {
    #[default]
    None,
    GlobalSearch(GlobalSearchModalState),
    MemberAction(MemberActionModalState),
    FileManager(FileManagerState),
    FolderEditor(FolderEditorState),
    MessagePreview(MessagePreviewState),
    TranslatePopover(TranslatePopoverState),
    TasksAndBookmarks(TasksGlobalModalState),
    TaskEditor(TaskEditorModalState),
    Contacts(ContactsModalState),
    RoomSettings(RoomSettingsModalState),
    Settings(SettingsModalState),
    ScheduleMessage(ScheduleMessageModalState),
    ScheduledList(ScheduledListModalState),
    Update(UpdateModalState),
    ConfirmDeleteMessage {
        room_id: u64,
        message_id: String,
        snippet: String,
    },
    About,
    ShortcutsGuide,
}

// ============================================================================
// Root NativeAppState (Single Source of Truth for Iced 0.14 TEA loop)
// ============================================================================

#[derive(Debug)]
pub struct NativeAppState {
    // --- Persistent config & runtime display preferences ---
    pub config: AppConfig,
    pub system_is_dark: bool,
    pub custom_themes: Vec<LoadedThemePlugin>,
    pub theme_plugin_errors: Vec<String>,
    pub loaded_plugins: Vec<LoadedPlugin>,
    pub plugin_errors: Vec<String>,
    pub composer_plugins_open: bool,
    pub message_plugin_menu_id: Option<String>,
    pub window_id: Option<window::Id>,
    pub window_size: Size,
    pub window_focused: bool,
    pub resizing_sidebar: bool,
    pub resizing_right_panel: bool,

    // --- Auth & Realtime Sync ---
    pub auth: AuthState,
    pub sync_status: SyncStatus,
    pub host_url: String,
    pub has_cached_preview: bool,
    pub offline_preview_mode: bool,

    // --- Core Chatwork Data ---
    pub my_profile: Option<UserProfile>,
    pub rooms: Vec<RoomItem>,
    pub room_members: HashMap<u64, Vec<RoomMember>>,
    pub contacts: Vec<ContactItem>,
    /// Unified account directory hydrated from `my_profile`, `contacts`, `init_load`, `load_chat`,
    /// `get_room_members`, and `load_account_info` so non-contact members & senders always resolve.
    pub known_accounts: HashMap<u64, ContactItem>,
    /// Account IDs currently being fetched via `load_account_info` (prevents duplicate requests).
    pub accounts_inflight: HashSet<u64>,
    pub incoming_requests: Vec<ContactRequestItem>,
    pub categories: Vec<CategoryRecord>,
    pub folder_tree: Vec<FolderNode>,

    // --- Navigation, Sidebar & Active Room ---
    pub sidebar_search: String,
    pub sidebar_tab: SidebarTab,
    pub room_filter: RoomFilter,
    pub selected_category_id: Option<String>,
    pub open_folder_menu_id: Option<String>,
    pub sidebar_other_users_collapsed: bool,
    pub web_sidebar_mode: WebSidebarMode,
    pub web_sidebar_collapsed: bool,
    pub web_ai_panel_collapsed: bool,
    pub web_category_dropdown_open: bool,
    pub active_room_id: Option<u64>,
    pub room_history_back: Vec<u64>,
    pub room_history_forward: Vec<u64>,

    // --- Timeline & Messages ---
    pub messages_by_room: HashMap<u64, Vec<ChatMessage>>,
    pub tasks_by_room: HashMap<u64, Vec<TaskItem>>,
    pub files_by_room: HashMap<u64, Vec<FileItem>>,
    pub bookmarks: Vec<BookmarkItem>,
    pub loading_room_messages: bool,
    pub loading_older_messages: bool,
    pub room_messages_error: HashMap<u64, String>,
    pub has_more_older: HashMap<u64, bool>,
    pub hovered_message_id: Option<String>,
    pub highlighted_message_id: Option<String>,
    pub reaction_picker_message_id: Option<String>,
    pub timeline_scrolled_up: bool,
    pub timeline_visible_window: usize,
    pub last_timeline_scroll_at: Option<Instant>,
    pub last_timeline_scroll_y: Option<f32>,
    pub unread_divider_message_id: Option<String>,
    pub timeline_scroll_id: Id,
    /// In-place read-only message text drag-selection state.
    pub text_select_message_id: Option<String>,
    pub text_select_room_id: Option<u64>,
    pub ime_composing: bool,
    pub(super) composer_room_generation: u64,
    pub text_select_content: text_editor::Content,
    pub text_select_editor_id: Id,
    pub text_select_snippet: String,

    // --- Composer & Room Info ---
    pub composer: ComposerState,
    pub room_info: RoomInfoState,

    // --- Translation & AI Assistant & Scheduled Messages & Built-In MCP Server ---
    pub full_page_translate: FullPageTranslateState,
    pub message_translations: HashMap<String, InlineTranslation>,
    pub ai: AiAssistantState,
    pub scheduled_messages: Vec<ScheduledMessage>,
    pub mcp_server_running: bool,
    pub mcp_server_bound_port: Option<u16>,
    pub mcp_server_error: Option<String>,

    // --- Media Cache (Avatars, Inline Thumbnails & Animated Emoticons) ---
    pub avatar_handles: HashMap<String, image::Handle>,
    pub avatar_lru_seq: HashMap<String, u64>,
    pub avatar_lru_clock: u64,
    pub media_inflight: HashSet<String>,
    pub media_failed_at: HashMap<String, Instant>,
    pub animated_emoticons: HashMap<String, crate::storage::media_cache::AnimatedMedia>,
    pub animation_elapsed_ms: u64,

    // --- Header Search & Modals, Popovers, Badges & Toasts ---
    pub header_search_query: String,
    pub header_search_input_id: Id,
    pub global_search_input_id: Id,
    pub my_profile_intro_editor: text_editor::Content,
    pub active_modal: ActiveModal,
    pub show_header_profile_menu: bool,
    pub header_quote_index: usize,
    pub toasts: Vec<ToastItem>,
    pub next_toast_id: u64,
    pub total_unread_count: u32,
    pub total_mention_count: u32,
    pub total_my_tasks_count: u32,
    /// Authoritative open-task count from `load_my_task.php` (overrides stale `room.mytask_num` sum when `Some`).
    pub authoritative_my_tasks_count: Option<u32>,
    pub updater_status: crate::updater::Status,
}

impl NativeAppState {
    pub fn new(config: AppConfig) -> Self {
        let host_url = config.chatwork_host.clone();
        Self {
            config,
            system_is_dark: false,
            custom_themes: Vec::new(),
            theme_plugin_errors: Vec::new(),
            loaded_plugins: Vec::new(),
            plugin_errors: Vec::new(),
            composer_plugins_open: false,
            message_plugin_menu_id: None,
            window_id: None,
            window_size: Size::new(1280.0, 820.0),
            window_focused: true,
            resizing_sidebar: false,
            resizing_right_panel: false,
            auth: AuthState::CheckingSession,
            sync_status: SyncStatus::Disconnected,
            host_url,
            has_cached_preview: false,
            offline_preview_mode: false,
            my_profile: None,
            rooms: Vec::new(),
            room_members: HashMap::new(),
            contacts: Vec::new(),
            known_accounts: HashMap::new(),
            accounts_inflight: HashSet::new(),
            incoming_requests: Vec::new(),
            categories: Vec::new(),
            folder_tree: Vec::new(),
            sidebar_search: String::new(),
            sidebar_tab: SidebarTab::Group,
            room_filter: RoomFilter::All,
            selected_category_id: None,
            open_folder_menu_id: None,
            sidebar_other_users_collapsed: false,
            web_sidebar_mode: WebSidebarMode::Chat,
            web_sidebar_collapsed: false,
            web_ai_panel_collapsed: false,
            web_category_dropdown_open: false,
            active_room_id: None,
            room_history_back: Vec::new(),
            room_history_forward: Vec::new(),
            messages_by_room: HashMap::new(),
            tasks_by_room: HashMap::new(),
            files_by_room: HashMap::new(),
            bookmarks: Vec::new(),
            loading_room_messages: false,
            loading_older_messages: false,
            room_messages_error: HashMap::new(),
            has_more_older: HashMap::new(),
            hovered_message_id: None,
            highlighted_message_id: None,
            reaction_picker_message_id: None,
            timeline_scrolled_up: false,
            timeline_visible_window: 35,
            last_timeline_scroll_at: None,
            last_timeline_scroll_y: None,
            unread_divider_message_id: None,
            timeline_scroll_id: Id::new("thk_timeline_scroll"),
            text_select_message_id: None,
            text_select_room_id: None,
            ime_composing: false,
            composer_room_generation: 0,
            text_select_content: text_editor::Content::new(),
            text_select_editor_id: Id::new("thk_msg_text_select"),
            text_select_snippet: String::new(),
            composer: ComposerState::default(),
            room_info: RoomInfoState::default(),
            full_page_translate: FullPageTranslateState::default(),
            message_translations: HashMap::new(),
            ai: AiAssistantState::default(),
            scheduled_messages: Vec::new(),
            mcp_server_running: false,
            mcp_server_bound_port: None,
            mcp_server_error: None,
            avatar_handles: HashMap::new(),
            avatar_lru_seq: HashMap::new(),
            avatar_lru_clock: 0,
            media_inflight: HashSet::new(),
            media_failed_at: HashMap::new(),
            animated_emoticons: HashMap::new(),
            animation_elapsed_ms: 0,
            header_search_query: String::new(),
            header_search_input_id: Id::new("thk_header_search_input"),
            global_search_input_id: Id::new("thk_global_search_input"),
            my_profile_intro_editor: text_editor::Content::new(),
            active_modal: ActiveModal::None,
            show_header_profile_menu: false,
            header_quote_index: (SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
                / 1800) as usize,
            toasts: Vec::new(),
            next_toast_id: 1,
            total_unread_count: 0,
            total_mention_count: 0,
            total_my_tasks_count: 0,
            authoritative_my_tasks_count: None,
            updater_status: crate::updater::Status::default(),
        }
    }

    /// Whether the plugin with `plugin_id` is currently enabled.
    pub fn is_plugin_enabled(&self, plugin_id: &str) -> bool {
        !self.config.disabled_plugins.contains(plugin_id)
    }

    /// Combines standalone custom theme plugins (`themes/*.json`) with theme contributions
    /// bundled inside currently enabled plugins, deduplicating by theme `id`.
    pub fn all_available_custom_themes(&self) -> Vec<LoadedThemePlugin> {
        let mut out = self.custom_themes.clone();
        let mut seen: HashSet<String> = out.iter().map(|t| t.id.clone()).collect();
        for theme in crate::domain::plugins::active_plugin_themes(
            &self.loaded_plugins,
            &self.config.disabled_plugins,
        ) {
            if seen.insert(theme.id.clone()) {
                out.push(theme);
            }
        }
        out
    }

    /// Whether the effective active UI theme is currently dark (resolving built-in presets,
    /// external custom theme plugins, plugin-bundled themes, and legacy `ThemeMode`).
    pub fn is_dark(&self) -> bool {
        let custom_themes = self.all_available_custom_themes();
        crate::ui::theme::resolve_theme_palette(
            &self.config.active_theme_id,
            self.config.theme_mode,
            self.system_is_dark,
            &custom_themes,
        )
        .2
        .is_dark
    }

    /// Returns the effective active theme identifier (`"system"` when following OS preference,
    /// otherwise the canonical built-in ID or `"plugin:<slug>"`).
    pub fn effective_theme_id(&self) -> String {
        let trimmed = self.config.active_theme_id.trim();
        if trimmed.eq_ignore_ascii_case(SYSTEM_THEME_ID)
            || (trimmed.is_empty() && self.config.theme_mode == ThemeMode::System)
        {
            return SYSTEM_THEME_ID.to_string();
        }
        let custom_themes = self.all_available_custom_themes();
        crate::ui::theme::resolve_theme_palette(
            &self.config.active_theme_id,
            self.config.theme_mode,
            self.system_is_dark,
            &custom_themes,
        )
        .0
    }

    /// Active room reference, if any.
    pub(super) fn set_composer_room(&mut self, room_id: Option<u64>) {
        if self.active_room_id != room_id {
            self.active_room_id = room_id;
            self.composer_room_generation += 1;
            self.composer.pending_attachments.clear();
            self.composer.sending = false;
        }
    }

    pub fn active_room(&self) -> Option<&RoomItem> {
        let rid = self.active_room_id?;
        self.rooms.iter().find(|r| r.room_id == rid)
    }

    /// Messages for the active room.
    pub fn active_messages(&self) -> &[ChatMessage] {
        self.active_room_id
            .and_then(|rid| self.messages_by_room.get(&rid))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Members for a room.
    pub fn members_for_room(&self, room_id: u64) -> &[RoomMember] {
        self.room_members
            .get(&room_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Tasks for a room.
    pub fn tasks_for_room(&self, room_id: u64) -> &[TaskItem] {
        self.tasks_by_room
            .get(&room_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Files for a room.
    pub fn files_for_room(&self, room_id: u64) -> &[FileItem] {
        self.files_by_room
            .get(&room_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Current user's account_id (0 if not logged in).
    pub fn my_account_id(&self) -> u64 {
        self.my_profile.as_ref().map(|p| p.account_id).unwrap_or(0)
    }

    /// Resolve a known real user display name for `account_id`, returning `None` if only an
    /// unknown/placeholder (`User #...`) name is available.
    pub fn resolve_known_account_name(&self, account_id: u64) -> Option<String> {
        if account_id == 0 {
            return None;
        }
        if let Some(me) = &self.my_profile {
            if me.account_id == account_id
                && !me.name.trim().is_empty()
                && !me.name.starts_with("User #")
            {
                return Some(me.name.clone());
            }
        }
        if let Some(acc) = self.known_accounts.get(&account_id) {
            if !acc.name.trim().is_empty() && !acc.name.starts_with("User #") {
                return Some(acc.name.clone());
            }
        }
        if let Some(rid) = self.active_room_id {
            if let Some(m) = self
                .members_for_room(rid)
                .iter()
                .find(|m| m.account_id == account_id)
            {
                if !m.name.trim().is_empty() && !m.name.starts_with("User #") {
                    return Some(m.name.clone());
                }
            }
        }
        for members in self.room_members.values() {
            if let Some(m) = members.iter().find(|m| m.account_id == account_id) {
                if !m.name.trim().is_empty() && !m.name.starts_with("User #") {
                    return Some(m.name.clone());
                }
            }
        }
        if let Some(c) = self.contacts.iter().find(|c| c.account_id == account_id) {
            if !c.name.trim().is_empty() && !c.name.starts_with("User #") {
                return Some(c.name.clone());
            }
        }
        None
    }

    /// Resolve an account's display name from `my_profile`, `known_accounts`, room members (active room first, then all rooms), or `contacts`.
    pub fn resolve_account_name(&self, account_id: u64) -> String {
        self.resolve_known_account_name(account_id)
            .unwrap_or_else(|| format!("User #{account_id}"))
    }

    /// Resolve an account's avatar URL from `my_profile`, `known_accounts`, room members (active room first, then all rooms), or `contacts`.
    pub fn resolve_account_avatar_url(&self, account_id: u64) -> String {
        if let Some(me) = &self.my_profile {
            if me.account_id == account_id && !me.avatar_url.trim().is_empty() {
                return me.avatar_url.clone();
            }
        }
        if let Some(acc) = self.known_accounts.get(&account_id) {
            if !acc.avatar_url.trim().is_empty() {
                return acc.avatar_url.clone();
            }
        }
        if let Some(rid) = self.active_room_id {
            if let Some(m) = self
                .members_for_room(rid)
                .iter()
                .find(|m| m.account_id == account_id)
            {
                if !m.avatar_url.trim().is_empty() {
                    return m.avatar_url.clone();
                }
            }
        }
        for members in self.room_members.values() {
            if let Some(m) = members.iter().find(|m| m.account_id == account_id) {
                if !m.avatar_url.trim().is_empty() {
                    return m.avatar_url.clone();
                }
            }
        }
        if let Some(c) = self.contacts.iter().find(|c| c.account_id == account_id) {
            if !c.avatar_url.trim().is_empty() {
                return c.avatar_url.clone();
            }
        }
        String::new()
    }

    /// Lookup an avatar or media handle by URL or `"file:{id}"` key.
    pub fn avatar_handle(&self, key: &str) -> Option<&image::Handle> {
        if key.is_empty() {
            None
        } else {
            self.avatar_handles.get(key)
        }
    }

    /// Alias of [`Self::avatar_handle`] for inline media / thumbnails / avatars.
    pub fn media_handle(&self, key: &str) -> Option<&image::Handle> {
        self.avatar_handle(key)
    }

    /// Compute responsive `(sidebar_w, right_panel_w, center_w)` for the current window size,
    /// clamping right panel down (min 210px) then sidebar down (min 185px) so the center chatbox
    /// keeps at least 400px whenever window width allows it and the Send button is never clipped.
    fn compute_effective_panel_widths(&self) -> (f32, f32, f32) {
        let show_sb = !self.web_sidebar_collapsed;
        let show_rp = self.config.show_right_panel;
        let splitters = (if show_sb { 4.0 } else { 0.0 }) + (if show_rp { 4.0 } else { 0.0 });
        let win_w = self.window_size.width.max(640.0);
        let mut sb = if show_sb {
            self.config.sidebar_width.clamp(200.0, 420.0)
        } else {
            0.0
        };
        let mut rp = if show_rp {
            self.config.right_panel_width.clamp(240.0, 520.0)
        } else {
            0.0
        };
        let min_center = 400.0_f32;
        let mut center = win_w - sb - rp - splitters;
        if center < min_center {
            let mut deficit = min_center - center;
            if show_rp && rp > 210.0 {
                let shrink_rp = deficit.min(rp - 210.0);
                rp -= shrink_rp;
                deficit -= shrink_rp;
            }
            if show_sb && deficit > 0.0 && sb > 185.0 {
                let shrink_sb = deficit.min(sb - 185.0);
                sb -= shrink_sb;
            }
            center = (win_w - sb - rp - splitters).max(200.0);
        }
        (sb, rp, center)
    }

    pub fn effective_sidebar_width(&self) -> f32 {
        self.compute_effective_panel_widths().0
    }

    pub fn effective_right_panel_width(&self) -> f32 {
        self.compute_effective_panel_widths().1
    }

    pub fn effective_center_width(&self) -> f32 {
        self.compute_effective_panel_widths().2
    }

    /// Insert a decoded image handle into `avatar_handles` under a 2-tier bounded LRU budget:
    /// - Tier 1 (Avatars — group icons & user avatars `<= 96 KiB` and not `"file:*"`): up to 48 MiB / 1,500 unique handles.
    /// - Tier 2 (Inline chat images / file thumbnails): strictly capped at 16 MiB / 20 unique handles.
    /// Large inline chat images can NEVER evict group or user avatars.
    pub fn insert_media_handle(&mut self, key: String, handle: image::Handle) {
        if key.is_empty() {
            return;
        }
        self.avatar_lru_clock = self.avatar_lru_clock.wrapping_add(1);
        self.avatar_lru_seq.insert(key.clone(), self.avatar_lru_clock);
        self.avatar_handles.insert(key, handle);
        self.trim_two_tier_media_handles(48 * 1024 * 1024, 1_500, 16 * 1024 * 1024, 20);
    }

    /// Trim ONLY Tier 2 (inline chat images / file thumbnails) to fit within
    /// `max_inline_bytes` and `max_inline_handles`, preserving ALL group & user avatars.
    pub fn trim_inline_media_handles(&mut self, max_inline_bytes: usize, max_inline_handles: usize) {
        if self.avatar_handles.is_empty() {
            self.avatar_lru_seq.clear();
            return;
        }
        let groups = self.collect_media_handle_groups();
        let inline_groups: Vec<MediaHandleGroup> =
            groups.into_iter().filter(|g| g.is_inline_media).collect();
        self.evict_media_groups_to(inline_groups, max_inline_bytes, max_inline_handles);
    }

    /// Trim `avatar_handles` to fit within `max_unique_bytes` and `max_unique_handles`,
    /// grouping alias keys by `image::Handle::id()` so shared handles are never double-counted
    /// and evicting all aliases together while protecting `my_profile` and the active room avatar.
    pub fn trim_media_handles_to(&mut self, max_unique_bytes: usize, max_unique_handles: usize) {
        if self.avatar_handles.is_empty() {
            self.avatar_lru_seq.clear();
            return;
        }
        let groups = self.collect_media_handle_groups();
        self.evict_media_groups_to(groups, max_unique_bytes, max_unique_handles);
    }

    fn trim_two_tier_media_handles(
        &mut self,
        max_avatar_bytes: usize,
        max_avatar_handles: usize,
        max_inline_bytes: usize,
        max_inline_handles: usize,
    ) {
        if self.avatar_handles.is_empty() {
            self.avatar_lru_seq.clear();
            return;
        }
        let (inline_groups, avatar_groups): (Vec<MediaHandleGroup>, Vec<MediaHandleGroup>) = self
            .collect_media_handle_groups()
            .into_iter()
            .partition(|g| g.is_inline_media);
        self.evict_media_groups_to(inline_groups, max_inline_bytes, max_inline_handles);
        self.evict_media_groups_to(avatar_groups, max_avatar_bytes, max_avatar_handles);
    }

    fn collect_media_handle_groups(&self) -> Vec<MediaHandleGroup> {
        const INLINE_MEDIA_BYTE_THRESHOLD: usize = 96 * 1024;

        // Collect protected URLs (my_profile avatar + active room icon) so they stay resident.
        let mut protected_keys: HashSet<&str> = HashSet::new();
        if let Some(ref me) = self.my_profile {
            let u = me.avatar_url.trim();
            if !u.is_empty() {
                protected_keys.insert(u);
            }
        }
        if let Some(active) = self.active_room() {
            let u = active.icon_url.trim();
            if !u.is_empty() {
                protected_keys.insert(u);
            }
        }

        let mut groups: HashMap<_, MediaHandleGroup> = HashMap::new();
        for (k, h) in &self.avatar_handles {
            let seq = self.avatar_lru_seq.get(k).copied().unwrap_or(0);
            let is_prot = protected_keys.contains(k.as_str());
            let entry = groups.entry(h.id()).or_insert_with(|| {
                let bytes = estimate_image_handle_bytes(h);
                MediaHandleGroup {
                    bytes,
                    latest_seq: seq,
                    protected: is_prot,
                    is_inline_media: bytes > INLINE_MEDIA_BYTE_THRESHOLD,
                    keys: Vec::new(),
                }
            });
            if seq > entry.latest_seq {
                entry.latest_seq = seq;
            }
            if is_prot {
                entry.protected = true;
            }
            if k.starts_with("file:") {
                entry.is_inline_media = true;
            }
            entry.keys.push(k.clone());
        }
        groups.into_values().collect()
    }

    fn evict_media_groups_to(
        &mut self,
        groups: Vec<MediaHandleGroup>,
        max_unique_bytes: usize,
        max_unique_handles: usize,
    ) {
        let mut unique_count = groups.len();
        let mut total_bytes: usize = groups.iter().map(|g| g.bytes).sum();
        if total_bytes <= max_unique_bytes && unique_count <= max_unique_handles {
            return;
        }

        let mut evictable: Vec<MediaHandleGroup> =
            groups.into_iter().filter(|g| !g.protected).collect();
        evictable.sort_by_key(|g| g.latest_seq);

        for group in evictable {
            if total_bytes <= max_unique_bytes && unique_count <= max_unique_handles {
                break;
            }
            for k in group.keys {
                self.avatar_handles.remove(&k);
                self.avatar_lru_seq.remove(&k);
            }
            total_bytes = total_bytes.saturating_sub(group.bytes);
            unique_count = unique_count.saturating_sub(1);
        }
    }

    /// Resolve a cached inline media handle for `file_id` (checks `"file:{id}"` first, then room file URLs).
    pub fn file_preview_handle(&self, file_id: u64, room_id: u64) -> Option<&image::Handle> {
        let key = format!("file:{file_id}");
        if let Some(h) = self.avatar_handles.get(&key) {
            return Some(h);
        }
        if let Some(item) = self
            .files_for_room(room_id)
            .iter()
            .find(|f| f.file_id == file_id)
        {
            if let Some(url) = item.thumbnail_url.as_deref() {
                if let Some(h) = self.avatar_handle(url) {
                    return Some(h);
                }
            }
            if let Some(url) = item.download_url.as_deref() {
                if let Some(h) = self.avatar_handle(url) {
                    return Some(h);
                }
            }
        }
        None
    }

    /// Whether a media key (`url` or `"file:{id}"`) is currently being fetched asynchronously.
    pub fn is_media_loading(&self, key: &str) -> bool {
        !key.is_empty() && self.media_inflight.contains(key)
    }

    /// Resolve the active animated GIF frame handle for a Chatwork reaction key (e.g. `"roger"`).
    pub fn animated_icon_frame_for_reaction(&self, reaction_key: &str) -> Option<image::Handle> {
        let filename = crate::domain::bbcode::emoticon_asset_filename_for_reaction(reaction_key)?;
        let media = self.animated_emoticons.get(filename)?;
        media.frame_at_ms(self.animation_elapsed_ms).cloned()
    }

    /// Resolve the active animated GIF frame handle for a Chatwork emoticon code (e.g. `":)"`, `"(bow)"`).
    pub fn animated_icon_frame_for_code(&self, code: &str) -> Option<image::Handle> {
        let filename = crate::domain::bbcode::emoticon_asset_filename_for_code(code)?;
        let media = self.animated_emoticons.get(filename)?;
        media.frame_at_ms(self.animation_elapsed_ms).cloned()
    }

    /// Smooth clockwise rotation angle (1200ms full turn) for animated SVG spinners.
    pub fn animation_spin_radians(&self) -> iced::Radians {
        iced::Radians(((self.animation_elapsed_ms % 1200) as f32 / 1200.0) * std::f32::consts::TAU)
    }

    /// Folder preferences shortcut.
    pub fn folder_prefs(&self) -> &FolderPreferences {
        &self.config.folder_prefs
    }

    /// Rebuild cached `folder_tree` from `categories` + `config.folder_prefs`.
    pub fn rebuild_folder_tree(&mut self) {
        self.folder_tree = crate::domain::folders::build_tree(
            &self.categories,
            &self.config.folder_prefs.parents,
            &self.config.folder_prefs.order,
        );
    }

    /// Returns true if the active AI provider has the minimum configuration/credentials
    /// required to run requests (CLI binary command, MCP endpoint + tool name, Gemini Web
    /// cookie/fallback, Cloudflare endpoint/account ID + API key, or HTTP API key).
    pub fn ai_has_credentials(&self) -> bool {
        if self.config.ai.provider == AiProviderKind::GeminiWeb {
            return true;
        }
        if self.config.ai.provider.is_cli() {
            return !self.config.ai.effective_cli_command().trim().is_empty();
        }
        if self.config.ai.provider.is_mcp() {
            return !self.config.ai.effective_base_url().trim().is_empty()
                && !self.config.ai.mcp_tool_name.trim().is_empty();
        }
        let has_key = !self.config.ai.provider.requires_api_key()
            || self
                .ai
                .api_keys
                .get(self.config.ai.provider.id())
                .is_some_and(|k| !k.trim().is_empty());
        if self.config.ai.provider == AiProviderKind::Cloudflare {
            return has_key && self.config.ai.cloudflare_endpoint_ready();
        }
        has_key
    }

    /// Count pending (or currently-sending) scheduled messages queued for `room_id`.
    pub fn pending_scheduled_count_for_room(&self, room_id: u64) -> usize {
        self.scheduled_messages
            .iter()
            .filter(|m| {
                m.room_id == room_id
                    && matches!(
                        m.status,
                        ScheduledMessageStatus::Pending | ScheduledMessageStatus::Sending
                    )
            })
            .count()
    }

    /// Total pending (or currently-sending) scheduled messages queued across all rooms.
    pub fn total_pending_scheduled_count(&self) -> usize {
        self.scheduled_messages
            .iter()
            .filter(|m| {
                matches!(
                    m.status,
                    ScheduledMessageStatus::Pending | ScheduledMessageStatus::Sending
                )
            })
            .count()
    }

    /// Recompute global unread / mention / mytask counters from `rooms`.
    pub fn recompute_badge_counts(&mut self) {
        let mut unread = 0u32;
        let mut mention = 0u32;
        let mut tasks = 0u32;
        for room in &self.rooms {
            if !room.is_muted {
                unread = unread.saturating_add(room.unread_num);
                mention = mention.saturating_add(room.mention_num);
            }
            tasks = tasks.saturating_add(room.mytask_num);
        }
        self.total_unread_count = unread;
        self.total_mention_count = mention;
        self.total_my_tasks_count = self.authoritative_my_tasks_count.unwrap_or(tasks);
    }

    /// Push a transient toast notification.
    pub fn push_toast(&mut self, message: impl Into<String>, kind: ToastKind) -> u64 {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.saturating_add(1);
        self.toasts.push(ToastItem {
            id,
            message: message.into(),
            kind,
        });
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
        id
    }
}

// ============================================================================
// Complete UiMessage Enum (All UI, API, Sync, Toolkit, Modal & OS Actions)
// ============================================================================

#[derive(Debug, Clone)]
pub enum UiMessage {
    // --- Runtime / Window / System / Host Bridge ---
    NoOp,
    Host(HostEvent),
    WindowOpened(window::Id),
    WindowEvent(window::Id, Event),
    SystemThemeChanged(iced::theme::Mode),
    DismissToast(u64),
    ClearHighlightMessage(String),

    // --- Auth & Session ---
    SelectAuthHost(String),
    StartLogin,
    OpenOfflinePreview,
    AuthCompleted(Result<AuthCompletedPayload, String>),
    InitLoadCompleted(Result<InitLoadUiPayload, String>),
    LogoutRequested,
    RetryReconnect,

    // --- Header & Global Navigation ---
    OpenGlobalSearch,
    HeaderSearchQueryChanged(String),
    HeaderSearchSubmit,
    OpenMemberActionModal {
        account_id: u64,
        room_id: Option<u64>,
    },
    MemberActionToggleFullProfile(bool),
    OpenDirectChatFromMember(u64),
    OpenMemberWebProfile(String),
    MentionMemberFromModal {
        account_id: u64,
        name: String,
    },
    ToggleHeaderProfileMenu,
    NextHeaderQuote,
    QuickToggleTheme,
    OpenCreateGroupModal,
    OpenTasksGlobalModal(TasksGlobalTab),
    OpenContactsModal,
    OpenSettingsModal(SettingsTab),
    OpenUpdateModal,
    OpenAboutModal,
    OpenShortcutsGuideModal,
    CloseModal,
    NavigateBack,
    NavigateForward,
    RefreshAllData,

    // --- Layout Splitters & Zoom ---
    StartResizeSidebar,
    StartResizeRightPanel,
    StopResizePanels,
    PointerMoved(f32, f32),
    ToggleRightPanel,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    SetZoomFactor(f64),

    // --- Sidebar, Room Filter & THK Folder Tree ---
    SidebarSearchChanged(String),
    SetRoomFilter(RoomFilter),
    SelectCategory(Option<String>),
    SelectRoom(u64),
    JumpToMessage { room_id: u64, message_id: String },
    ToggleFolderCollapse(String),
    ToggleFolderMenu(Option<String>),
    OpenCreateSubfolder { parent_id: String },
    OpenEditFolder { folder_id: String },
    OpenReparentFolder { folder_id: String },
    MoveFolderSibling { folder_id: String, delta: i32 },
    ToggleRoomPin(u64),
    ToggleRoomMute(u64),
    MarkRoomRead(u64),
    MarkRoomUnread(u64),
    SetSidebarTab(SidebarTab),
    ToggleSidebarOtherUsers,
    WebSetSidebarMode(WebSidebarMode),
    WebToggleSidebarCollapsed,
    WebToggleAiPanelCollapsed,
    WebToggleCategoryDropdown,
    OpenOrStartDirectChat(u64),

    // --- Timeline & Message Interactions ---
    RoomMessagesLoaded {
        room_id: u64,
        older: bool,
        result: Result<Vec<ChatMessage>, String>,
    },
    RoomMembersLoaded {
        room_id: u64,
        result: Result<Vec<RoomMember>, String>,
    },
    RoomTasksLoaded {
        room_id: u64,
        result: Result<Vec<TaskItem>, String>,
    },
    RoomFilesLoaded {
        room_id: u64,
        result: Result<Vec<FileItem>, String>,
    },
    LoadOlderMessages,
    RetryLoadRoomMessages(u64),
    TimelineScrolled(scrollable::Viewport),
    JumpToLatestMessages,
    MessageHovered(Option<String>),
    ToggleReactionPicker(Option<String>),
    ToggleReaction {
        room_id: u64,
        message_id: String,
        reaction_type: String,
    },
    ReplyToMessage {
        room_id: u64,
        message_id: String,
        account_id: u64,
        sender_name: String,
    },
    QuoteMessage {
        room_id: u64,
        account_id: u64,
        send_time: i64,
        body: String,
    },
    StartEditMessage {
        room_id: u64,
        message_id: String,
        body: String,
    },
    CancelEditMessage,
    RequestDeleteMessage {
        room_id: u64,
        message_id: String,
        snippet: String,
    },
    ConfirmDeleteMessage,
    CopyMessageLink {
        room_id: u64,
        message_id: String,
    },
    CopyCodeBlock(String),
    CopyPlainText(String),
    StartMessageTextSelect {
        room_id: u64,
        message_id: String,
        text: String,
    },
    MessageTextSelectAction(text_editor::Action),
    MessageTextSelectAll,
    ClearMessageTextSelect,
    CopySelectedMessageText,
    TranslateSelectedMessageText {
        inline: bool,
    },
    ToggleBookmark {
        room_id: u64,
        message_id: String,
    },
    CreateTaskFromMessage {
        room_id: u64,
        account_id: u64,
        send_time: i64,
        body: String,
    },
    OpenExternalUrl(String),
    OpenChatworkLive(u64),
    OpenQuickLeaveMiniApp,
    OpenInlineFilePreview {
        room_id: u64,
        file_id: u64,
    },
    DownloadFile {
        room_id: u64,
        file_id: u64,
        filename: String,
    },

    // --- Composer, Formatting Toolbar, Mentions & Attachments ---
    ComposerAction(text_editor::Action),
    #[cfg(target_os = "macos")]
    MacImeReplacement(super::macos_input::Replacement),
    ComposerSubmit,
    ComposerMessageSent {
        room_id: u64,
        result: Result<Option<ChatMessage>, String>,
    },
    ToggleSendOnEnter(bool),
    ToggleComposerExpanded,
    SetComposerExpanded(bool),
    ToggleEmojiPicker,
    InsertEmoticon(String),
    ToggleToPicker,
    InsertToMention {
        account_id: Option<u64>, // None = [toall]
        name: String,
    },
    MentionSelectNext,
    MentionSelectPrev,
    MentionConfirm(usize),
    MentionDismiss,
    ApplyToolbarTool(ToolbarButtonKind),
    PickFilesToAttach,
    PasteClipboardImage,
    FilesDropped(Vec<PathBuf>),
    RemovePendingAttachment(usize),
    InsertTextIntoComposer(String),

    // --- Right Panel (Room Info) ---
    ToggleRoomDescriptionExpanded,
    StartEditRoomDescription,
    CancelEditRoomDescription,
    RoomDescriptionAction(text_editor::Action),
    RoomDescriptionFormat(ToolbarButtonKind),
    SaveRoomDescription,
    RoomDescriptionSaved {
        room_id: u64,
        result: Result<String, String>,
    },
    SetRoomTaskFilter(RoomTaskFilter),
    ShowMoreRoomTasks,
    RefreshRoomTasks(u64),
    FocusRoomTasks,
    ToggleRoomSection {
        section: RoomInfoSection,
    },
    RoomMemberSearchChanged(String),
    OpenDirectChatWith(u64),
    ToggleTaskDone {
        room_id: u64,
        task_id: u64,
        done: bool,
    },
    DeleteTask {
        room_id: u64,
        task_id: u64,
    },
    OpenCreateTaskModal(u64),
    OpenEditTaskModal {
        room_id: u64,
        task_id: u64,
    },
    OpenCreateTaskForDate {
        room_id: u64,
        date_ymd: String,
    },
    ToggleTaskAssigneeList(u64),
    OpenRoomSettingsModal(u64),

    // --- AI Chat Assistant ---
    ToggleRoomAiSection,
    AiSummarizeActiveRoom,
    AiToggleDraftBox,
    AiDraftPromptChanged(String),
    AiDraftToneChanged(AiDraftTone),
    AiRunDraftMessage,
    AiDraftReplyToMessage {
        room_id: u64,
        message_id: String,
    },
    AiImproveComposerDraft,
    AiTranslateComposerDraft(String),
    AiInsertResultToComposer(String),
    AiCopyResult(String),
    AiSelectRecentResult(u64),
    AiDeleteRecentResult(u64),
    AiClearRecentResults,
    AiToggleRecentResults,
    AiClearResult,

    // --- Scheduled Messages ---
    OpenScheduleMessageModal,
    OpenEditScheduledMessage(String),
    OpenScheduledListModal,
    ScheduleModalBodyAction(text_editor::Action),
    ScheduleModalDateChanged(String),
    ScheduleModalTimeChanged(String),
    ScheduleModalApplyPreset(i64),
    ScheduleModalSubmit,
    ScheduledListFilterToggled(bool),
    ScheduledSendNow(String),
    ScheduledCancel(String),

    // --- Translation (Selection Popover & Full-Page) ---
    TranslateMessageInline {
        message_id: String,
        text: String,
    },
    OpenTranslatePopover {
        text: String,
        target_room_id: Option<u64>,
    },
    RetryTranslatePopover,
    QuoteTranslationToChat(String),
    TranslationCompleted {
        message_id: Option<String>, // None => TranslatePopover
        result: Result<(String, String), Vec<ProviderErrorDetail>>, // (source_lang, translated)
    },
    ToggleFullPageTranslate,
    ToggleFullPageHideOriginal,
    StopFullPageTranslate,

    // --- Modal: Global Search ---
    GlobalSearchQueryChanged(String),
    GlobalSearchRoomFilterChanged(Option<u64>),
    GlobalSearchSubmit,
    OpenChatworkAiSearch,
    CloseChatworkAiSearch,
    ChatworkAiQuestionChanged(String),
    SubmitChatworkAiSearch,
    GlobalSearchCompleted(Result<Vec<SearchHit>, String>),

    // --- Modal: THK File Manager & Previewer ---
    OpenFileManager(u64),
    FileManagerCategoryChanged(FileCategory),
    FileManagerSearchChanged(String),
    FileManagerUploaderChanged(Option<u64>),
    FileManagerMonthChanged(Option<String>),
    FileManagerRefresh,
    FileManagerSelectPreview(FileItem),
    FileManagerBackToList,
    FilePreviewLoaded {
        file_id: u64,
        content: FilePreviewContent,
    },
    FilePreviewZoom(f32),
    FilePreviewRotate,
    FilePreviewPptxSlide(usize),
    FilePreviewXlsxSheet(usize),
    FileOpenInSystem(FileItem),
    FileDownloadProgress {
        file_id: u64,
        progress: f32,
    },
    FileDownloadFinished {
        file_id: u64,
        result: Result<PathBuf, String>,
    },

    // --- Modal: Folder Editor ---
    FolderEditorNameChanged(String),
    FolderEditorParentChanged(String),
    FolderEditorPositionChanged(usize),
    FolderEditorFilterChanged(FolderRoomPickerFilter),
    FolderEditorSearchChanged(String),
    FolderEditorToggleRoom(u64),
    FolderEditorSelectFiltered,
    FolderEditorClearSelection,
    FolderEditorReloadRooms,
    FolderEditorSave,
    FolderEditorDelete(String),
    FolderSaved(Result<Vec<CategoryRecord>, String>),

    // --- Modal: Message Preview ---
    OpenMessagePreview(PreviewTarget),
    MessagePreviewToggleRaw,
    MessagePreviewSendNow,

    // --- Modal: Global Tasks & Bookmarks ---
    TasksGlobalTabChanged(TasksGlobalTab),
    TasksGlobalViewModeChanged(TasksGlobalViewMode),
    TasksCalendarPrevMonth,
    TasksCalendarNextMonth,
    TasksCalendarToday,
    TasksCalendarSelectDay(i32, u32, u32),
    TasksCalendarToggleUndated,
    TasksGlobalSearchChanged(String),
    TasksGlobalLoaded {
        tasks: Result<Vec<TaskItem>, String>,
        bookmarks: Result<Vec<BookmarkItem>, String>,
    },

    // --- Modal: Task Editor ---
    TaskEditorBodyAction(text_editor::Action),
    TaskEditorAssigneeSearchChanged(String),
    TaskEditorToggleAssignee(u64),
    TaskEditorLimitDateChanged(String),
    TaskEditorLimitTimeChanged(String),
    TaskEditorLimitTypeChanged(TaskLimitType),
    TaskEditorSubmit,
    TaskEditorSaved(Result<TaskItem, String>),

    // --- Modal: Contacts ---
    ContactsTabChanged(ContactsTab),
    ContactsSearchChanged(String),
    ContactsUserSearchQueryChanged(String),
    ContactsUserSearchSubmit,
    ContactsUserSearchCompleted(Result<Vec<ContactItem>, String>),
    ContactsRequestMessageChanged(String),
    ContactsSendRequest(u64),
    ContactsApproveRequest(u64),
    ContactsRejectRequest(u64),
    ContactsActionCompleted(Result<String, String>),

    // --- Modal: Room Settings / Create Group ---
    RoomSettingsTabChanged(RoomSettingsTab),
    RoomSettingsNameChanged(String),
    RoomSettingsDescAction(text_editor::Action),
    RoomSettingsDescFormat(ToolbarButtonKind),
    RoomSettingsMemberSearchChanged(String),
    RoomSettingsToggleMember(u64),
    RoomSettingsSetMemberRole(u64, RoomRole),
    RoomSettingsToggleInviteEnabled(bool),
    RoomSettingsToggleInviteNeedAcceptance(bool),
    RoomSettingsCopyInviteLink,
    RoomSettingsSave,
    RoomSettingsRequestLeaveOrDelete,
    RoomSettingsConfirmLeaveOrDelete,
    RoomSettingsCompleted(Result<String, String>),

    // --- Modal: THK Settings ---
    SettingsTabChanged(SettingsTab),
    SettingsApiOperationToggled(String),
    CopyOpenApiSpec,
    SetThemeMode(ThemeMode),
    SelectThemePreset(String),
    ImportThemePluginFile,
    ExportActiveThemeTemplate,
    ReloadThemePlugins,
    OpenThemesFolder,
    DeleteThemePlugin(String),
    SetLanguage(AppLanguage),
    SetCompactMode(bool),
    SetAppIcon(AppIconVariant),
    SelectFontPreset(String),
    SettingsToolbarScopeChanged(ToolbarScope),
    SettingsToggleToolbarButton(ToolbarButtonKind),
    SettingsResetRoomToolbarToGlobal,
    SettingsStartRecordShortcut(String),
    SettingsCancelRecordShortcut,
    SettingsResetShortcut(String),
    SettingsPrProjectChanged(String),
    SettingsToggleMergeUncategorized(bool),
    SettingsExportFoldersJson,
    SettingsImportFoldersPickFile,
    SettingsImportFoldersJsonChanged(String),
    SettingsImportFoldersApply,
    SettingsImportFoldersClear,
    SettingsAiEnabledToggled(bool),
    SettingsAiProviderChanged(AiProviderKind),
    SettingsAiBaseUrlChanged(String),
    SettingsAiModelChanged(String),
    SettingsAiApiKeyInputChanged(String),
    SettingsAiToggleShowApiKey,
    SettingsAiSaveApiKey,
    SettingsAiClearApiKey,
    SettingsAiResponseLangChanged(AiResponseLanguage),
    SettingsAiSystemPromptChanged(String),
    SettingsAiTemperatureChanged(f32),
    SettingsAiMaxContextChanged(usize),
    SettingsAiTestConnection,
    SettingsAiCliCommandChanged(String),
    SettingsAiCliExtraArgsChanged(String),
    SettingsAiRefreshDetectedClis,
    SettingsAiMcpToolNameChanged(String),
    SettingsAiMcpPromptArgChanged(String),
    SettingsAiMcpFetchTools,
    SettingsAiMcpSelectTool {
        name: String,
        prompt_arg: String,
    },
    SettingsAiCloudflareAccountIdChanged(String),
    SettingsMcpServerEnabledToggled(bool),
    SettingsMcpServerPortChanged(String),
    SettingsMcpServerPublicUrlChanged(String),
    SettingsMcpServerWriteToolsToggled(bool),
    SettingsMcpServerCopyGeminiUrl,
    SettingsMcpServerCopyLocalUrl,
    SettingsMcpServerRotateKey,
    SettingsAiGeminiWebCookieInputChanged(String),
    SettingsAiGeminiWebSavePastedCookie,
    SettingsAiGeminiWebImportCookieJson,
    SettingsAiGeminiWebClearCookie,
    SettingsAiGeminiWebAuthUserChanged(String),
    SettingsAiGeminiWebTempChatsToggled(bool),
    SettingsAiFetchModels,

    // --- Plugins & Native Modules ---
    TogglePluginEnabled(String),
    ToggleAllowPluginScripts(bool),
    ImportPluginFile,
    ImportPluginFolder,
    ScaffoldSamplePlugin,
    ReloadPlugins,
    OpenPluginsFolder,
    DeletePlugin(String),
    ToggleComposerPluginsMenu,
    RunComposerPluginAction {
        plugin_id: String,
        action_id: String,
    },
    ToggleMessagePluginsMenu(Option<String>),
    RunMessagePluginAction {
        plugin_id: String,
        action_id: String,
        room_id: u64,
        message_id: String,
    },

    // --- Modal: OTA Updater ---
    UpdaterCheckNow,
    UpdaterSelectVersion(String),
    UpdaterStartDownload,
    UpdaterInstallAndRestart,

    // --- Modal: Settings -> My Profile Editor ---
    MyProfileToggleEdit,
    MyProfileLoadRequested,
    MyProfileLoaded(Result<crate::api::profile::MyProfileDetail, String>),
    MyProfileFieldChanged(ProfileField, String),
    MyProfileIntroAction(text_editor::Action),
    MyProfileAllowSearchToggled(bool),
    MyProfilePrivacyChanged(ProfilePrivacyField, crate::api::profile::ProfilePrivacyScope),
    MyProfileCheckChatworkId,
    MyProfileChatworkIdChecked {
        cwid: String,
        result: Result<bool, String>,
    },
    MyProfileSaveRequested,
    MyProfileSaved(Result<crate::api::models::Account, String>),
    MyProfilePickAvatar,
    MyProfileAvatarPicked(Option<PathBuf>),
    MyProfileAvatarUploaded(Result<crate::api::models::Account, String>),
    MyProfileAvatarPrivacyChanged(crate::api::profile::ProfilePrivacyScope),
    MyProfilePickCover,
    MyProfileCoverPicked(Option<PathBuf>),
    MyProfileCoverUploaded(Result<crate::api::models::Account, String>),
    MyProfileCoverPrivacyChanged(crate::api::profile::ProfilePrivacyScope),

    // --- Media Cache & Background Sync ---
    MediaLoaded {
        key: String,
        handle: image::Handle,
    },
    MediaFailed {
        key: String,
    },
    ApiActionCompleted {
        ok_toast: Option<String>,
        result: Result<(), String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomInfoSection {
    Tasks,
    Files,
    Members,
}

/// Result payload emitted when `--auth-login` finishes.
#[derive(Debug, Clone)]
pub struct AuthCompletedPayload {
    pub host_url: String,
    pub my_id: u64,
}

/// Snapshot payload returned by `init_load` (or local `redb` cache warm-boot).
#[derive(Debug, Clone, Default)]
pub struct InitLoadUiPayload {
    pub from_cache: bool,
    pub my_profile: Option<UserProfile>,
    pub rooms: Vec<RoomItem>,
    pub contacts: Vec<ContactItem>,
    pub incoming_requests: Vec<ContactRequestItem>,
    pub categories: Vec<CategoryRecord>,
    pub bookmarks: Vec<BookmarkItem>,
}

struct MediaHandleGroup {
    bytes: usize,
    latest_seq: u64,
    protected: bool,
    is_inline_media: bool,
    keys: Vec<String>,
}

/// Estimate the in-memory byte footprint of an Iced `image::Handle`.
pub fn estimate_image_handle_bytes(handle: &image::Handle) -> usize {
    match handle {
        image::Handle::Rgba { pixels, .. } => pixels.len(),
        image::Handle::Bytes(_, bytes) => bytes.len(),
        image::Handle::Path(_, _) => 4096,
    }
}
