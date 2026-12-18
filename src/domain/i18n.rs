//! Internationalization (Auto / Tiếng Việt / English / 日本語) covering all
//! Chatwork Web UI labels and THK Toolkit controls.

use serde::{Deserialize, Serialize};

/// Persisted language preference selected by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LanguageSetting {
    #[default]
    Auto,
    Vi,
    En,
    Ja,
}

impl LanguageSetting {
    pub fn from_code(code: &str) -> Self {
        let lower = code.trim().to_ascii_lowercase();
        if lower == "auto" || lower.is_empty() {
            Self::Auto
        } else if lower.starts_with("vi") {
            Self::Vi
        } else if lower.starts_with("ja") {
            Self::Ja
        } else if lower.starts_with("en") {
            Self::En
        } else {
            Self::Auto
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Vi => "Tiếng Việt",
            Self::En => "English",
            Self::Ja => "日本語",
        }
    }
}

impl std::fmt::Display for LanguageSetting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.display_name())
    }
}

/// Concrete resolved UI language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Vi,
    En,
    Ja,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Self::Vi => "vi",
            Self::En => "en",
            Self::Ja => "ja",
        }
    }

    /// Resolve a `LanguageSetting` using optional Chatwork server language code
    /// (e.g. `"ja"`, `"en"`, `"vi"`) and OS locale fallback.
    ///
    /// Matches `src/toolkit.js`: `ja*` -> Japanese, `vi*` -> Vietnamese, otherwise English.
    pub fn resolve(setting: LanguageSetting, server_lang: Option<&str>) -> Self {
        match setting {
            LanguageSetting::Vi => Self::Vi,
            LanguageSetting::En => Self::En,
            LanguageSetting::Ja => Self::Ja,
            LanguageSetting::Auto => {
                if let Some(code) = server_lang.filter(|s| !s.trim().is_empty()) {
                    return Self::from_locale_hint(code);
                }
                if let Some(sys) = detect_system_locale() {
                    return Self::from_locale_hint(&sys);
                }
                Self::En
            }
        }
    }

    pub fn from_locale_hint(hint: &str) -> Self {
        let lower = hint.trim().to_ascii_lowercase();
        if lower.starts_with("ja") {
            Self::Ja
        } else if lower.starts_with("vi") {
            Self::Vi
        } else {
            Self::En
        }
    }
}

fn detect_system_locale() -> Option<String> {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() && trimmed != "C" && trimmed != "POSIX" {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// Complete static string table for a resolved UI language.
#[derive(Debug, Clone, Copy)]
pub struct Strings {
    // ── Common actions ───────────────────────────────────────────────────────
    pub close: &'static str,
    pub cancel: &'static str,
    pub save: &'static str,
    pub delete: &'static str,
    pub edit: &'static str,
    pub confirm: &'static str,
    pub copy: &'static str,
    pub reset: &'static str,
    pub refresh: &'static str,
    pub reload: &'static str,
    pub retry: &'static str,
    pub search: &'static str,
    pub loading: &'static str,
    pub open: &'static str,
    pub download: &'static str,
    pub clear: &'static str,

    // ── Login & connection ───────────────────────────────────────────────────
    pub login_subtitle: &'static str,
    pub login_button: &'static str,
    pub login_host_label: &'static str,
    pub login_host_chatwork: &'static str,
    pub login_host_kddi: &'static str,
    pub login_in_progress: &'static str,
    pub login_session_expired: &'static str,
    pub login_relogin: &'static str,
    pub logout: &'static str,
    pub connecting: &'static str,
    pub connected: &'static str,
    pub reconnecting: &'static str,
    pub offline: &'static str,

    // ── Global header ────────────────────────────────────────────────────────
    pub global_search_placeholder: &'static str,
    pub new_group_chat: &'static str,
    pub my_tasks: &'static str,
    pub contacts: &'static str,
    pub bookmarks: &'static str,
    pub settings_title: &'static str,
    pub profile: &'static str,
    pub toggle_theme: &'static str,
    pub toggle_room_info: &'static str,

    // ── Sidebar & rooms ──────────────────────────────────────────────────────
    pub search_rooms_placeholder: &'static str,
    pub filter_all: &'static str,
    pub filter_unread: &'static str,
    pub filter_to: &'static str,
    pub filter_pinned: &'static str,
    pub filter_direct: &'static str,
    pub filter_group: &'static str,
    pub filter_mychat: &'static str,
    pub uncategorized_chats: &'static str,
    pub no_rooms_found: &'static str,
    pub my_chat: &'static str,
    pub pin_room: &'static str,
    pub unpin_room: &'static str,
    pub mute_room: &'static str,
    pub unmute_room: &'static str,

    // ── Folder tree (1:1 src/room-folders.js & src/toolkit.js) ───────────────
    pub add_folder: &'static str,
    pub add_subfolder: &'static str,
    pub change_parent: &'static str,
    pub folder_name: &'static str,
    pub parent_folder: &'static str,
    pub root_folder: &'static str,
    pub select_rooms: &'static str,
    pub folder_local_hint: &'static str,
    pub folder_reorder_hint: &'static str,
    pub folder_pos: &'static str,
    pub folder_move_up: &'static str,
    pub folder_move_down: &'static str,
    pub folder_rooms_unit: &'static str,
    pub folder_pending_contact: &'static str,
    pub folder_selected: &'static str,
    pub folder_items: &'static str,
    pub folder_select_filtered: &'static str,
    pub folder_clear_selection: &'static str,
    pub folder_sync: &'static str,
    pub folder_sync_hint: &'static str,
    pub folder_export: &'static str,
    pub folder_import: &'static str,
    pub folder_apply: &'static str,
    pub folder_unchanged: &'static str,
    pub chat_list: &'static str,
    pub merge_uncategorized: &'static str,
    pub merge_uncategorized_hint: &'static str,

    // ── Timeline, messages & composer ────────────────────────────────────────
    pub select_room_prompt: &'static str,
    pub load_older_messages: &'static str,
    pub jump_to_latest: &'static str,
    pub unread_divider: &'static str,
    pub today: &'static str,
    pub yesterday: &'static str,
    pub edited_label: &'static str,
    pub deleted_message: &'static str,
    pub reply: &'static str,
    pub quote: &'static str,
    pub react: &'static str,
    pub create_task: &'static str,
    pub copy_link: &'static str,
    pub bookmark: &'static str,
    pub unbookmark: &'static str,
    pub translate: &'static str,
    pub delete_message_confirm: &'static str,
    pub copy_code: &'static str,
    pub no_messages: &'static str,
    pub send_message: &'static str,
    pub send_on_enter: &'static str,
    pub send_on_ctrl_enter: &'static str,
    pub composer_placeholder: &'static str,
    pub editing_message: &'static str,
    pub cancel_edit: &'static str,
    pub save_edit: &'static str,
    pub attach_file: &'static str,
    pub emoji_picker: &'static str,
    pub recent_emojis: &'static str,
    pub common_emojis: &'static str,
    pub mention_all_label: &'static str,
    pub already_tagged: &'static str,
    pub chatwork_live: &'static str,

    // ── THK Toolkit actions & templates ──────────────────────────────────────
    pub tool_info: &'static str,
    pub tool_info_title: &'static str,
    pub tool_code: &'static str,
    pub tool_hr: &'static str,
    pub tool_preview: &'static str,
    pub tool_pr: &'static str,
    pub tool_leave: &'static str,
    pub tool_files: &'static str,
    pub tool_translate_page: &'static str,
    pub preview_modal_title: &'static str,
    pub preview_raw_source: &'static str,
    pub preview_send_now: &'static str,
    pub pr_project: &'static str,
    pub quick_leave_title: &'static str,
    pub quick_leave_button: &'static str,
    pub quick_leave_hint: &'static str,

    // ── Room info, tasks & room settings ─────────────────────────────────────
    pub room_description: &'static str,
    pub edit_description: &'static str,
    pub no_description: &'static str,
    pub task_done: &'static str,
    pub task_assigned_to_me: &'static str,
    pub task_created_by_me: &'static str,
    pub task_body_placeholder: &'static str,
    pub task_assignees: &'static str,
    pub task_due_date: &'static str,
    pub task_no_due: &'static str,
    pub task_overdue: &'static str,
    pub no_tasks: &'static str,
    pub room_files: &'static str,
    pub open_file_manager: &'static str,
    pub room_members: &'static str,
    pub role_admin: &'static str,
    pub role_member: &'static str,
    pub role_readonly: &'static str,
    pub room_settings_title: &'static str,
    pub room_name: &'static str,
    pub invite_link: &'static str,
    pub enable_invite_link: &'static str,
    pub copy_invite_link: &'static str,
    pub leave_room: &'static str,
    pub delete_room: &'static str,
    pub leave_room_confirm: &'static str,
    pub delete_room_confirm: &'static str,
    pub create_group_title: &'static str,

    // ── Contacts ─────────────────────────────────────────────────────────────
    pub contacts_title: &'static str,
    pub contacts_list: &'static str,
    pub contact_requests: &'static str,
    pub contact_search_placeholder: &'static str,
    pub approve: &'static str,
    pub reject: &'static str,
    pub send_request: &'static str,
    pub open_direct_chat: &'static str,
    pub no_contacts: &'static str,
    pub no_contact_requests: &'static str,

    // ── Global search ────────────────────────────────────────────────────────
    pub search_title: &'static str,
    pub search_messages_placeholder: &'static str,
    pub search_all_rooms: &'static str,
    pub search_current_room: &'static str,
    pub search_no_results: &'static str,

    // ── File manager & preview (1:1 src/files.js & src/file-preview.js) ──────
    pub files_title: &'static str,
    pub files_all: &'static str,
    pub files_image: &'static str,
    pub files_document: &'static str,
    pub files_video: &'static str,
    pub files_other: &'static str,
    pub files_search_placeholder: &'static str,
    pub files_loading: &'static str,
    pub files_empty: &'static str,
    pub files_returned: &'static str,
    pub files_unknown_uploader: &'static str,
    pub file_preview_title: &'static str,
    pub file_preview_back: &'static str,
    pub file_preview_loading: &'static str,
    pub file_preview_unsupported: &'static str,
    pub file_preview_basic_office: &'static str,
    pub file_preview_sheet: &'static str,
    pub file_preview_slide: &'static str,
    pub file_preview_xlsx_limit: &'static str,
    pub file_preview_empty_text: &'static str,
    pub file_open_external: &'static str,
    pub file_zoom_in: &'static str,
    pub file_zoom_out: &'static str,

    // ── Translation (1:1 src/injected.js) ────────────────────────────────────
    pub translate_to_vi_title: &'static str,
    pub translate_result_title: &'static str,
    pub translate_loading: &'static str,
    pub translate_copy: &'static str,
    pub translate_quote_to_chat: &'static str,
    pub translate_error_title: &'static str,
    pub translate_error_desc: &'static str,
    pub translate_retry: &'static str,
    pub translate_page_active: &'static str,
    pub translate_page_scanning: &'static str,
    pub translate_hide_original: &'static str,
    pub translate_show_original: &'static str,
    pub translate_stop: &'static str,
    pub translate_auto_lang: &'static str,

    // ── Settings (1:1 src/toolkit.js) ────────────────────────────────────────
    pub settings_general: &'static str,
    pub settings_appearance: &'static str,
    pub settings_folders: &'static str,
    pub settings_account: &'static str,
    pub language_label: &'static str,
    pub theme_label: &'static str,
    pub theme_light: &'static str,
    pub theme_dark: &'static str,
    pub theme_system: &'static str,
    pub zoom_label: &'static str,
    pub compact_mode: &'static str,
    pub app_icon_label: &'static str,
    pub app_icon_hint: &'static str,
    pub icon_original: &'static str,
    pub icon_original_desc: &'static str,
    pub icon_signature: &'static str,
    pub icon_signature_desc: &'static str,
    pub icon_dog: &'static str,
    pub icon_dog_desc: &'static str,
    pub toolbar_shortcuts_title: &'static str,
    pub toolbar_shortcuts_hint: &'static str,
    pub scope_label: &'static str,
    pub scope_this_room: &'static str,
    pub scope_all_rooms: &'static str,
    pub use_global_settings: &'static str,
    pub room_override_hint: &'static str,
    pub shortcut_key_label: &'static str,
    pub shortcut_press_key: &'static str,
    pub shortcut_none: &'static str,
    pub shortcut_reset_hint: &'static str,
    pub check_updates: &'static str,

    // ── OTA Updater (1:1 src/update-ui.js) ───────────────────────────────────
    pub update_title: &'static str,
    pub update_current_version: &'static str,
    pub update_latest_version: &'static str,
    pub update_checking: &'static str,
    pub update_available: &'static str,
    pub update_downloading: &'static str,
    pub update_ready: &'static str,
    pub update_installing: &'static str,
    pub update_up_to_date: &'static str,
    pub update_error: &'static str,
    pub update_check_again: &'static str,
    pub update_download: &'static str,
    pub update_install_restart: &'static str,
    pub update_later: &'static str,
    pub update_view_github: &'static str,
    pub update_release_notes: &'static str,
    pub update_save_warning: &'static str,
    pub update_bg_hint: &'static str,
}

/// Return the static localized string table for `lang`.
pub fn strings(lang: Language) -> &'static Strings {
    match lang {
        Language::Vi => &STRINGS_VI,
        Language::En => &STRINGS_EN,
        Language::Ja => &STRINGS_JA,
    }
}

/// Format folder import preview summary matching `src/toolkit.js`.
pub fn format_folder_import_preview(
    lang: Language,
    count: usize,
    changes: usize,
    skipped: usize,
) -> String {
    match lang {
        Language::Vi => format!(
            "{count} danh mục · {changes} thay đổi · {skipped} bỏ qua vì danh mục chưa có."
        ),
        Language::En => format!(
            "{count} categories · {changes} changes · {skipped} skipped because categories are unavailable."
        ),
        Language::Ja => format!(
            "{count}件 · {changes}件の変更 · 利用できない{skipped}件をスキップ"
        ),
    }
}

/// Format full-page translation progress summary matching `src/injected.js`.
pub fn format_translated_count(lang: Language, count: usize, errors: usize) -> String {
    match lang {
        Language::Vi => {
            let mut s = if count > 0 {
                format!("(Đã dịch {count} tin nhắn)")
            } else {
                "(Đã quét xong)".to_string()
            };
            if errors > 0 {
                s.push_str(&format!(" • Có {errors} tin bị lỗi API"));
            }
            s
        }
        Language::En => {
            let mut s = if count > 0 {
                format!("(Translated {count} messages)")
            } else {
                "(Scan complete)".to_string()
            };
            if errors > 0 {
                s.push_str(&format!(" • {errors} API errors"));
            }
            s
        }
        Language::Ja => {
            let mut s = if count > 0 {
                format!("({count}件を翻訳済み)")
            } else {
                "(スキャン完了)".to_string()
            };
            if errors > 0 {
                s.push_str(&format!(" • APIエラー {errors}件"));
            }
            s
        }
    }
}

static STRINGS_VI: Strings = Strings {
    close: "Đóng",
    cancel: "Hủy",
    save: "Lưu",
    delete: "Xóa",
    edit: "Sửa",
    confirm: "Xác nhận",
    copy: "Sao chép",
    reset: "Mặc định",
    refresh: "Tải lại",
    reload: "Tải lại",
    retry: "Thử lại",
    search: "Tìm kiếm",
    loading: "Đang tải…",
    open: "Mở",
    download: "Tải xuống",
    clear: "Xóa",

    login_subtitle: "Đăng nhập tài khoản Chatwork (hỗ trợ Email, Google SSO, SAML & 2FA).",
    login_button: "Đăng nhập Chatwork (SSO / Email)",
    login_host_label: "Máy chủ Chatwork",
    login_host_chatwork: "Chatwork (www.chatwork.com)",
    login_host_kddi: "KDDI Chatwork (kcw.kddi.ne.jp)",
    login_in_progress: "Đang mở cửa sổ đăng nhập…",
    login_session_expired: "Phiên đăng nhập đã hết hạn. Vui lòng đăng nhập lại.",
    login_relogin: "Đăng nhập lại",
    logout: "Đăng xuất",
    connecting: "Đang kết nối…",
    connected: "Đã kết nối",
    reconnecting: "Đang kết nối lại…",
    offline: "Ngoại tuyến",

    global_search_placeholder: "Tìm kiếm tin nhắn…",
    new_group_chat: "Tạo nhóm mới",
    my_tasks: "Task của tôi",
    contacts: "Danh bạ",
    bookmarks: "Đánh dấu",
    settings_title: "Cài đặt THK-Chat",
    profile: "Tài khoản",
    toggle_theme: "Đổi giao diện Sáng/Tối",
    toggle_room_info: "Ẩn/Hiện thông tin phòng",

    search_rooms_placeholder: "Tìm phòng chat…",
    filter_all: "Tất cả",
    filter_unread: "Chưa đọc",
    filter_to: "TO",
    filter_pinned: "Đã ghim",
    filter_direct: "Người dùng",
    filter_group: "Nhóm",
    filter_mychat: "Chat của tôi",
    uncategorized_chats: "Chưa phân loại",
    no_rooms_found: "Không tìm thấy phòng chat phù hợp.",
    my_chat: "Chat của tôi",
    pin_room: "Ghim phòng",
    unpin_room: "Bỏ ghim phòng",
    mute_room: "Tắt thông báo",
    unmute_room: "Bật thông báo",

    add_folder: "+ Thư mục",
    add_subfolder: "+ Thư mục con",
    change_parent: "↳ Đổi thư mục cha",
    folder_name: "Tên thư mục",
    parent_folder: "Thư mục cha",
    root_folder: "[Thư mục gốc]",
    select_rooms: "Chọn phòng đưa vào thư mục",
    folder_local_hint: "Quan hệ thư mục cha/con được lưu trên thiết bị này.",
    folder_reorder_hint: "Điều chỉnh vị trí và thứ tự các thư mục theo cây phân cấp hiện tại.",
    folder_pos: "Vị trí",
    folder_move_up: "▲ Lên",
    folder_move_down: "▼ Xuống",
    folder_rooms_unit: "phòng",
    folder_pending_contact: "Chưa có phòng chat — mở cuộc trò chuyện trước khi thêm vào danh mục.",
    folder_selected: "đã chọn",
    folder_items: "mục",
    folder_select_filtered: "Chọn các mục đang lọc",
    folder_clear_selection: "Bỏ chọn",
    folder_sync: "Đồng bộ cây thư mục",
    folder_sync_hint: "Xuất file JSON rồi nhập trên thiết bị khác cùng tài khoản Chatwork. Các thư mục ngoài file được giữ lại; phòng trong danh mục tiếp tục đồng bộ qua Chatwork.",
    folder_export: "Export cây thư mục",
    folder_import: "Import cây thư mục",
    folder_apply: "Áp dụng cây thư mục",
    folder_unchanged: "Cây thư mục đã trùng khớp.",
    chat_list: "Danh sách trò chuyện",
    merge_uncategorized: "Gộp chat chưa phân loại dưới các folder",
    merge_uncategorized_hint: "Bật để dùng chung vùng cuộn với cây folder. Tắt để hiển thị phần chưa phân loại riêng. Lựa chọn được lưu trên thiết bị này.",

    select_room_prompt: "Chọn một phòng chat ở cột bên trái để bắt đầu.",
    load_older_messages: "Tải thêm tin nhắn cũ",
    jump_to_latest: "Về tin mới nhất",
    unread_divider: "Tin nhắn chưa đọc",
    today: "Hôm nay",
    yesterday: "Hôm qua",
    edited_label: "đã sửa",
    deleted_message: "Tin nhắn đã bị xóa.",
    reply: "Trả lời",
    quote: "Trích dẫn",
    react: "Biểu cảm",
    create_task: "Tạo Task",
    copy_link: "Sao chép liên kết",
    bookmark: "Đánh dấu",
    unbookmark: "Bỏ đánh dấu",
    translate: "Dịch sang TV",
    delete_message_confirm: "Bạn có chắc muốn xóa tin nhắn này?",
    copy_code: "Sao chép mã",
    no_messages: "Chưa có tin nhắn nào trong phòng này.",
    send_message: "Gửi",
    send_on_enter: "Gửi bằng Enter",
    send_on_ctrl_enter: "Gửi bằng Ctrl+Enter",
    composer_placeholder: "Nhập tin nhắn… (gõ @ để nhắc thành viên)",
    editing_message: "Đang chỉnh sửa tin nhắn",
    cancel_edit: "Hủy sửa",
    save_edit: "Lưu thay đổi",
    attach_file: "Đính kèm tệp",
    emoji_picker: "Biểu cảm",
    recent_emojis: "Gần đây",
    common_emojis: "Emoji",
    mention_all_label: "ALL (Thông báo tất cả)",
    already_tagged: "Đã tag",
    chatwork_live: "Chatwork Live",

    tool_info: "Info",
    tool_info_title: "Info có tiêu đề",
    tool_code: "Code",
    tool_hr: "Đường kẻ",
    tool_preview: "Xem trước",
    tool_pr: "Mẫu Pull Request",
    tool_leave: "Tạo đơn nghỉ / Báo bận",
    tool_files: "Quản lý file",
    tool_translate_page: "Dịch toàn bộ trang",
    preview_modal_title: "Xem trước tin nhắn",
    preview_raw_source: "Mã nguồn BBCode",
    preview_send_now: "Gửi ngay",
    pr_project: "Dự án",
    quick_leave_title: "THK Quick Leave",
    quick_leave_button: "Tạo đơn nghỉ / Báo bận",
    quick_leave_hint: "Mở nhanh trang xin nghỉ phép / báo bận của THK.",

    room_description: "Mô tả nhóm",
    edit_description: "Chỉnh sửa mô tả",
    no_description: "Chưa có mô tả nhóm.",
    task_done: "Đã xong",
    task_assigned_to_me: "Được giao cho tôi",
    task_created_by_me: "Tôi giao",
    task_body_placeholder: "Nhập nội dung task…",
    task_assignees: "Người thực hiện",
    task_due_date: "Hạn hoàn thành",
    task_no_due: "Không giới hạn",
    task_overdue: "Quá hạn",
    no_tasks: "Không có task nào.",
    room_files: "Tệp trong nhóm",
    open_file_manager: "Mở Quản lý file",
    room_members: "Thành viên",
    role_admin: "Quản trị viên",
    role_member: "Thành viên",
    role_readonly: "Chỉ đọc",
    room_settings_title: "Cài đặt Trò chuyện Nhóm",
    room_name: "Tên nhóm",
    invite_link: "Liên kết mời",
    enable_invite_link: "Bật liên kết mời nhóm",
    copy_invite_link: "Sao chép liên kết mời",
    leave_room: "Rời khỏi nhóm",
    delete_room: "Xóa nhóm",
    leave_room_confirm: "Bạn có chắc muốn rời khỏi nhóm này?",
    delete_room_confirm: "Bạn có chắc muốn xóa vĩnh viễn nhóm này?",
    create_group_title: "Tạo Trò chuyện Nhóm mới",

    contacts_title: "Quản lý liên lạc",
    contacts_list: "Danh sách liên lạc",
    contact_requests: "Lời mời kết bạn",
    contact_search_placeholder: "Tìm kiếm người dùng theo tên hoặc ID…",
    approve: "Chấp nhận",
    reject: "Từ chối",
    send_request: "Gửi lời mời",
    open_direct_chat: "Nhắn tin",
    no_contacts: "Chưa có liên lạc nào.",
    no_contact_requests: "Không có lời mời kết bạn nào.",

    search_title: "Tìm kiếm tin nhắn",
    search_messages_placeholder: "Nhập từ khóa cần tìm…",
    search_all_rooms: "Tất cả phòng",
    search_current_room: "Phòng hiện tại",
    search_no_results: "Không tìm thấy tin nhắn nào phù hợp.",

    files_title: "Quản lý file",
    files_all: "Tất cả",
    files_image: "Ảnh",
    files_document: "Tài liệu",
    files_video: "Video",
    files_other: "Khác",
    files_search_placeholder: "Tìm tên file hoặc người tải lên…",
    files_loading: "Đang tải danh sách file…",
    files_empty: "Không tìm thấy file phù hợp.",
    files_returned: "file do Chatwork trả về",
    files_unknown_uploader: "Không rõ người tải lên",
    file_preview_title: "Xem trước",
    file_preview_back: "Quay lại danh sách",
    file_preview_loading: "Đang tải bản xem trước…",
    file_preview_unsupported: "Chưa hỗ trợ xem trước định dạng này. Bạn có thể tải file để mở.",
    file_preview_basic_office: "Bản xem trước nội dung; bố cục và định dạng có thể khác file gốc.",
    file_preview_sheet: "Trang tính",
    file_preview_slide: "Slide",
    file_preview_xlsx_limit: "Hiển thị tối đa 200 dòng và 50 cột cho mỗi trang tính.",
    file_preview_empty_text: "Không có nội dung văn bản để hiển thị.",
    file_open_external: "Mở bằng ứng dụng hệ thống",
    file_zoom_in: "Phóng to",
    file_zoom_out: "Thu nhỏ",

    translate_to_vi_title: "Dịch sang tiếng Việt",
    translate_result_title: "Bản dịch TV",
    translate_loading: "Đang dịch…",
    translate_copy: "Sao chép",
    translate_quote_to_chat: "Trích dẫn vào ô chat",
    translate_error_title: "Lỗi dịch thuật",
    translate_error_desc: "Đã thử tất cả máy chủ dịch nhưng đều thất bại:",
    translate_retry: "Thử lại",
    translate_page_active: "Đang bật dịch toàn bộ trang sang Tiếng Việt",
    translate_page_scanning: "Đang quét tin nhắn…",
    translate_hide_original: "Ẩn bản gốc",
    translate_show_original: "Hiện bản gốc",
    translate_stop: "Tắt dịch",
    translate_auto_lang: "Tự động",

    settings_general: "Chung",
    settings_appearance: "Giao diện",
    settings_folders: "Cây thư mục",
    settings_account: "Tài khoản & Cập nhật",
    language_label: "Ngôn ngữ",
    theme_label: "Giao diện",
    theme_light: "Sáng (Light)",
    theme_dark: "Tối (Dark)",
    theme_system: "Theo hệ thống",
    zoom_label: "Thu phóng giao diện",
    compact_mode: "Chế độ thu gọn (Compact)",
    app_icon_label: "Biểu tượng ứng dụng",
    app_icon_hint: "Chọn biểu tượng logo hiển thị cho THK-Chat.",
    icon_original: "Cổ điển (Original)",
    icon_original_desc: "2 bong bóng chat với 3 chấm đỏ",
    icon_signature: "Chữ ký THK (Signature)",
    icon_signature_desc: "Bong bóng chat với chữ ký THK",
    icon_dog: "Mascot Cún THK (Mascot Dog)",
    icon_dog_desc: "Chú cún THK đeo kính năng động",
    toolbar_shortcuts_title: "Shortcut hiển thị trong nhóm",
    toolbar_shortcuts_hint: "Ẩn/hiện nút công cụ, mini app xin nghỉ ở cột thông tin phòng và cấu hình phím tắt.",
    scope_label: "Áp dụng cho",
    scope_this_room: "Nhóm hiện tại",
    scope_all_rooms: "Tất cả các nhóm",
    use_global_settings: "Dùng thiết lập chung",
    room_override_hint: "Nhóm này có cấu hình riêng, được ưu tiên hơn cấu hình chung.",
    shortcut_key_label: "Phím tắt",
    shortcut_press_key: "Bấm phím…",
    shortcut_none: "Chưa gán",
    shortcut_reset_hint: "Nhấn Esc để hủy, Backspace/Delete để về mặc định.",
    check_updates: "Kiểm tra cập nhật app",

    update_title: "Cập nhật THK-Chat",
    update_current_version: "Phiên bản hiện tại",
    update_latest_version: "Phiên bản mới",
    update_checking: "Đang kiểm tra GitHub Releases…",
    update_available: "Có bản cập nhật mới",
    update_downloading: "Đang tải và xác minh bản cập nhật…",
    update_ready: "Bản cập nhật đã sẵn sàng",
    update_installing: "Đang cập nhật và khởi động lại…",
    update_up_to_date: "Bạn đang dùng phiên bản mới nhất.",
    update_error: "Chưa thể cập nhật",
    update_check_again: "Kiểm tra lại",
    update_download: "Tải bản cập nhật",
    update_install_restart: "Cập nhật và khởi động lại",
    update_later: "Để sau",
    update_view_github: "Xem trên GitHub",
    update_release_notes: "Nội dung cập nhật",
    update_save_warning: "Lưu nội dung đang soạn trước khi khởi động lại app.",
    update_bg_hint: "Bạn có thể đóng hộp thoại và tiếp tục làm việc trong lúc tải.",
};

static STRINGS_EN: Strings = Strings {
    close: "Close",
    cancel: "Cancel",
    save: "Save",
    delete: "Delete",
    edit: "Edit",
    confirm: "Confirm",
    copy: "Copy",
    reset: "Reset",
    refresh: "Refresh",
    reload: "Reload",
    retry: "Retry",
    search: "Search",
    loading: "Loading…",
    open: "Open",
    download: "Download",
    clear: "Clear",

    login_subtitle: "Sign in with your Chatwork account (Email, Google SSO, SAML & 2FA supported).",
    login_button: "Sign in to Chatwork (SSO / Email)",
    login_host_label: "Chatwork Host",
    login_host_chatwork: "Chatwork (www.chatwork.com)",
    login_host_kddi: "KDDI Chatwork (kcw.kddi.ne.jp)",
    login_in_progress: "Opening sign-in window…",
    login_session_expired: "Your session has expired. Please sign in again.",
    login_relogin: "Sign in again",
    logout: "Log out",
    connecting: "Connecting…",
    connected: "Connected",
    reconnecting: "Reconnecting…",
    offline: "Offline",

    global_search_placeholder: "Search messages…",
    new_group_chat: "New Group Chat",
    my_tasks: "My Tasks",
    contacts: "Contacts",
    bookmarks: "Bookmarks",
    settings_title: "THK-Chat Settings",
    profile: "Account",
    toggle_theme: "Toggle Light/Dark theme",
    toggle_room_info: "Toggle room info panel",

    search_rooms_placeholder: "Search chats…",
    filter_all: "All",
    filter_unread: "Unread",
    filter_to: "TO",
    filter_pinned: "Pinned",
    filter_direct: "People",
    filter_group: "Groups",
    filter_mychat: "My Chat",
    uncategorized_chats: "Uncategorized",
    no_rooms_found: "No matching chats found.",
    my_chat: "My Chat",
    pin_room: "Pin chat",
    unpin_room: "Unpin chat",
    mute_room: "Mute notifications",
    unmute_room: "Unmute notifications",

    add_folder: "+ Folder",
    add_subfolder: "+ Subfolder",
    change_parent: "↳ Change parent",
    folder_name: "Folder name",
    parent_folder: "Parent folder",
    root_folder: "[Root folder]",
    select_rooms: "Select rooms",
    folder_local_hint: "Folder nesting is saved on this device.",
    folder_reorder_hint: "Adjust folder positions and order matching the current hierarchy.",
    folder_pos: "Position",
    folder_move_up: "▲ Up",
    folder_move_down: "▼ Down",
    folder_rooms_unit: "rooms",
    folder_pending_contact: "No chat yet — open a conversation before adding it to a category.",
    folder_selected: "selected",
    folder_items: "items",
    folder_select_filtered: "Select filtered items",
    folder_clear_selection: "Clear selection",
    folder_sync: "Sync folder tree",
    folder_sync_hint: "Export JSON and import it on another device using the same Chatwork account. Folders outside the file are kept; category rooms continue to sync through Chatwork.",
    folder_export: "Export folder tree",
    folder_import: "Import folder tree",
    folder_apply: "Apply folder tree",
    folder_unchanged: "The folder tree already matches.",
    chat_list: "Chat list",
    merge_uncategorized: "Merge uncategorized chats below folders",
    merge_uncategorized_hint: "Use one scroll area with the folder tree. Turn off to show uncategorized chats separately. Saved on this device.",

    select_room_prompt: "Select a chat from the left sidebar to start messaging.",
    load_older_messages: "Load older messages",
    jump_to_latest: "Jump to latest",
    unread_divider: "Unread messages",
    today: "Today",
    yesterday: "Yesterday",
    edited_label: "edited",
    deleted_message: "This message was deleted.",
    reply: "Reply",
    quote: "Quote",
    react: "React",
    create_task: "Create Task",
    copy_link: "Copy link",
    bookmark: "Bookmark",
    unbookmark: "Remove bookmark",
    translate: "Translate",
    delete_message_confirm: "Are you sure you want to delete this message?",
    copy_code: "Copy code",
    no_messages: "No messages in this room yet.",
    send_message: "Send",
    send_on_enter: "Send with Enter",
    send_on_ctrl_enter: "Send with Ctrl+Enter",
    composer_placeholder: "Write a message… (type @ to mention)",
    editing_message: "Editing message",
    cancel_edit: "Cancel",
    save_edit: "Save changes",
    attach_file: "Attach file",
    emoji_picker: "Emoji",
    recent_emojis: "Recent",
    common_emojis: "Emoji",
    mention_all_label: "ALL (Notify all members)",
    already_tagged: "Tagged",
    chatwork_live: "Chatwork Live",

    tool_info: "Info",
    tool_info_title: "Info with title",
    tool_code: "Code",
    tool_hr: "Divider",
    tool_preview: "Preview",
    tool_pr: "Pull Request Template",
    tool_leave: "Create leave request",
    tool_files: "Files",
    tool_translate_page: "Translate page",
    preview_modal_title: "Message Preview",
    preview_raw_source: "Raw BBCode Source",
    preview_send_now: "Send now",
    pr_project: "Project",
    quick_leave_title: "THK Quick Leave",
    quick_leave_button: "Create leave request",
    quick_leave_hint: "Open the THK leave & absence portal.",

    room_description: "Description",
    edit_description: "Edit description",
    no_description: "No description set.",
    task_done: "Done",
    task_assigned_to_me: "Assigned to me",
    task_created_by_me: "Created by me",
    task_body_placeholder: "Enter task details…",
    task_assignees: "Assignees",
    task_due_date: "Due date",
    task_no_due: "No due date",
    task_overdue: "Overdue",
    no_tasks: "No tasks.",
    room_files: "Files",
    open_file_manager: "Open File Manager",
    room_members: "Members",
    role_admin: "Admin",
    role_member: "Member",
    role_readonly: "Read-only",
    room_settings_title: "Group Chat Settings",
    room_name: "Group name",
    invite_link: "Invitation link",
    enable_invite_link: "Enable invitation link",
    copy_invite_link: "Copy invitation link",
    leave_room: "Leave group",
    delete_room: "Delete group",
    leave_room_confirm: "Are you sure you want to leave this group?",
    delete_room_confirm: "Are you sure you want to permanently delete this group?",
    create_group_title: "Create New Group Chat",

    contacts_title: "Contacts",
    contacts_list: "Contact list",
    contact_requests: "Pending requests",
    contact_search_placeholder: "Search users by name or ID…",
    approve: "Approve",
    reject: "Reject",
    send_request: "Send request",
    open_direct_chat: "Message",
    no_contacts: "No contacts yet.",
    no_contact_requests: "No pending contact requests.",

    search_title: "Search Messages",
    search_messages_placeholder: "Enter search keywords…",
    search_all_rooms: "All rooms",
    search_current_room: "Current room",
    search_no_results: "No matching messages found.",

    files_title: "Files",
    files_all: "All",
    files_image: "Images",
    files_document: "Documents",
    files_video: "Videos",
    files_other: "Other",
    files_search_placeholder: "Search files or uploaders…",
    files_loading: "Loading files…",
    files_empty: "No matching files.",
    files_returned: "files returned by Chatwork",
    files_unknown_uploader: "Unknown uploader",
    file_preview_title: "Preview",
    file_preview_back: "Back to files",
    file_preview_loading: "Loading preview…",
    file_preview_unsupported: "Preview is not available for this format. Download the file to open it.",
    file_preview_basic_office: "Content preview; layout and formatting may differ from the original file.",
    file_preview_sheet: "Worksheet",
    file_preview_slide: "Slide",
    file_preview_xlsx_limit: "Showing up to 200 rows and 50 columns per worksheet.",
    file_preview_empty_text: "No text content to display.",
    file_open_external: "Open in system app",
    file_zoom_in: "Zoom in",
    file_zoom_out: "Zoom out",

    translate_to_vi_title: "Translate to Vietnamese",
    translate_result_title: "Vietnamese Translation",
    translate_loading: "Translating…",
    translate_copy: "Copy",
    translate_quote_to_chat: "Quote into chat",
    translate_error_title: "Translation Error",
    translate_error_desc: "All translation providers failed:",
    translate_retry: "Retry",
    translate_page_active: "Full-page translation to Vietnamese is active",
    translate_page_scanning: "Scanning messages…",
    translate_hide_original: "Hide original",
    translate_show_original: "Show original",
    translate_stop: "Stop translating",
    translate_auto_lang: "Auto",

    settings_general: "General",
    settings_appearance: "Appearance",
    settings_folders: "Folder Tree",
    settings_account: "Account & Updates",
    language_label: "Language",
    theme_label: "Theme",
    theme_light: "Light",
    theme_dark: "Dark",
    theme_system: "System",
    zoom_label: "UI Zoom",
    compact_mode: "Compact mode",
    app_icon_label: "App Icon",
    app_icon_hint: "Choose the logo style for THK-Chat.",
    icon_original: "Original",
    icon_original_desc: "Two chat bubbles with 3 dots",
    icon_signature: "THK Signature",
    icon_signature_desc: "Chat bubbles with THK lettering",
    icon_dog: "THK Mascot Dog",
    icon_dog_desc: "Energetic dog mascot with glasses",
    toolbar_shortcuts_title: "Group toolbar shortcuts",
    toolbar_shortcuts_hint: "Choose toolbar buttons, the room info leave mini app, and shortcut keys.",
    scope_label: "Apply to",
    scope_this_room: "This group",
    scope_all_rooms: "All groups",
    use_global_settings: "Use global settings",
    room_override_hint: "This group has its own settings, which override global settings.",
    shortcut_key_label: "Shortcut key",
    shortcut_press_key: "Press key…",
    shortcut_none: "None",
    shortcut_reset_hint: "Press Esc to cancel, Backspace/Delete to restore default.",
    check_updates: "Check for app updates",

    update_title: "Update THK-Chat",
    update_current_version: "Current version",
    update_latest_version: "New version",
    update_checking: "Checking GitHub Releases…",
    update_available: "An update is available",
    update_downloading: "Downloading and verifying the update…",
    update_ready: "The update is ready",
    update_installing: "Updating and restarting…",
    update_up_to_date: "You are using the latest version.",
    update_error: "Update unavailable",
    update_check_again: "Check again",
    update_download: "Download update",
    update_install_restart: "Update and restart",
    update_later: "Later",
    update_view_github: "View on GitHub",
    update_release_notes: "Release notes",
    update_save_warning: "Save any unfinished work before restarting the app.",
    update_bg_hint: "You can close this dialog and keep working while the update downloads.",
};

static STRINGS_JA: Strings = Strings {
    close: "閉じる",
    cancel: "キャンセル",
    save: "保存",
    delete: "削除",
    edit: "編集",
    confirm: "確認",
    copy: "コピー",
    reset: "初期値に戻す",
    refresh: "再読み込み",
    reload: "再読み込み",
    retry: "再試行",
    search: "検索",
    loading: "読み込み中…",
    open: "開く",
    download: "ダウンロード",
    clear: "クリア",

    login_subtitle: "Chatworkアカウントでログインします（メール・Google SSO・SAML・2FA対応）。",
    login_button: "Chatwork にログイン (SSO / メール)",
    login_host_label: "Chatwork サーバー",
    login_host_chatwork: "Chatwork (www.chatwork.com)",
    login_host_kddi: "KDDI Chatwork (kcw.kddi.ne.jp)",
    login_in_progress: "ログインウィンドウを開いています…",
    login_session_expired: "セッションの有効期限が切れました。再度ログインしてください。",
    login_relogin: "再ログイン",
    logout: "ログアウト",
    connecting: "接続中…",
    connected: "接続済み",
    reconnecting: "再接続中…",
    offline: "オフライン",

    global_search_placeholder: "メッセージを検索…",
    new_group_chat: "新規グループチャット",
    my_tasks: "マイタスク",
    contacts: "コンタクト",
    bookmarks: "ブックマーク",
    settings_title: "THK-Chat設定",
    profile: "アカウント",
    toggle_theme: "ライト/ダーク切替",
    toggle_room_info: "ルーム情報を切替",

    search_rooms_placeholder: "チャットを検索…",
    filter_all: "すべて",
    filter_unread: "未読",
    filter_to: "TO",
    filter_pinned: "ピン留め",
    filter_direct: "ユーザー",
    filter_group: "グループ",
    filter_mychat: "マイチャット",
    uncategorized_chats: "未分類",
    no_rooms_found: "該当するチャットが見つかりません。",
    my_chat: "マイチャット",
    pin_room: "ピン留め",
    unpin_room: "ピン留め解除",
    mute_room: "通知オフ",
    unmute_room: "通知オン",

    add_folder: "+ フォルダ",
    add_subfolder: "+ 子フォルダ",
    change_parent: "↳ 親フォルダ変更",
    folder_name: "フォルダ名",
    parent_folder: "親フォルダ",
    root_folder: "[ルートフォルダ]",
    select_rooms: "ルームを選択",
    folder_local_hint: "フォルダ階層はこの端末に保存されます。",
    folder_reorder_hint: "現在のツリー構造に合わせてフォルダの表示順を調整します。",
    folder_pos: "位置",
    folder_move_up: "▲ 上へ",
    folder_move_down: "▼ 下へ",
    folder_rooms_unit: "ルーム",
    folder_pending_contact: "チャットを開始してからカテゴリに追加してください。",
    folder_selected: "選択",
    folder_items: "件",
    folder_select_filtered: "絞り込みを選択",
    folder_clear_selection: "選択解除",
    folder_sync: "フォルダツリーの同期",
    folder_sync_hint: "同じChatworkアカウントの別の端末にJSONをエクスポート・インポートできます。ファイルにないフォルダは維持され、ルームはChatworkで同期されます。",
    folder_export: "ツリーをエクスポート",
    folder_import: "ツリーをインポート",
    folder_apply: "ツリーを適用",
    folder_unchanged: "ツリーは既に一致しています。",
    chat_list: "チャット一覧",
    merge_uncategorized: "未分類のチャットをフォルダの下にまとめる",
    merge_uncategorized_hint: "フォルダと同じスクロール領域を使います。オフにすると未分類のチャットを別に表示します。この端末に保存されます。",

    select_room_prompt: "左側のリストからチャットを選択してください。",
    load_older_messages: "以前のメッセージを読み込む",
    jump_to_latest: "最新へ移動",
    unread_divider: "ここから未読",
    today: "今日",
    yesterday: "昨日",
    edited_label: "編集済み",
    deleted_message: "メッセージは削除されました。",
    reply: "返信",
    quote: "引用",
    react: "リアクション",
    create_task: "タスク追加",
    copy_link: "リンクをコピー",
    bookmark: "ブックマーク",
    unbookmark: "ブックマーク解除",
    translate: "翻訳",
    delete_message_confirm: "このメッセージを削除してもよろしいですか？",
    copy_code: "コードをコピー",
    no_messages: "メッセージはまだありません。",
    send_message: "送信",
    send_on_enter: "Enterで送信",
    send_on_ctrl_enter: "Ctrl+Enterで送信",
    composer_placeholder: "メッセージを入力… (@でメンション)",
    editing_message: "メッセージを編集中",
    cancel_edit: "キャンセル",
    save_edit: "変更を保存",
    attach_file: "ファイルを添付",
    emoji_picker: "絵文字",
    recent_emojis: "最近使用",
    common_emojis: "絵文字",
    mention_all_label: "ALL (全員に通知)",
    already_tagged: "タグ済み",
    chatwork_live: "Chatwork Live",

    tool_info: "Info",
    tool_info_title: "タイトル付きInfo",
    tool_code: "Code",
    tool_hr: "区切り線",
    tool_preview: "プレビュー",
    tool_pr: "プルリクエスト作成",
    tool_leave: "休暇申請を作成",
    tool_files: "ファイル管理",
    tool_translate_page: "ページ全体を翻訳",
    preview_modal_title: "メッセージプレビュー",
    preview_raw_source: "BBCodeソース",
    preview_send_now: "今すぐ送信",
    pr_project: "プロジェクト",
    quick_leave_title: "THK Quick Leave",
    quick_leave_button: "休暇申請を作成",
    quick_leave_hint: "THKの休暇・欠勤申請ポータルを開きます。",

    room_description: "概要",
    edit_description: "概要を編集",
    no_description: "概要は設定されていません。",
    task_done: "完了済み",
    task_assigned_to_me: "自分が担当",
    task_created_by_me: "自分が依頼",
    task_body_placeholder: "タスクの内容を入力…",
    task_assignees: "担当者",
    task_due_date: "期限",
    task_no_due: "期限なし",
    task_overdue: "期限切れ",
    no_tasks: "タスクはありません。",
    room_files: "ファイル",
    open_file_manager: "ファイル管理を開く",
    room_members: "メンバー",
    role_admin: "管理者",
    role_member: "メンバー",
    role_readonly: "閲覧のみ",
    room_settings_title: "グループチャット設定",
    room_name: "グループ名",
    invite_link: "招待リンク",
    enable_invite_link: "招待リンクを有効にする",
    copy_invite_link: "招待リンクをコピー",
    leave_room: "グループを退席",
    delete_room: "グループを削除",
    leave_room_confirm: "このグループから退席してもよろしいですか？",
    delete_room_confirm: "このグループを完全に削除してもよろしいですか？",
    create_group_title: "新規グループチャット作成",

    contacts_title: "コンタクト管理",
    contacts_list: "コンタクト一覧",
    contact_requests: "承認待ち",
    contact_search_placeholder: "名前またはIDでユーザーを検索…",
    approve: "承認",
    reject: "拒否",
    send_request: "申請を送る",
    open_direct_chat: "チャットを開く",
    no_contacts: "コンタクトはありません。",
    no_contact_requests: "承認待ちの申請はありません。",

    search_title: "メッセージ検索",
    search_messages_placeholder: "検索キーワードを入力…",
    search_all_rooms: "すべてのチャット",
    search_current_room: "現在のチャット",
    search_no_results: "該当するメッセージはありません。",

    files_title: "ファイル管理",
    files_all: "すべて",
    files_image: "画像",
    files_document: "文書",
    files_video: "動画",
    files_other: "その他",
    files_search_placeholder: "ファイル名・アップロード者で検索…",
    files_loading: "ファイルを読み込み中…",
    files_empty: "該当するファイルはありません。",
    files_returned: "件（Chatworkから取得）",
    files_unknown_uploader: "アップロード者不明",
    file_preview_title: "プレビュー",
    file_preview_back: "一覧に戻る",
    file_preview_loading: "プレビューを読み込み中…",
    file_preview_unsupported: "この形式はプレビューできません。ダウンロードして開いてください。",
    file_preview_basic_office: "内容のプレビューです。レイアウトや書式は元のファイルと異なる場合があります。",
    file_preview_sheet: "シート",
    file_preview_slide: "スライド",
    file_preview_xlsx_limit: "各シート最大200行・50列を表示します。",
    file_preview_empty_text: "表示するテキストがありません。",
    file_open_external: "既定のアプリで開く",
    file_zoom_in: "拡大",
    file_zoom_out: "縮小",

    translate_to_vi_title: "ベトナム語に翻訳",
    translate_result_title: "ベトナム語翻訳",
    translate_loading: "翻訳中…",
    translate_copy: "コピー",
    translate_quote_to_chat: "チャットに引用",
    translate_error_title: "翻訳エラー",
    translate_error_desc: "すべての翻訳プロバイダーが失敗しました:",
    translate_retry: "再試行",
    translate_page_active: "ページ全体のベトナム語翻訳が有効です",
    translate_page_scanning: "メッセージをスキャン中…",
    translate_hide_original: "原文を隠す",
    translate_show_original: "原文を表示",
    translate_stop: "翻訳を停止",
    translate_auto_lang: "自動検出",

    settings_general: "一般",
    settings_appearance: "外観",
    settings_folders: "フォルダツリー",
    settings_account: "アカウントと更新",
    language_label: "言語",
    theme_label: "テーマ",
    theme_light: "ライト",
    theme_dark: "ダーク",
    theme_system: "システム設定に従う",
    zoom_label: "表示ズーム",
    compact_mode: "コンパクト表示",
    app_icon_label: "アプリアイコン",
    app_icon_hint: "THK-Chatのロゴスタイルを選択します。",
    icon_original: "クラシック (Original)",
    icon_original_desc: "3つのドット付きチャットバブル",
    icon_signature: "THKシグネチャー",
    icon_signature_desc: "THK文字入りチャットバブル",
    icon_dog: "THKマスコット犬",
    icon_dog_desc: "メガネをかけた元気な犬のマスコット",
    toolbar_shortcuts_title: "グループのツールバー",
    toolbar_shortcuts_hint: "ツールバーボタン・ルーム情報欄の休暇申請ミニアプリの表示とショートカットキーを設定します。",
    scope_label: "適用範囲",
    scope_this_room: "このグループ",
    scope_all_rooms: "すべてのグループ",
    use_global_settings: "共通設定を使用",
    room_override_hint: "このグループの個別設定は共通設定より優先されます。",
    shortcut_key_label: "ショートカット",
    shortcut_press_key: "キーを押してください…",
    shortcut_none: "未設定",
    shortcut_reset_hint: "Escでキャンセル、Backspace/Deleteで初期値に戻します。",
    check_updates: "アプリの更新を確認",

    update_title: "THK-Chatを更新",
    update_current_version: "現在のバージョン",
    update_latest_version: "新しいバージョン",
    update_checking: "GitHub Releasesを確認中…",
    update_available: "新しい更新があります",
    update_downloading: "更新をダウンロード・検証中…",
    update_ready: "更新の準備ができました",
    update_installing: "更新して再起動中…",
    update_up_to_date: "最新バージョンを使用しています。",
    update_error: "更新できません",
    update_check_again: "再確認",
    update_download: "更新をダウンロード",
    update_install_restart: "更新して再起動",
    update_later: "後で",
    update_view_github: "GitHubで表示",
    update_release_notes: "更新内容",
    update_save_warning: "再起動する前に作業内容を保存してください。",
    update_bg_hint: "ダウンロード中はこの画面を閉じて作業を続けられます。",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_auto_and_explicit_languages() {
        assert_eq!(Language::resolve(LanguageSetting::Vi, Some("ja")), Language::Vi);
        assert_eq!(Language::resolve(LanguageSetting::En, Some("vi")), Language::En);
        assert_eq!(Language::resolve(LanguageSetting::Ja, Some("en")), Language::Ja);
        assert_eq!(Language::resolve(LanguageSetting::Auto, Some("ja")), Language::Ja);
        assert_eq!(Language::resolve(LanguageSetting::Auto, Some("vi-VN")), Language::Vi);
        assert_eq!(Language::resolve(LanguageSetting::Auto, Some("en-US")), Language::En);
        assert_eq!(Language::resolve(LanguageSetting::Auto, Some("fr-FR")), Language::En);
    }

    #[test]
    fn parses_language_codes_and_returns_non_empty_tables() {
        assert_eq!(LanguageSetting::from_code("auto"), LanguageSetting::Auto);
        assert_eq!(LanguageSetting::from_code("vi-VN"), LanguageSetting::Vi);
        assert_eq!(LanguageSetting::from_code("ja_JP"), LanguageSetting::Ja);
        assert_eq!(LanguageSetting::from_code("en"), LanguageSetting::En);

        for lang in [Language::Vi, Language::En, Language::Ja] {
            let s = strings(lang);
            assert!(!s.settings_title.is_empty());
            assert!(!s.files_title.is_empty());
            assert!(!s.update_install_restart.is_empty());
            assert!(!format_folder_import_preview(lang, 5, 2, 1).is_empty());
            assert!(!format_translated_count(lang, 3, 1).is_empty());
        }
    }
}
