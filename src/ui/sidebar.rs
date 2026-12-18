//! Left Room Sidebar with 2-Tab Switcher (`Nhóm` / `Người dùng`), Group Folder Tree First, and Priority Sections.
//!
//! Features:
//! - Compact Search input (`Tìm nhóm, người dùng...`, accent-insensitive)
//! - Full-width 2-Tab segmented switcher:
//!   - **Nhóm (`SidebarTab::Group`)**: Group rooms only:
//!     1. **Thư mục nhóm (`Group Folders`)** — AT THE VERY TOP FIRST: recursive multi-level folder &
//!        sub-folder tree (single compact `...` actions dropdown menu for `+` sub-folder / `↳` reparent / `✎` edit,
//!        vertical guide lines, aggregated TO & Unread badges,
//!        7-tier pinned/TO/unread sorting inside each folder, child sub-folders before direct rooms,
//!        descendant room deduplication, auto-expand on search). Categorized groups are strictly hidden
//!        from all outside sections below.
//!     2. **Đã ghim (`Pinned`)** — uncategorized pinned groups only
//!     3. **Chưa đọc (`Unread`)** — uncategorized unmuted groups with TO mentions or unread messages only
//!     4. **Chưa phân loại (`Uncategorized`)** / **Tất cả nhóm (`All Groups`)** — ALL remaining unpinned
//!        uncategorized groups are always shown below Folders -> Đã ghim -> Chưa đọc (never hidden by
//!        legacy `merge_uncategorized: false` configs)
//!   - **Người dùng (`SidebarTab::User`)**: Direct & My Chat rooms:
//!     1. **Đã ghim (`Pinned`)** -> 2. **Chưa đọc (`Unread`)** -> 3. **Tin nhắn trực tiếp** -> 4. collapsible **Người dùng khác**
//!   - Live per-tab unread count badge (red `mention_badge` if any unmuted room in the tab has TO mentions, else blue `unread_badge`)
//! - 4 Tab-scoped Status Filter Pills (`Tất cả`, `Chưa đọc`, `TO`, `Đã ghim`)
//! - Smart cross-tab search hint pill when searching finds matches in the other tab
//! - 100% Web Chatwork-faithful room rows: high-density single-line height (`30px` / `26px` compact),
//!   crisp `22px`/`18px` circular avatar from cached `image::Handle`, display-width-aware truncation
//!   with `Wrapping::None` + `.clip(true)` + full-name hover tooltip, 3px left accent indicator bar
//!   (active / TO danger / unread primary), subtle unread/TO row tinting, pin/mute/type cues, and badges.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use iced::widget::{
    button, column, container, image, row, rule, scrollable, space, text, text_input, tooltip,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Padding, Shadow};

use crate::domain::folders::{
    all_categorized_room_ids, build_tree, descendant_room_ids, sort_rooms_for_folder, FolderNode,
    RoomSortKey,
};
use crate::domain::i18n::{self, Language, LanguageSetting};
use crate::domain::mention::normalize_search;
use crate::ui::icons;
use crate::ui::state::{
    ContactItem, NativeAppState, RoomFilter, RoomItem, RoomType, SidebarTab, UiMessage,
};
use crate::ui::theme;

const TREE_INDENT_STEP_PX: f32 = 14.0;
const MAX_VISUAL_TREE_DEPTH: usize = 6;
const ROOM_PIN_BUTTON_WIDTH_PX: f32 = 22.0;

fn folder_row_height(compact: bool) -> f32 {
    if compact {
        26.0
    } else {
        28.0
    }
}

/// Returns `(row_height, avatar_size, font_px)` for a sidebar room row for an explicit UI mode.
/// Uses crisp integer font sizes (`12.0` / `13.0`) to avoid subpixel aliasing on Windows DX12.
fn room_row_metrics_for_mode(compact: bool, web_ui: bool) -> (f32, f32, f32) {
    if web_ui {
        if compact {
            (28.0, 20.0, 12.0)
        } else {
            (34.0, 26.0, 13.0)
        }
    } else if compact {
        (26.0, 18.0, 12.0)
    } else {
        (30.0, 22.0, 13.0)
    }
}

/// Returns `(row_height, avatar_size, font_px)` for a sidebar room row.
fn room_row_metrics(compact: bool) -> (f32, f32, f32) {
    room_row_metrics_for_mode(compact, theme::is_chatwork_web_ui_mode())
}

/// Sidebar TO mention pill style: iconic Chatwork Web teal (`tag_to_bg` / `tag_to_fg`) in
/// Chatwork Web 100% UI mode, classic `mention_badge` for all other themes.
fn sidebar_to_pill_style_for_palette(p: theme::ChatworkPalette, web_ui: bool) -> container::Style {
    if web_ui {
        container::Style {
            background: Some(Background::Color(p.tag_to_bg)),
            text_color: Some(p.tag_to_fg),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 10.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    } else {
        container::Style {
            background: Some(Background::Color(p.badge_mention)),
            text_color: Some(theme::contrast_text_for(p.badge_mention)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 10.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

fn sidebar_to_pill_style(theme_ref: &iced::Theme) -> container::Style {
    if theme::is_chatwork_web_ui_mode() {
        sidebar_to_pill_style_for_palette(theme::palette_from_theme(theme_ref), true)
    } else {
        theme::mention_badge(theme_ref)
    }
}

/// Resolves the 3px left indicator stripe color for a sidebar room row.
/// In Chatwork Web 100% UI mode, active rooms omit the separate 3px stripe because
/// `theme::sidebar_room_button_styled` draws live Maruni's full 4-sided 1px `#2E508E`/`#78A7FF` border.
fn room_left_indicator_color(
    is_active: bool,
    has_unmuted_mention: bool,
    has_unmuted_unread: bool,
    web_ui: bool,
    p: theme::ChatworkPalette,
) -> Option<Color> {
    if is_active {
        if web_ui {
            None
        } else {
            Some(p.accent_primary)
        }
    } else if has_unmuted_mention {
        if web_ui {
            Some(p.tag_to_bg)
        } else {
            Some(p.danger)
        }
    } else if has_unmuted_unread {
        if web_ui {
            Some(p.badge_unread)
        } else {
            Some(p.accent_primary)
        }
    } else {
        None
    }
}

/// Resolves pin icon color in the sidebar (`#2A477F` Light / `#86A9BB` Dark in Chatwork Web 100% mode).
fn sidebar_pin_icon_color(is_sticky: bool, web_ui: bool, p: theme::ChatworkPalette) -> Color {
    if web_ui {
        let base = if p.is_dark {
            theme::hex(0x86A9BB)
        } else {
            theme::hex(0x2A477F)
        };
        if is_sticky {
            base
        } else {
            Color { a: 0.65, ..base }
        }
    } else if is_sticky {
        p.accent_primary
    } else {
        p.text_muted
    }
}

/// Frameless, transparent button style for the sidebar room pin icon (zero box/fill/border in all states).
fn frameless_pin_button_style(
    pin_color: Color,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme_ref: &iced::Theme, _status: button::Status| button::Style {
        background: None,
        text_color: pin_color,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Returns `(row_height, avatar_size, font_px)` for an "Other Users" sidebar contact row.
fn other_user_row_metrics(compact: bool) -> (f32, f32, f32) {
    if compact {
        (26.0, 18.0, 12.0)
    } else {
        (28.0, 20.0, 12.0)
    }
}

const TAB_STATUS_FILTERS: &[RoomFilter] = &[
    RoomFilter::All,
    RoomFilter::Unread,
    RoomFilter::Mention,
    RoomFilter::Pinned,
];

fn resolve_language(state: &NativeAppState) -> Language {
    let setting = LanguageSetting::from_code(state.config.language.code());
    Language::resolve(setting, state.config.local_language.as_deref())
}

fn search_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tìm nhóm, người dùng...",
        Language::En => "Search groups, users...",
        Language::Ja => "グループ・ユーザーを検索...",
    }
}

fn tab_label(lang: Language, tab: SidebarTab) -> &'static str {
    match (lang, tab) {
        (Language::Vi, SidebarTab::Group) => "Nhóm",
        (Language::Vi, SidebarTab::User) => "Người dùng",
        (Language::En, SidebarTab::Group) => "Groups",
        (Language::En, SidebarTab::User) => "Users",
        (Language::Ja, SidebarTab::Group) => "グループ",
        (Language::Ja, SidebarTab::User) => "ユーザー",
    }
}

fn pinned_section_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đã ghim",
        Language::En => "Pinned",
        Language::Ja => "ピン留め",
    }
}

fn unread_section_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chưa đọc",
        Language::En => "Unread",
        Language::Ja => "未読",
    }
}

fn group_folders_section_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Thư mục nhóm",
        Language::En => "Group Folders",
        Language::Ja => "グループフォルダ",
    }
}

fn new_folder_tooltip(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tạo thư mục mới",
        Language::En => "New folder",
        Language::Ja => "新規フォルダ",
    }
}

fn folder_actions_tooltip(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tùy chọn thư mục",
        Language::En => "Folder actions",
        Language::Ja => "フォルダ操作",
    }
}

fn reparent_folder_tooltip(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đổi thư mục cha / sắp xếp",
        Language::En => "Change parent / reorder",
        Language::Ja => "親フォルダ変更・並び替え",
    }
}

fn edit_folder_tooltip(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Sửa thư mục & nhóm",
        Language::En => "Edit folder & groups",
        Language::Ja => "フォルダとグループを編集",
    }
}

fn all_groups_section_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tất cả nhóm",
        Language::En => "All Groups",
        Language::Ja => "すべてのグループ",
    }
}

fn direct_messages_section_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tin nhắn trực tiếp",
        Language::En => "Direct Messages",
        Language::Ja => "ダイレクトメッセージ",
    }
}

fn other_users_section_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Người dùng khác",
        Language::En => "Other Users",
        Language::Ja => "その他のユーザー",
    }
}

fn cross_tab_search_hint(lang: Language, other_tab: SidebarTab, count: usize) -> String {
    let target = tab_label(lang, other_tab);
    match lang {
        Language::Vi => format!("Tìm thấy {count} kết quả ở tab {target} →"),
        Language::En => format!(
            "Found {count} result{} in {target} tab →",
            if count == 1 { "" } else { "s" }
        ),
        Language::Ja => format!("{target}タブで{count}件見つかりました →"),
    }
}

/// Returns whether a room belongs to the given sidebar tab.
pub(crate) fn room_belongs_to_tab(room: &RoomItem, tab: SidebarTab) -> bool {
    match tab {
        SidebarTab::Group => room.room_type == RoomType::Group,
        SidebarTab::User => matches!(room.room_type, RoomType::Direct | RoomType::My),
    }
}

/// Normalize any legacy room-type filter variant cleanly to one of the 4 tab-universal filters.
fn effective_status_filter(filter: RoomFilter) -> RoomFilter {
    match filter {
        RoomFilter::Unread => RoomFilter::Unread,
        RoomFilter::Mention => RoomFilter::Mention,
        RoomFilter::Pinned => RoomFilter::Pinned,
        _ => RoomFilter::All,
    }
}

/// Compute `(unread_room_count, has_any_mention)` across unmuted rooms in `tab`.
pub(crate) fn tab_unread_badge_stats(rooms: &[&RoomItem], tab: SidebarTab) -> (usize, bool) {
    let mut unread_rooms = 0usize;
    let mut has_mention = false;
    for room in rooms {
        if !room_belongs_to_tab(room, tab) || room.is_muted {
            continue;
        }
        if room.mention_num > 0 {
            has_mention = true;
            unread_rooms += 1;
        } else if room.unread_num > 0 {
            unread_rooms += 1;
        }
    }
    (unread_rooms, has_mention)
}

/// Relative visual advance width of a single Unicode scalar value.
/// In monospace coding fonts, Latin characters have uniform `1.0` width while
/// CJK/fullwidth/emoji occupy ~1.85 units.
fn char_width_units(c: char, is_mono: bool) -> f32 {
    let cp = c as u32;
    if (0x1100..=0x115F).contains(&cp)
        || (0x2E80..=0xA4CF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFE10..=0xFE6F).contains(&cp)
        || (0xFF00..=0xFF60).contains(&cp)
        || (0x1F000..=0x3FFFF).contains(&cp)
    {
        1.85
    } else if is_mono {
        1.0
    } else if matches!(c, 'M' | 'W' | '@' | '%') {
        1.30
    } else if matches!(
        c,
        'i' | 'l' | 'I' | '1' | '.' | ',' | ':' | ';' | '!' | '|' | '\'' | ' ' | '-' | '/'
    ) {
        0.55
    } else {
        1.0
    }
}

/// Truncate a single-line string to fit `available_px` at `font_px` for an explicit mono/proportional mode.
fn truncate_for_px_with_mono(
    input: &str,
    available_px: f32,
    font_px: f32,
    is_mono: bool,
) -> (String, bool) {
    let single_line = input.replace(['\r', '\n'], " ");
    let trimmed = single_line.trim();
    let unit_px = (font_px * if is_mono { 0.61 } else { 0.56 }).max(5.0);
    let max_units = (available_px / unit_px).max(4.0);

    let total_units: f32 = trimmed.chars().map(|c| char_width_units(c, is_mono)).sum();
    if total_units <= max_units {
        return (trimmed.to_string(), false);
    }

    let budget = (max_units - 1.0).max(2.0);
    let mut acc = 0.0f32;
    let mut out = String::new();
    for ch in trimmed.chars() {
        let w = char_width_units(ch, is_mono);
        if acc + w > budget && !out.is_empty() {
            break;
        }
        out.push(ch);
        acc += w;
    }
    let cleaned = out.trim_end();
    (format!("{cleaned}…"), true)
}

/// Truncate a single-line string to fit `available_px` at `font_px`, returning `(text, truncated)`.
fn truncate_for_px(input: &str, available_px: f32, font_px: f32) -> (String, bool) {
    let is_mono = !theme::is_proportional_ui_font();
    truncate_for_px_with_mono(input, available_px, font_px, is_mono)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RoomTaskBadgeKind {
    MyTasks(u32),
}

/// Resolve the sidebar task badge to show for a room, if any.
/// Counts ONLY personal open tasks (`mytask_num > 0`); group-wide `task_num` is not shown as a sidebar badge.
fn room_task_badge(room: &RoomItem) -> Option<RoomTaskBadgeKind> {
    if room.mytask_num > 0 {
        Some(RoomTaskBadgeKind::MyTasks(room.mytask_num))
    } else {
        None
    }
}

/// Accurate horizontal width (px) of a compact sidebar badge pill in `Cascadia Mono`,
/// including horizontal pill padding (`[1, 5]` = 10px) and optional `9.5px` icon + `2px` gap.
fn badge_pill_width_px(char_len: usize, has_icon: bool) -> f32 {
    let glyph_px = (char_len as f32) * 6.3;
    let icon_px = if has_icon { 11.5 } else { 0.0 };
    (glyph_px + icon_px + 10.0).ceil()
}

/// Estimated horizontal pixel width (including 4px row spacing) reserved for a sidebar task badge.
fn room_task_badge_width_px(badge: RoomTaskBadgeKind) -> f32 {
    let RoomTaskBadgeKind::MyTasks(count) = badge;
    badge_pill_width_px(format_count(count).len(), true) + 4.0
}

fn task_badge_tooltip(lang: Language, badge: RoomTaskBadgeKind) -> String {
    let RoomTaskBadgeKind::MyTasks(mine) = badge;
    match lang {
        Language::Vi => format!("{mine} task của tôi chưa xong"),
        Language::En => format!(
            "{mine} open task{} assigned to you",
            if mine == 1 { "" } else { "s" }
        ),
        Language::Ja => format!("自分の未完了タスク {mine}件"),
    }
}

fn scheduled_badge_width_px(count: usize) -> f32 {
    let c = count.min(u32::MAX as usize) as u32;
    badge_pill_width_px(format_count(c).len(), true) + 4.0
}

fn scheduled_badge_tooltip(lang: Language, count: usize) -> String {
    match lang {
        Language::Vi => format!("{count} tin nhắn hẹn giờ"),
        Language::En => format!(
            "{count} scheduled message{}",
            if count == 1 { "" } else { "s" }
        ),
        Language::Ja => format!("予約送信 {count}件"),
    }
}

/// Build compact Chatwork Web notification pill texts `(mention_pill, unread_pill)`.
/// When both mentions and unreads are present, pairs compact `"TO"` + `format_count(unread)`
/// so two wide numeric pills never collide or clip.
fn notification_pill_texts(mention_num: u32, unread_num: u32) -> (Option<String>, Option<String>) {
    match (mention_num > 0, unread_num > 0) {
        (true, true) => (Some("TO".to_string()), Some(format_count(unread_num))),
        (true, false) => {
            let to_text = if mention_num > 1 {
                format!("TO {}", format_count(mention_num))
            } else {
                "TO".to_string()
            };
            (Some(to_text), None)
        }
        (false, true) => (None, Some(format_count(unread_num))),
        (false, false) => (None, None),
    }
}

/// Exact horizontal width (px) of folder notification pills including spacing between pills.
fn folder_notification_badges_px(subtree_mentions: u32, subtree_unread: u32) -> f32 {
    let (to_text, unread_text) = notification_pill_texts(subtree_mentions, subtree_unread);
    let mut px = 0.0f32;
    let mut count = 0usize;
    if let Some(ref t) = to_text {
        px += badge_pill_width_px(t.chars().count(), false);
        count += 1;
    }
    if let Some(ref u) = unread_text {
        px += badge_pill_width_px(u.chars().count(), false);
        count += 1;
    }
    if count > 1 {
        px += 3.0;
    }
    if count > 0 {
        px += 5.0; // gap between folder_name_el and badge_cluster
    }
    px
}

/// Horizontal pixel budget for a folder or sub-folder title after accounting for indentation,
/// chevron + folder icons, single `...` menu button, padding, and notification badges.
fn folder_name_available_px(sidebar_width: f32, indent_px: f32, badge_px: f32) -> f32 {
    (sidebar_width - indent_px - 76.0 - badge_px).max(40.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct TabButtonLayout {
    show_icon: bool,
    font_px: f32,
    spacing: f32,
    h_pad: f32,
    tab_width_px: f32,
    estimated_content_px: f32,
}

/// Compute responsive icon/font sizing for a 2-tab switcher button so localized labels
/// (`Nhóm` / `Người dùng`) + `99+` badges NEVER clip or overflow at `200px..480px` sidebar widths.
fn compute_tab_button_layout(
    tab: SidebarTab,
    lang: Language,
    unread_count: usize,
    sidebar_width: f32,
) -> TabButtonLayout {
    let tab_width_px = ((sidebar_width - 23.0) / 2.0).max(76.0);
    let label = tab_label(lang, tab);
    let is_mono = !theme::is_proportional_ui_font();
    let label_units: f32 = label.chars().map(|c| char_width_units(c, is_mono)).sum();
    let badge_px = if unread_count > 0 {
        let count_u32 = unread_count.min(u32::MAX as usize) as u32;
        badge_pill_width_px(format_count(count_u32).len(), false)
    } else {
        0.0
    };

    let show_icon = !(unread_count > 0 && tab_width_px < 126.0);
    let mut font_px = 11.0f32;
    let mut spacing = 4.0f32;
    let mut h_pad = 4.0f32;

    let estimate = |icon: bool, fpx: f32, sp: f32, hp: f32| -> f32 {
        let unit_px = fpx * if is_mono { 0.61 } else { 0.56 };
        let text_w = label_units * unit_px;
        let icon_w = if icon { 12.0 + sp } else { 0.0 };
        let badge_w = if badge_px > 0.0 { sp + badge_px } else { 0.0 };
        icon_w + text_w + badge_w + (hp * 2.0)
    };

    let mut est = estimate(show_icon, font_px, spacing, h_pad);
    if est > tab_width_px {
        font_px = 10.0;
        spacing = 3.0;
        h_pad = 3.0;
        est = estimate(show_icon, font_px, spacing, h_pad);
    }
    if est > tab_width_px {
        font_px = 9.5;
        spacing = 2.0;
        h_pad = 2.0;
        est = estimate(show_icon, font_px, spacing, h_pad);
    }

    TabButtonLayout {
        show_icon,
        font_px,
        spacing,
        h_pad,
        tab_width_px,
        estimated_content_px: est,
    }
}

#[derive(Debug, Clone, PartialEq)]
struct RoomRowBadgePlan {
    show_muted: bool,
    task_badge: Option<RoomTaskBadgeKind>,
    scheduled_count: usize,
    mention_pill: Option<String>,
    unread_pill: Option<String>,
    total_badges_px: f32,
    badge_count: usize,
    hidden_secondary_note: Option<String>,
}

/// Plan which badges render on a room row with accurate `Cascadia Mono` widths and a priority
/// space guard: when unread/mention notifications are present on a narrow or deeply-indented
/// row, secondary badges (`MyTasks` / `scheduled`) yield if showing them would shrink the room
/// title budget below `56px` so notification pills never break or clip.
#[allow(clippy::too_many_arguments)]
fn plan_room_row_badges(
    sidebar_width: f32,
    indent_px: f32,
    avatar_size: f32,
    is_muted: bool,
    mention_num: u32,
    unread_num: u32,
    task_badge: Option<RoomTaskBadgeKind>,
    scheduled_count: usize,
    lang: Language,
) -> RoomRowBadgePlan {
    const MIN_NAME_WITH_SECONDARY_PX: f32 = 56.0;
    let has_notifications = mention_num > 0 || unread_num > 0;
    let (mention_pill, unread_pill) = notification_pill_texts(mention_num, unread_num);

    let mut total_badges_px = 0.0f32;
    let mut badge_count = 0usize;

    if is_muted {
        total_badges_px += 11.0;
        badge_count += 1;
    }
    if let Some(ref t) = mention_pill {
        if badge_count > 0 {
            total_badges_px += 4.0;
        }
        total_badges_px += badge_pill_width_px(t.chars().count(), false);
        badge_count += 1;
    }
    if let Some(ref u) = unread_pill {
        if badge_count > 0 {
            total_badges_px += 4.0;
        }
        total_badges_px += badge_pill_width_px(u.chars().count(), false);
        badge_count += 1;
    }

    let mut hidden_notes: Vec<String> = Vec::new();
    let mut kept_task_badge: Option<RoomTaskBadgeKind> = None;
    let mut kept_scheduled_count: usize = 0;

    let try_add_secondary = |extra_w: f32, current_px: f32, current_cnt: usize| -> bool {
        if !has_notifications {
            return true;
        }
        let next_px = current_px + extra_w + if current_cnt > 0 { 4.0 } else { 0.0 };
        let avail = room_name_available_px(sidebar_width, indent_px, avatar_size, next_px);
        avail >= MIN_NAME_WITH_SECONDARY_PX
    };

    // Priority order for secondary badges: MyTasks -> Scheduled
    if let Some(tb @ RoomTaskBadgeKind::MyTasks(_)) = task_badge {
        let w = room_task_badge_width_px(tb) - 4.0;
        if try_add_secondary(w, total_badges_px, badge_count) {
            if badge_count > 0 {
                total_badges_px += 4.0;
            }
            total_badges_px += w;
            badge_count += 1;
            kept_task_badge = Some(tb);
        } else {
            hidden_notes.push(task_badge_tooltip(lang, tb));
        }
    }

    if scheduled_count > 0 {
        let w = scheduled_badge_width_px(scheduled_count) - 4.0;
        if try_add_secondary(w, total_badges_px, badge_count) {
            if badge_count > 0 {
                total_badges_px += 4.0;
            }
            total_badges_px += w;
            badge_count += 1;
            kept_scheduled_count = scheduled_count;
        } else {
            hidden_notes.push(scheduled_badge_tooltip(lang, scheduled_count));
        }
    }

    let hidden_secondary_note = if hidden_notes.is_empty() {
        None
    } else {
        Some(hidden_notes.join(" · "))
    };

    RoomRowBadgePlan {
        show_muted: is_muted,
        task_badge: kept_task_badge,
        scheduled_count: kept_scheduled_count,
        mention_pill,
        unread_pill,
        total_badges_px,
        badge_count,
        hidden_secondary_note,
    }
}

fn room_pin_tooltip(s: &'static i18n::Strings, sticky: bool) -> &'static str {
    if sticky {
        s.unpin_room
    } else {
        s.pin_room
    }
}

/// Compute horizontal pixel budget available for the room title after accounting for
/// tree indentation, avatar, right-side badges, sibling Pin/Unpin button (`22px`), and chrome.
fn room_name_available_px(
    sidebar_width: f32,
    indent_px: f32,
    avatar_size: f32,
    badges_px: f32,
) -> f32 {
    (sidebar_width - indent_px - avatar_size - badges_px - ROOM_PIN_BUTTON_WIDTH_PX - 44.0)
        .max(40.0)
}

fn format_count(count: u32) -> String {
    if count > 99 {
        "99+".to_string()
    } else {
        count.to_string()
    }
}

/// Resolve a human-readable room name matching Web Chatwork conventions,
/// falling back cleanly for Direct Chats and My Chat when server `n` is empty.
fn resolve_room_display_name(
    state: &NativeAppState,
    room: &RoomItem,
    s: &i18n::Strings,
) -> String {
    let cleaned = room.name.replace(['\r', '\n'], " ");
    let trimmed = cleaned.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    match room.room_type {
        RoomType::My => s.my_chat.to_string(),
        RoomType::Direct => {
            let my_id = state.my_account_id();
            let partner_id = room
                .direct_partner_id
                .or_else(|| room.member_ids.iter().copied().find(|&id| id != my_id));
            if let Some(pid) = partner_id {
                state.resolve_account_name(pid)
            } else {
                format!("Direct #{}", room.room_id)
            }
        }
        RoomType::Group => format!("Room #{}", room.room_id),
    }
}

/// Resolve room avatar URL, falling back to `state.resolve_account_avatar_url(...)`
/// (which checks `my_profile`, `known_accounts`, `room_members`, and `contacts`) whenever
/// `room.icon_url` is blank.
fn resolve_room_avatar_url<'a>(
    state: &'a NativeAppState,
    room: &'a RoomItem,
) -> std::borrow::Cow<'a, str> {
    let trimmed = room.icon_url.trim();
    if !trimmed.is_empty() {
        return std::borrow::Cow::Borrowed(trimmed);
    }
    match room.room_type {
        RoomType::My => {
            let my_id = state.my_account_id();
            if my_id > 0 {
                std::borrow::Cow::Owned(state.resolve_account_avatar_url(my_id))
            } else {
                std::borrow::Cow::Borrowed(
                    state
                        .my_profile
                        .as_ref()
                        .map(|p| p.avatar_url.trim())
                        .unwrap_or(""),
                )
            }
        }
        RoomType::Direct => {
            let my_id = state.my_account_id();
            let partner_id = room
                .direct_partner_id
                .or_else(|| room.member_ids.iter().copied().find(|&id| id != my_id));
            if let Some(pid) = partner_id {
                std::borrow::Cow::Owned(state.resolve_account_avatar_url(pid))
            } else {
                std::borrow::Cow::Borrowed("")
            }
        }
        RoomType::Group => std::borrow::Cow::Borrowed(""),
    }
}

fn room_matches_status_and_search(
    state: &NativeAppState,
    room: &RoomItem,
    status_filter: RoomFilter,
    norm_query: &str,
    s: &i18n::Strings,
) -> bool {
    let filter_ok = match effective_status_filter(status_filter) {
        RoomFilter::All => true,
        RoomFilter::Unread => room.unread_num > 0,
        RoomFilter::Mention => room.mention_num > 0,
        RoomFilter::Pinned => room.sticky,
        _ => true,
    };
    if !filter_ok {
        return false;
    }
    if norm_query.is_empty() {
        return true;
    }
    let display_name = resolve_room_display_name(state, room, s);
    let norm_name = normalize_search(&display_name);
    norm_query
        .split_whitespace()
        .all(|tok| norm_name.contains(tok))
}

fn sort_room_refs<'a>(rooms: Vec<&'a RoomItem>) -> Vec<&'a RoomItem> {
    let mut seen = HashSet::with_capacity(rooms.len());
    let mut by_id: HashMap<u64, &'a RoomItem> = HashMap::with_capacity(rooms.len());
    let mut keys: Vec<RoomSortKey> = Vec::with_capacity(rooms.len());

    for room in rooms {
        if seen.insert(room.room_id) {
            by_id.insert(room.room_id, room);
            keys.push(RoomSortKey {
                room_id: room.room_id,
                sticky: room.sticky,
                is_muted: room.is_muted,
                mention_num: room.mention_num,
                unread_num: room.unread_num,
                last_update_time: room.last_update_time,
                server_index: room.server_index,
            });
        }
    }

    sort_rooms_for_folder(keys)
        .into_iter()
        .filter_map(|id| by_id.get(&id).copied())
        .collect()
}

/// Builds `depth` fixed-width vertical tree guide slots (`14px` each) with a crisp 1px rail.
fn tree_guide_rails<'a>(depth: usize, row_height: f32) -> Element<'a, UiMessage> {
    let clamped = depth.min(MAX_VISUAL_TREE_DEPTH);
    if clamped == 0 {
        return space().width(0).height(0).into();
    }
    let mut rails = row![].spacing(0).align_y(Alignment::Center);
    for _ in 0..clamped {
        let rail = container(
            container(space().width(1).height(Length::Fixed(row_height)))
                .width(Length::Fixed(1.0))
                .height(Length::Fixed(row_height))
                .style(theme::folder_tree_guide),
        )
        .padding(Padding {
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
            left: 6.0,
        })
        .width(Length::Fixed(TREE_INDENT_STEP_PX))
        .height(Length::Fixed(row_height));
        rails = rails.push(rail);
    }
    rails.into()
}

/// Collect aggregated `(matching_group_count, unmuted_unread_sum, unmuted_mention_sum)` across
/// a folder node and all its descendant sub-folders (restricted to `RoomType::Group`).
fn group_folder_subtree_stats(
    state: &NativeAppState,
    node: &FolderNode,
    group_room_map: &HashMap<u64, &RoomItem>,
    status_filter: RoomFilter,
    norm_query: &str,
    s: &i18n::Strings,
) -> (usize, u32, u32) {
    fn collect_ids(node: &FolderNode, out: &mut HashSet<u64>) {
        out.extend(node.room_ids.iter().copied());
        for child in &node.children {
            collect_ids(child, out);
        }
    }
    let mut all_ids = HashSet::new();
    collect_ids(node, &mut all_ids);

    let mut count = 0usize;
    let mut unread = 0u32;
    let mut mentions = 0u32;
    for id in all_ids {
        if let Some(room) = group_room_map.get(&id) {
            if room_matches_status_and_search(state, room, status_filter, norm_query, s) {
                count += 1;
                if !room.is_muted {
                    unread = unread.saturating_add(room.unread_num);
                    mentions = mentions.saturating_add(room.mention_num);
                }
            }
        }
    }
    (count, unread, mentions)
}

/// Partition matching `RoomType::Group` rooms inside a folder tree:
/// returns `(direct_rooms_for_node, uncategorized_group_rooms_for_tree)` helpers for clean rendering & testing.
fn direct_groups_in_folder<'a>(
    state: &'a NativeAppState,
    node: &FolderNode,
    group_room_map: &HashMap<u64, &'a RoomItem>,
    status_filter: RoomFilter,
    norm_query: &str,
    s: &i18n::Strings,
) -> Vec<&'a RoomItem> {
    let descendant_ids = descendant_room_ids(node);
    let direct: Vec<&'a RoomItem> = node
        .room_ids
        .iter()
        .filter(|id| !descendant_ids.contains(id))
        .filter_map(|id| group_room_map.get(id).copied())
        .filter(|r| room_matches_status_and_search(state, r, status_filter, norm_query, s))
        .collect();
    sort_room_refs(direct)
}

/// Partition matching rooms into `(pinned, unread, other)` sorted by 7-tier priority.
/// Any room present in `exclude_ids` (e.g., categorized groups in `SidebarTab::Group`)
/// is strictly omitted from all three partitions.
fn partition_rooms_priority<'a>(
    matched_rooms: &[&'a RoomItem],
    exclude_ids: &HashSet<u64>,
) -> (Vec<&'a RoomItem>, Vec<&'a RoomItem>, Vec<&'a RoomItem>) {
    let mut pinned_raw = Vec::new();
    let mut unread_raw = Vec::new();
    let mut other_raw = Vec::new();

    for room in matched_rooms {
        if exclude_ids.contains(&room.room_id) {
            continue;
        }
        if room.sticky {
            pinned_raw.push(*room);
        } else if !room.is_muted && (room.mention_num > 0 || room.unread_num > 0) {
            unread_raw.push(*room);
        } else {
            other_raw.push(*room);
        }
    }

    (
        sort_room_refs(pinned_raw),
        sort_room_refs(unread_raw),
        sort_room_refs(other_raw),
    )
}

/// Partition ONLY uncategorized matching `RoomType::Group` rooms for the sections below the
/// Group Folder Tree (`pinned`, `unread`, `remaining`). Groups belonging to ANY folder in `tree`
/// are strictly excluded from all three outside partitions so they are never duplicated.
fn partition_group_outside_sections<'a>(
    tree: &[FolderNode],
    matched_groups: &[&'a RoomItem],
) -> (Vec<&'a RoomItem>, Vec<&'a RoomItem>, Vec<&'a RoomItem>) {
    let categorized_ids = all_categorized_room_ids(tree);
    partition_rooms_priority(matched_groups, &categorized_ids)
}

/// Determine the section title for remaining unpinned/read uncategorized groups below
/// the Group Folder Tree (`"Chưa phân loại"` when folders exist, `"Tất cả nhóm"` otherwise).
/// Always displays whenever `!uncat_rest.is_empty()` regardless of legacy
/// `folder_prefs.merge_uncategorized = false` persisted in older `config.json` files.
fn uncategorized_rest_section(
    effective_tree: &[FolderNode],
    uncat_rest: &[&RoomItem],
    lang: Language,
    s: &'static i18n::Strings,
) -> Option<&'static str> {
    if uncat_rest.is_empty() {
        None
    } else if effective_tree.is_empty() {
        Some(all_groups_section_label(lang))
    } else {
        Some(s.uncategorized_chats)
    }
}

/// Collect contacts who do NOT already have a Direct chat room in `state.rooms`
/// (excluding `my_account_id`), deduplicated and accent-insensitively filtered.
fn collect_other_users<'a>(state: &'a NativeAppState, norm_query: &str) -> Vec<&'a ContactItem> {
    let my_id = state.my_account_id();
    let mut direct_partner_ids: HashSet<u64> = HashSet::new();
    let mut existing_room_ids: HashSet<u64> = HashSet::with_capacity(state.rooms.len());

    for room in &state.rooms {
        existing_room_ids.insert(room.room_id);
        if room.room_type == RoomType::Direct {
            if let Some(pid) = room.direct_partner_id {
                direct_partner_ids.insert(pid);
            }
            if room.member_ids.len() <= 2 {
                for &mid in &room.member_ids {
                    if mid != my_id {
                        direct_partner_ids.insert(mid);
                    }
                }
            }
        }
    }

    let query_tokens: Vec<&str> = norm_query.split_whitespace().collect();
    let mut seen_accounts = HashSet::new();
    let mut out: Vec<(&'a ContactItem, String)> = Vec::new();

    for contact in &state.contacts {
        if contact.account_id == 0 || contact.account_id == my_id {
            continue;
        }
        if direct_partner_ids.contains(&contact.account_id) {
            continue;
        }
        if let Some(rid) = contact.room_id {
            if existing_room_ids.contains(&rid) {
                continue;
            }
        }
        if !seen_accounts.insert(contact.account_id) {
            continue;
        }

        let norm_name = normalize_search(&contact.name);
        if !query_tokens.is_empty() {
            let norm_haystack = format!(
                "{} {} {}",
                norm_name,
                normalize_search(&contact.chatwork_id),
                normalize_search(&contact.organization_name)
            );
            if !query_tokens.iter().all(|tok| norm_haystack.contains(tok)) {
                continue;
            }
        }
        out.push((contact, norm_name));
    }

    out.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then_with(|| a.0.account_id.cmp(&b.0.account_id))
    });
    out.into_iter().map(|(c, _)| c).collect()
}

/// Returns `true` when all whitespace-delimited search tokens appear in the accent-folded folder name.
fn folder_name_matches_query(folder_name: &str, norm_query: &str) -> bool {
    if norm_query.is_empty() {
        return false;
    }
    let norm_name = normalize_search(folder_name);
    norm_query
        .split_whitespace()
        .all(|tok| norm_name.contains(tok))
}

/// Count matching search results in the opposite tab (including `Other Users` when checking `User` tab
/// and folder names when checking `Group` tab).
fn count_other_tab_search_matches(
    state: &NativeAppState,
    unique_rooms: &[&RoomItem],
    other_tab: SidebarTab,
    status_filter: RoomFilter,
    norm_query: &str,
    s: &i18n::Strings,
) -> usize {
    if norm_query.is_empty() {
        return 0;
    }
    let room_hits = unique_rooms
        .iter()
        .filter(|r| room_belongs_to_tab(r, other_tab))
        .filter(|r| room_matches_status_and_search(state, r, status_filter, norm_query, s))
        .count();
    let folder_hits = if other_tab == SidebarTab::Group {
        state
            .categories
            .iter()
            .filter(|c| folder_name_matches_query(&c.name, norm_query))
            .count()
    } else {
        0
    };
    let contact_hits = if other_tab == SidebarTab::User {
        collect_other_users(state, norm_query).len()
    } else {
        0
    };
    room_hits + folder_hits + contact_hits
}

/// Renders one half of the 2-tab Group / User segmented switcher.
fn render_sidebar_tab_button<'a>(
    tab: SidebarTab,
    is_active: bool,
    lang: Language,
    unread_count: usize,
    has_mention: bool,
    sidebar_width: f32,
    p: theme::ChatworkPalette,
) -> Element<'a, UiMessage> {
    let layout = compute_tab_button_layout(tab, lang, unread_count, sidebar_width);
    let icon_handle = match tab {
        SidebarTab::Group => icons::group(),
        SidebarTab::User => icons::user(),
    };
    let fg = if is_active {
        p.accent_primary
    } else {
        p.text_secondary
    };

    let mut label_row = row![].spacing(layout.spacing).align_y(Alignment::Center);
    if layout.show_icon {
        label_row = label_row.push(icons::icon(icon_handle, 12.0, fg));
    }
    label_row = label_row.push(
        container(
            text(tab_label(lang, tab))
                .size(layout.font_px)
                .font(if is_active {
                    theme::font_bold()
                } else {
                    theme::font_semibold()
                })
                .color(fg)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Shrink)
        .clip(true),
    );

    if unread_count > 0 {
        let count_u32 = unread_count.min(u32::MAX as usize) as u32;
        label_row = label_row.push(
            container(
                text(format_count(count_u32))
                    .size(9.5)
                    .font(theme::font_bold())
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Shrink)
            .padding([1, 5])
            .style(if has_mention {
                theme::mention_badge
            } else {
                theme::unread_badge
            }),
        );
    }

    let bottom_indicator = container(space().width(Length::Fill).height(2)).style(
        move |_: &iced::Theme| container::Style {
            background: if is_active {
                Some(Background::Color(p.accent_primary))
            } else {
                None
            },
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 2.0.into(),
            },
            snap: true,
            ..Default::default()
        },
    );

    let tab_content = column![
        container(label_row.width(Length::Shrink))
            .width(Length::Fill)
            .padding([5.0, layout.h_pad])
            .center_x(Length::Fill)
            .clip(true),
        bottom_indicator,
    ]
    .spacing(0)
    .width(Length::Fill);

    button(tab_content)
        .padding(0)
        .width(Length::FillPortion(1))
        .style(move |theme_ref: &iced::Theme, status: button::Status| {
            let pal = theme::palette_from_theme(theme_ref);
            let bg = if is_active {
                Some(Background::Color(pal.accent_soft))
            } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                Some(Background::Color(pal.sidebar_item_hover))
            } else {
                None
            };
            button::Style {
                background: bg,
                text_color: if is_active {
                    pal.accent_primary
                } else {
                    pal.text_secondary
                },
                border: Border {
                    color: if is_active {
                        if theme::is_chatwork_web_ui_mode() {
                            Color {
                                a: 0.35,
                                ..pal.accent_primary
                            }
                        } else {
                            theme::hex_alpha(
                                if pal.is_dark { 0x3B9AD9 } else { 0x006A9C },
                                0.32,
                            )
                        }
                    } else {
                        Color::TRANSPARENT
                    },
                    width: if is_active { 1.0 } else { 0.0 },
                    radius: if theme::is_chatwork_web_ui_mode() {
                        4.0.into()
                    } else {
                        5.0.into()
                    },
                },
                shadow: Shadow::default(),
                snap: true,
            }
        })
        .on_press(UiMessage::SetSidebarTab(tab))
        .into()
}

/// Renders a crisp priority section header bar with icon, localized title, and count pill.
fn render_section_header<'a>(
    icon_handle: iced::widget::svg::Handle,
    icon_color: Color,
    title: &'static str,
    count: usize,
    extra_badge: Option<Element<'a, UiMessage>>,
    text_secondary: Color,
    top_pad: f32,
) -> Element<'a, UiMessage> {
    let mut header_row = row![
        icons::icon(icon_handle, 12.0, icon_color),
        container(
            text(title)
                .size(11)
                .font(theme::font_semibold())
                .color(text_secondary)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Shrink)
        .clip(true),
    ]
    .spacing(5)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if let Some(badge) = extra_badge {
        header_row = header_row.push(badge);
    }

    header_row = header_row.push(space::horizontal()).push(
        container(
            text(count.to_string())
                .size(9.5)
                .font(theme::font_semibold())
                .wrapping(text::Wrapping::None),
        )
        .width(Length::Shrink)
        .padding([1, 5])
        .style(theme::muted_badge),
    );

    container(header_row)
        .padding(Padding {
            top: top_pad,
            right: 6.0,
            bottom: 4.0,
            left: 6.0,
        })
        .width(Length::Fill)
        .into()
}

/// Recursively renders a Group folder branch (child sub-folders FIRST, then direct Group rooms).
#[allow(clippy::too_many_arguments)]
fn render_folder_branch<'a>(
    state: &'a NativeAppState,
    node: &FolderNode,
    depth: usize,
    group_room_map: &HashMap<u64, &'a RoomItem>,
    status_filter: RoomFilter,
    norm_query: &str,
    filter_active: bool,
    compact: bool,
    lang: Language,
    s: &'static i18n::Strings,
) -> Vec<Element<'a, UiMessage>> {
    let p = theme::palette(state.is_dark());
    let folder_self_matches = folder_name_matches_query(&node.name, norm_query);
    let effective_child_query = if folder_self_matches { "" } else { norm_query };
    let (subtree_count, subtree_unread, subtree_mentions) = group_folder_subtree_stats(
        state,
        node,
        group_room_map,
        status_filter,
        effective_child_query,
        s,
    );

    // Hide empty branches when actively searching or status-filtering (keep folders whose own name matches)
    if filter_active
        && subtree_count == 0
        && !(folder_self_matches && status_filter == RoomFilter::All)
    {
        return Vec::new();
    }

    let is_collapsed = !filter_active && state.folder_prefs().collapsed.contains(&node.id);
    let indent_px = (depth.min(MAX_VISUAL_TREE_DEPTH) as f32) * TREE_INDENT_STEP_PX;
    let folder_row_h = folder_row_height(compact);

    let chevron_icon = if is_collapsed {
        icons::chevron_right()
    } else {
        icons::chevron_down()
    };
    let folder_icon = if is_collapsed {
        icons::folder()
    } else {
        icons::folder_open()
    };

    let (to_pill_text, unread_pill_text) =
        notification_pill_texts(subtree_mentions, subtree_unread);
    let badge_px = folder_notification_badges_px(subtree_mentions, subtree_unread);
    let folder_avail_px =
        folder_name_available_px(state.effective_sidebar_width(), indent_px, badge_px);
    let (folder_label, folder_truncated) = truncate_for_px(&node.name, folder_avail_px, 12.0);

    let folder_name_el = container(
        text(folder_label)
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
    )
    .width(Length::Fill)
    .clip(true);

    let mut header_left = row![
        icons::icon(chevron_icon, 12.0, p.text_secondary),
        icons::icon(folder_icon, 13.0, p.accent_primary),
        folder_name_el,
    ]
    .spacing(5)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    // Aggregated TO & Unread notification pills ONLY (no grey group-count badge clutter)
    if to_pill_text.is_some() || unread_pill_text.is_some() {
        let mut badge_cluster = row![]
            .spacing(3)
            .align_y(Alignment::Center)
            .width(Length::Shrink);
        if let Some(to_text) = to_pill_text {
            badge_cluster = badge_cluster.push(
                container(
                    text(to_text)
                        .size(9.0)
                        .font(theme::font_bold())
                        .wrapping(text::Wrapping::None),
                )
                .width(Length::Shrink)
                .padding([1, 4])
                .style(sidebar_to_pill_style),
            );
        }
        if let Some(unread_text) = unread_pill_text {
            badge_cluster = badge_cluster.push(
                container(
                    text(unread_text)
                        .size(9.5)
                        .font(theme::font_bold())
                        .wrapping(text::Wrapping::None),
                )
                .width(Length::Shrink)
                .padding([1, 5])
                .style(theme::unread_badge),
            );
        }
        header_left = header_left.push(badge_cluster);
    }

    let raw_toggle_btn = button(header_left)
        .padding([1, 5])
        .width(Length::Fill)
        .height(Length::Fixed(folder_row_h - 2.0))
        .style(theme::folder_row_button)
        .on_press(UiMessage::ToggleFolderCollapse(node.id.clone()));

    let toggle_el: Element<'a, UiMessage> = if folder_truncated {
        tooltip(
            raw_toggle_btn,
            container(
                text(node.name.clone())
                    .size(11)
                    .font(theme::active_ui_font())
                    .shaping(text::Shaping::Advanced),
            )
            .padding([4, 8])
            .style(theme::tooltip_box),
            tooltip::Position::Right,
        )
        .delay(Duration::from_millis(450))
        .into()
    } else {
        raw_toggle_btn.into()
    };

    // Single compact `...` button toggling the folder actions dropdown menu
    let is_menu_open = state.open_folder_menu_id.as_deref() == Some(node.id.as_str());
    let more_btn = tooltip(
        button(
            container(icons::icon(
                icons::more_horizontal(),
                13.0,
                if is_menu_open {
                    p.accent_primary
                } else {
                    p.text_secondary
                },
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .padding(0)
        .width(Length::Fixed(24.0))
        .height(Length::Fixed((folder_row_h - 4.0).max(20.0)))
        .style(theme::toolbar_button(is_menu_open))
        .on_press(UiMessage::ToggleFolderMenu(Some(node.id.clone()))),
        container(
            text(folder_actions_tooltip(lang))
                .size(11)
                .font(theme::active_ui_font())
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Top,
    )
    .delay(Duration::from_millis(350));

    let folder_header_row = row![
        tree_guide_rails(depth, folder_row_h),
        row![toggle_el, more_btn]
            .spacing(2)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    ]
    .spacing(0)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fixed(folder_row_h));

    let mut out: Vec<Element<'a, UiMessage>> = vec![folder_header_row.into()];

    if is_menu_open {
        let menu_item = |icon_handle: iced::widget::svg::Handle,
                         icon_color: Color,
                         label: &'a str,
                         msg: UiMessage|
         -> Element<'a, UiMessage> {
            button(
                row![
                    icons::icon(icon_handle, 12.0, icon_color),
                    text(label)
                        .size(12)
                        .font(theme::active_ui_font())
                        .color(p.text_primary)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(7)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .padding([4, 8])
            .width(Length::Fill)
            .style(theme::ghost_button)
            .on_press(msg)
            .into()
        };

        let menu_card = container(
            column![
                menu_item(
                    icons::folder_plus(),
                    p.accent_primary,
                    s.add_subfolder,
                    UiMessage::OpenCreateSubfolder {
                        parent_id: node.id.clone(),
                    },
                ),
                menu_item(
                    icons::reparent(),
                    p.text_secondary,
                    reparent_folder_tooltip(lang),
                    UiMessage::OpenReparentFolder {
                        folder_id: node.id.clone(),
                    },
                ),
                menu_item(
                    icons::edit(),
                    p.text_secondary,
                    edit_folder_tooltip(lang),
                    UiMessage::OpenEditFolder {
                        folder_id: node.id.clone(),
                    },
                ),
            ]
            .spacing(1)
            .width(Length::Fill),
        )
        .padding([4, 4])
        .width(Length::Fill)
        .style(theme::card);

        let menu_indent = (indent_px + 12.0).min(72.0);
        out.push(
            container(menu_card)
                .padding(Padding {
                    top: 2.0,
                    right: 4.0,
                    bottom: 4.0,
                    left: menu_indent,
                })
                .width(Length::Fill)
                .into(),
        );
    }

    if !is_collapsed {
        let mut has_visible_children = false;

        // Child sub-folders render FIRST at depth + 1 (exact THK Folder Tree parity)
        for child in &node.children {
            let child_rows = render_folder_branch(
                state,
                child,
                depth + 1,
                group_room_map,
                status_filter,
                effective_child_query,
                filter_active,
                compact,
                lang,
                s,
            );
            if !child_rows.is_empty() {
                has_visible_children = true;
                out.extend(child_rows);
            }
        }

        // Direct matching Group rooms (deduplicated against descendant sub-folders)
        let sorted_direct = direct_groups_in_folder(
            state,
            node,
            group_room_map,
            status_filter,
            effective_child_query,
            s,
        );
        for room in sorted_direct {
            has_visible_children = true;
            out.push(render_room_row(state, room, depth + 1, compact, s));
        }

        if !has_visible_children && !filter_active {
            let empty_h = 26.0f32;
            out.push(
                row![
                    tree_guide_rails(depth + 1, empty_h),
                    container(
                        text(s.no_rooms_found)
                            .size(11)
                            .font(theme::active_ui_font())
                            .color(p.text_muted)
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced),
                    )
                    .padding([0, 8])
                    .center_y(Length::Fixed(empty_h))
                    .width(Length::Fill)
                    .clip(true),
                ]
                .spacing(0)
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .height(Length::Fixed(empty_h))
                .into(),
            );
        }
    }

    out
}

/// Append `📌 Đã ghim` and `🔔 Chưa đọc` sections into `list_col`, updating section flags.
#[allow(clippy::too_many_arguments)]
fn push_pinned_and_unread_sections<'a>(
    mut list_col: iced::widget::Column<'a, UiMessage>,
    state: &'a NativeAppState,
    pinned_rooms: Vec<&'a RoomItem>,
    unread_rooms: Vec<&'a RoomItem>,
    compact: bool,
    lang: Language,
    s: &'static i18n::Strings,
    p: theme::ChatworkPalette,
    rendered_any: &mut bool,
    has_prev_section: &mut bool,
) -> iced::widget::Column<'a, UiMessage> {
    if !pinned_rooms.is_empty() {
        *rendered_any = true;
        if *has_prev_section {
            list_col = list_col.push(
                container(rule::horizontal(1).style(theme::subtle_rule)).padding([5, 4]),
            );
        }
        list_col = list_col.push(render_section_header(
            icons::pin_filled(),
            sidebar_pin_icon_color(true, theme::is_chatwork_web_ui_mode(), p),
            pinned_section_label(lang),
            pinned_rooms.len(),
            None,
            p.text_secondary,
            4.0,
        ));
        for room in pinned_rooms {
            list_col = list_col.push(render_room_row(state, room, 0, compact, s));
        }
        *has_prev_section = true;
    }

    if !unread_rooms.is_empty() {
        *rendered_any = true;
        if *has_prev_section {
            list_col = list_col.push(
                container(rule::horizontal(1).style(theme::subtle_rule)).padding([4, 4]),
            );
        }
        let section_mentions: u32 = unread_rooms
            .iter()
            .fold(0u32, |acc, r| acc.saturating_add(r.mention_num));
        let to_badge = if section_mentions > 0 {
            Some(
                container(
                    text(format!("TO {}", format_count(section_mentions)))
                        .size(9.5)
                        .font(theme::font_bold())
                        .wrapping(text::Wrapping::None),
                )
                .width(Length::Shrink)
                .padding([1, 5])
                .style(sidebar_to_pill_style)
                .into(),
            )
        } else {
            None
        };
        list_col = list_col.push(render_section_header(
            icons::bell(),
            if section_mentions > 0 {
                p.badge_mention
            } else {
                p.badge_unread
            },
            unread_section_label(lang),
            unread_rooms.len(),
            to_badge,
            p.text_secondary,
            4.0,
        ));
        for room in unread_rooms {
            list_col = list_col.push(render_room_row(state, room, 0, compact, s));
        }
        *has_prev_section = true;
    }

    list_col
}

/// Renders the resizable left room sidebar (`sidebar_width`, default 260px).
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let lang = resolve_language(state);
    let s = i18n::strings(lang);
    let compact = state.config.compact_mode;
    let active_tab = state.sidebar_tab;
    let status_filter = effective_status_filter(state.room_filter);
    let norm_query = normalize_search(state.sidebar_search.trim());
    let has_search = !norm_query.is_empty();
    let filter_active = has_search || status_filter != RoomFilter::All;

    // Deduplicate rooms by room_id while preserving order
    let mut unique_rooms: Vec<&'a RoomItem> = Vec::with_capacity(state.rooms.len());
    let mut seen_room_ids: HashSet<u64> = HashSet::with_capacity(state.rooms.len());
    for room in &state.rooms {
        if seen_room_ids.insert(room.room_id) {
            unique_rooms.push(room);
        }
    }

    // Per-tab unread & mention badge stats
    let (group_unread_cnt, group_has_mention) =
        tab_unread_badge_stats(&unique_rooms, SidebarTab::Group);
    let (user_unread_cnt, user_has_mention) =
        tab_unread_badge_stats(&unique_rooms, SidebarTab::User);

    // 1. Search Input
    let mut search_row = row![
        text_input(search_placeholder(lang), &state.sidebar_search)
            .on_input(UiMessage::SidebarSearchChanged)
            .font(theme::active_ui_font())
            .padding([5, 9])
            .size(12)
            .width(Length::Fill)
            .style(theme::search_input),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if !state.sidebar_search.is_empty() {
        search_row = search_row.push(
            button(icons::icon(icons::close(), 13.0, p.text_secondary))
                .padding([5, 6])
                .style(theme::ghost_button)
                .on_press(UiMessage::SidebarSearchChanged(String::new())),
        );
    }

    // 2. Full-Width 2-Tab Segmented Switcher (`Nhóm` | `Người dùng`)
    let effective_sb_w = state.effective_sidebar_width();
    let tab_bar = container(
        row![
            render_sidebar_tab_button(
                SidebarTab::Group,
                active_tab == SidebarTab::Group,
                lang,
                group_unread_cnt,
                group_has_mention,
                effective_sb_w,
                p,
            ),
            render_sidebar_tab_button(
                SidebarTab::User,
                active_tab == SidebarTab::User,
                lang,
                user_unread_cnt,
                user_has_mention,
                effective_sb_w,
                p,
            ),
        ]
        .spacing(3)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(2)
    .width(Length::Fill)
    .style(theme::subtle_card);

    // 3. 4 Status Filter Pills scoped to the active tab (`Tất cả`, `Chưa đọc`, `TO`, `Đã ghim`)
    let tab_rooms: Vec<&'a RoomItem> = unique_rooms
        .iter()
        .copied()
        .filter(|r| room_belongs_to_tab(r, active_tab))
        .collect();

    let tab_unread_count = tab_rooms
        .iter()
        .filter(|r| !r.is_muted && r.unread_num > 0)
        .count();
    let tab_mention_count = tab_rooms
        .iter()
        .filter(|r| !r.is_muted && r.mention_num > 0)
        .count();

    let mut filter_pills = row![].spacing(4);
    for &filter in TAB_STATUS_FILTERS {
        let active = status_filter == filter;
        let label = match filter {
            RoomFilter::All => s.filter_all.to_string(),
            RoomFilter::Unread => {
                if tab_unread_count > 0 {
                    format!("{} ({tab_unread_count})", s.filter_unread)
                } else {
                    s.filter_unread.to_string()
                }
            }
            RoomFilter::Mention => {
                if tab_mention_count > 0 {
                    format!("{} ({tab_mention_count})", s.filter_to)
                } else {
                    s.filter_to.to_string()
                }
            }
            RoomFilter::Pinned => s.filter_pinned.to_string(),
            _ => s.filter_all.to_string(),
        };
        filter_pills = filter_pills.push(
            button(
                text(label)
                    .size(10.5)
                    .font(theme::active_ui_font())
                    .color(if active {
                        p.text_on_accent
                    } else {
                        p.text_secondary
                    })
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([2, 7])
            .style(theme::filter_pill_button(active))
            .on_press(UiMessage::SetRoomFilter(filter)),
        );
    }

    let top_controls = container(
        column![search_row, tab_bar, filter_pills.wrap().vertical_spacing(4)]
            .spacing(6)
            .padding(Padding::from([8, 8]))
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .style(theme::sidebar_header_bar);

    // 4. Filter matching rooms in the active tab
    let matched_rooms: Vec<&'a RoomItem> = tab_rooms
        .iter()
        .copied()
        .filter(|r| room_matches_status_and_search(state, r, status_filter, &norm_query, s))
        .collect();

    let mut list_col = column![].spacing(0).padding([4, 5]).width(Length::Fill);
    let mut rendered_any = false;
    let mut has_prev_section = false;

    match active_tab {
        SidebarTab::Group => {
            // Section 1 (Group tab — VERY TOP FIRST): 📁 Thư mục nhóm (Multi-level Folder Tree)
            let fallback_tree: Vec<FolderNode> =
                if state.folder_tree.is_empty() && !state.categories.is_empty() {
                    build_tree(
                        &state.categories,
                        &state.folder_prefs().parents,
                        &state.folder_prefs().order,
                    )
                } else {
                    Vec::new()
                };
            let effective_tree: &[FolderNode] = if !state.folder_tree.is_empty() {
                &state.folder_tree
            } else {
                &fallback_tree
            };

            let group_room_map: HashMap<u64, &'a RoomItem> =
                tab_rooms.iter().map(|r| (r.room_id, *r)).collect();

            let mut folder_elements: Vec<Element<'a, UiMessage>> = Vec::new();
            for node in effective_tree {
                folder_elements.extend(render_folder_branch(
                    state,
                    node,
                    0,
                    &group_room_map,
                    status_filter,
                    &norm_query,
                    filter_active,
                    compact,
                    lang,
                    s,
                ));
            }

            let show_folder_header = !filter_active || !folder_elements.is_empty();
            if show_folder_header {
                let create_root_folder_btn = tooltip(
                    button(icons::icon(icons::plus(), 12.0, p.accent_primary))
                        .padding([3, 5])
                        .style(theme::ghost_button)
                        .on_press(UiMessage::OpenCreateSubfolder {
                            parent_id: String::new(),
                        }),
                    container(
                        text(new_folder_tooltip(lang))
                            .size(11)
                            .font(theme::active_ui_font())
                            .shaping(text::Shaping::Advanced),
                    )
                    .padding([4, 8])
                    .style(theme::tooltip_box),
                    tooltip::Position::Right,
                );

                let folder_header = row![
                    icons::icon(icons::folder(), 12.0, p.accent_primary),
                    text(group_folders_section_label(lang))
                        .size(11)
                        .font(theme::font_semibold())
                        .color(p.text_secondary)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced),
                    space::horizontal(),
                    create_root_folder_btn,
                ]
                .spacing(5)
                .align_y(Alignment::Center)
                .width(Length::Fill);

                list_col = list_col.push(
                    container(folder_header)
                        .padding(Padding {
                            top: 4.0,
                            right: 4.0,
                            bottom: 4.0,
                            left: 6.0,
                        })
                        .width(Length::Fill),
                );

                if !folder_elements.is_empty() {
                    rendered_any = true;
                    for el in folder_elements {
                        list_col = list_col.push(el);
                    }
                }
                has_prev_section = true;
            }

            // Below Folder Tree: strictly ONLY uncategorized groups (`!categorized_ids.contains`),
            // cleanly partitioned into 📌 Đã ghim -> 🔔 Chưa đọc -> 💬 Chưa phân loại / Tất cả nhóm
            let (uncat_pinned, uncat_unread, uncat_rest) =
                partition_group_outside_sections(effective_tree, &matched_rooms);

            list_col = push_pinned_and_unread_sections(
                list_col,
                state,
                uncat_pinned,
                uncat_unread,
                compact,
                lang,
                s,
                p,
                &mut rendered_any,
                &mut has_prev_section,
            );

            if let Some(section_title) =
                uncategorized_rest_section(effective_tree, &uncat_rest, lang, s)
            {
                rendered_any = true;
                if has_prev_section {
                    list_col = list_col.push(
                        container(rule::horizontal(1).style(theme::subtle_rule)).padding([6, 4]),
                    );
                }
                list_col = list_col.push(render_section_header(
                    icons::group(),
                    p.text_secondary,
                    section_title,
                    uncat_rest.len(),
                    None,
                    p.text_secondary,
                    4.0,
                ));
                for room in uncat_rest {
                    list_col = list_col.push(render_room_row(state, room, 0, compact, s));
                }
            }
        }
        SidebarTab::User => {
            // User tab intact: 📌 Đã ghim -> 🔔 Chưa đọc -> 💬 Tin nhắn trực tiếp -> 👥 Người dùng khác
            let empty_exclude = HashSet::new();
            let (pinned_users, unread_users, regular_users) =
                partition_rooms_priority(&matched_rooms, &empty_exclude);

            list_col = push_pinned_and_unread_sections(
                list_col,
                state,
                pinned_users,
                unread_users,
                compact,
                lang,
                s,
                p,
                &mut rendered_any,
                &mut has_prev_section,
            );

            // Section 3 (User tab): 💬 Tin nhắn trực tiếp (remaining Direct & My Chat rooms)
            if !regular_users.is_empty() {
                rendered_any = true;
                if has_prev_section {
                    list_col = list_col.push(
                        container(rule::horizontal(1).style(theme::subtle_rule)).padding([4, 4]),
                    );
                }
                list_col = list_col.push(render_section_header(
                    icons::my_chat(),
                    p.text_secondary,
                    direct_messages_section_label(lang),
                    regular_users.len(),
                    None,
                    p.text_secondary,
                    4.0,
                ));
                for room in regular_users {
                    list_col = list_col.push(render_room_row(state, room, 0, compact, s));
                }
                has_prev_section = true;
            }

            // Section 4 (User tab): 👥 Người dùng khác (Other Users — collapsible contact directory)
            let show_other_users_section = status_filter == RoomFilter::All || has_search;
            let other_users = if show_other_users_section {
                collect_other_users(state, &norm_query)
            } else {
                Vec::new()
            };

            if !other_users.is_empty() {
                rendered_any = true;
                if has_prev_section {
                    list_col = list_col.push(
                        container(rule::horizontal(1).style(theme::subtle_rule)).padding([6, 4]),
                    );
                }
                let is_collapsed = !has_search && state.sidebar_other_users_collapsed;
                let chevron = if is_collapsed {
                    icons::chevron_right()
                } else {
                    icons::chevron_down()
                };

                let users_header = button(
                    row![
                        icons::icon(chevron, 12.0, p.text_secondary),
                        icons::icon(icons::contacts(), 12.0, p.text_secondary),
                        text(other_users_section_label(lang))
                            .size(11)
                            .font(theme::font_semibold())
                            .color(p.text_secondary)
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced),
                        space::horizontal(),
                        container(
                            text(other_users.len().to_string())
                                .size(10)
                                .font(theme::active_ui_font())
                                .wrapping(text::Wrapping::None),
                        )
                        .padding([1, 6])
                        .style(theme::muted_badge),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                )
                .padding([4, 6])
                .width(Length::Fill)
                .style(theme::ghost_button)
                .on_press(UiMessage::ToggleSidebarOtherUsers);

                list_col = list_col.push(users_header);

                if !is_collapsed {
                    for contact in other_users {
                        list_col = list_col.push(render_other_user_row(state, contact, compact));
                    }
                }
            }
        }
    }

    if !rendered_any {
        list_col = list_col.push(
            container(
                column![
                    icons::icon(icons::search(), 20.0, p.text_muted),
                    text(s.no_rooms_found)
                        .size(12)
                        .font(theme::active_ui_font())
                        .color(p.text_muted)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(6)
                .align_x(Alignment::Center),
            )
            .padding([24, 12])
            .center_x(Length::Fill),
        );
    }

    // Smart Cross-Tab Search Hint when searching finds matches in the other tab
    if has_search {
        let other_tab = match active_tab {
            SidebarTab::Group => SidebarTab::User,
            SidebarTab::User => SidebarTab::Group,
        };
        let other_matches = count_other_tab_search_matches(
            state,
            &unique_rooms,
            other_tab,
            status_filter,
            &norm_query,
            s,
        );
        if other_matches > 0 {
            let hint_label = cross_tab_search_hint(lang, other_tab, other_matches);
            let hint_icon = match other_tab {
                SidebarTab::Group => icons::group(),
                SidebarTab::User => icons::user(),
            };
            list_col = list_col.push(
                container(
                    button(
                        row![
                            icons::icon(hint_icon, 12.0, p.accent_primary),
                            text(hint_label)
                                .size(11)
                                .font(theme::font_semibold())
                                .color(p.accent_primary)
                                .shaping(text::Shaping::Advanced),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding([6, 10])
                    .width(Length::Fill)
                    .style(theme::toolbar_button(true))
                    .on_press(UiMessage::SetSidebarTab(other_tab)),
                )
                .padding([8, 4])
                .width(Length::Fill),
            );
        }
    }

    let scroll_list = scrollable(list_col)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .width(Length::Fill)
        .height(Length::Fill);

    let web_ui = theme::is_chatwork_web_ui_mode();
    let header_divider = rule::horizontal(1).style(if web_ui {
        theme::hr_rule
    } else {
        theme::subtle_rule
    });

    container(
        column![
            top_controls,
            header_divider,
            scroll_list,
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fixed(state.effective_sidebar_width()))
    .height(Length::Fill)
    .style(theme::sidebar_panel)
    .into()
}

/// Renders a single Web Chatwork-faithful room row with priority unread/TO highlighting,
/// optional vertical tree branch guides (`indent_depth > 0`), 3px left accent indicator bar,
/// circular avatar, non-wrapping truncated title, and badges.
fn render_room_row<'a>(
    state: &'a NativeAppState,
    room: &'a RoomItem,
    indent_depth: usize,
    compact: bool,
    s: &'static i18n::Strings,
) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let web_ui = theme::is_chatwork_web_ui_mode();
    let is_active = state.active_room_id == Some(room.room_id);
    let has_unmuted_mention = !room.is_muted && room.mention_num > 0;
    let has_unmuted_unread = !room.is_muted && room.unread_num > 0;
    let has_any_unread = room.unread_num > 0 || room.mention_num > 0;
    let (row_height, avatar_size, font_px) = room_row_metrics(compact);
    let indent_px = (indent_depth.min(MAX_VISUAL_TREE_DEPTH) as f32) * TREE_INDENT_STEP_PX;

    let display_name = resolve_room_display_name(state, room, s);
    let avatar_url = resolve_room_avatar_url(state, room);

    // Circular avatar (pre-masked smooth analytical AA circle from media_cache)
    let avatar: Element<'a, UiMessage> =
        if let Some(handle) = state.media_handle(avatar_url.as_ref()) {
        image(handle.clone())
            .width(Length::Fixed(avatar_size))
            .height(Length::Fixed(avatar_size))
            .content_fit(ContentFit::Cover)
            .filter_method(image::FilterMethod::Linear)
            .into()
    } else if room.room_type == RoomType::My {
        container(icons::icon(
            icons::my_chat(),
            avatar_size * 0.54,
            p.text_on_accent,
        ))
        .width(Length::Fixed(avatar_size))
        .height(Length::Fixed(avatar_size))
        .center_x(Length::Fixed(avatar_size))
        .center_y(Length::Fixed(avatar_size))
        .style(theme::avatar_circle(p.accent_primary))
        .into()
    } else {
        container(
            text(theme::initials(&display_name))
                .size((avatar_size * 0.42).max(8.5))
                .font(theme::font_bold())
                .wrapping(text::Wrapping::None),
        )
        .width(Length::Fixed(avatar_size))
        .height(Length::Fixed(avatar_size))
        .center_x(Length::Fixed(avatar_size))
        .center_y(Length::Fixed(avatar_size))
        .style(theme::avatar_circle(theme::avatar_color(room.room_id)))
        .into()
    };

    // Right-side status cues & badges (clickable Pin/Unpin is rendered as a sibling button outside `raw_btn`)
    let lang = resolve_language(state);
    let effective_sb_w = state.effective_sidebar_width();
    let badge_plan = plan_room_row_badges(
        effective_sb_w,
        indent_px,
        avatar_size,
        room.is_muted,
        room.mention_num,
        room.unread_num,
        room_task_badge(room),
        state.pending_scheduled_count_for_room(room.room_id),
        lang,
    );

    let mut badges = row![]
        .spacing(4)
        .align_y(Alignment::Center)
        .width(Length::Shrink);

    if badge_plan.show_muted {
        badges = badges.push(icons::icon(icons::bell_off(), 11.0, p.text_muted));
    }
    if let Some(tb @ RoomTaskBadgeKind::MyTasks(count)) = badge_plan.task_badge {
        let fg = p.tag_to_fg;
        let pill_content = row![
            icons::icon(icons::check(), 9.5, fg),
            text(format_count(count))
                .size(9.5)
                .font(theme::font_bold())
                .color(fg)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(2)
        .align_y(Alignment::Center);

        let pill = container(pill_content)
            .width(Length::Shrink)
            .padding([1, 5])
            .style(move |theme_ref: &iced::Theme| {
                let pal = theme::palette_from_theme(theme_ref);
                container::Style {
                    background: Some(Background::Color(pal.tag_to_bg)),
                    text_color: Some(pal.tag_to_fg),
                    border: Border {
                        color: pal.quick_leave_border,
                        width: 1.0,
                        radius: 10.0.into(),
                    },
                    shadow: Shadow::default(),
                    snap: true,
                }
            });

        let tip = task_badge_tooltip(lang, tb);
        badges = badges.push(
            tooltip(
                pill,
                container(
                    text(tip)
                        .size(11)
                        .font(theme::active_ui_font())
                        .shaping(text::Shaping::Advanced),
                )
                .padding([4, 8])
                .style(theme::tooltip_box),
                tooltip::Position::Top,
            )
            .delay(Duration::from_millis(350)),
        );
    }
    if badge_plan.scheduled_count > 0 {
        let count_u32 = badge_plan.scheduled_count.min(u32::MAX as usize) as u32;
        let pill_content = row![
            icons::icon(icons::clock(), 9.5, p.tag_reply_fg),
            text(format_count(count_u32))
                .size(9.5)
                .font(theme::font_bold())
                .color(p.tag_reply_fg)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(2)
        .align_y(Alignment::Center);

        let pill = container(pill_content)
            .width(Length::Shrink)
            .padding([1, 5])
            .style(move |theme_ref: &iced::Theme| {
                let pal = theme::palette_from_theme(theme_ref);
                container::Style {
                    background: Some(Background::Color(pal.tag_reply_bg)),
                    text_color: Some(pal.tag_reply_fg),
                    border: Border {
                        color: pal.border_subtle,
                        width: 1.0,
                        radius: 10.0.into(),
                    },
                    shadow: Shadow::default(),
                    snap: true,
                }
            });

        let tip = scheduled_badge_tooltip(lang, badge_plan.scheduled_count);
        badges = badges.push(
            tooltip(
                pill,
                container(
                    text(tip)
                        .size(11)
                        .font(theme::active_ui_font())
                        .shaping(text::Shaping::Advanced),
                )
                .padding([4, 8])
                .style(theme::tooltip_box),
                tooltip::Position::Top,
            )
            .delay(Duration::from_millis(350)),
        );
    }
    if let Some(to_text) = badge_plan.mention_pill {
        badges = badges.push(
            container(
                text(to_text)
                    .size(9.5)
                    .font(theme::font_bold())
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Shrink)
            .padding([1, 5])
            .style(sidebar_to_pill_style),
        );
    }
    if let Some(unread_text) = badge_plan.unread_pill {
        badges = badges.push(
            container(
                text(unread_text)
                    .size(9.5)
                    .font(theme::font_bold())
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Shrink)
            .padding([1, 5])
            .style(if room.is_muted {
                theme::muted_badge
            } else {
                theme::unread_badge
            }),
        );
    }

    let badge_gap_px = if badge_plan.badge_count > 0 { 7.0 } else { 0.0 };
    let available_name_px = room_name_available_px(
        effective_sb_w,
        indent_px,
        avatar_size,
        badge_plan.total_badges_px + badge_gap_px,
    );
    let (short_name, was_truncated) = truncate_for_px(&display_name, available_name_px, font_px);

    let name_widget = container(
        text(short_name)
            .size(font_px)
            .font(if has_unmuted_mention || has_unmuted_unread || is_active {
                theme::font_bold()
            } else if has_any_unread {
                theme::font_semibold()
            } else {
                theme::active_ui_font()
            })
            .color(if is_active && web_ui {
                if p.is_dark {
                    theme::hex(0xFFFFFF)
                } else {
                    theme::hex(0x000000)
                }
            } else if room.is_muted && !is_active {
                p.text_secondary
            } else {
                p.text_primary
            })
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
    )
    .width(Length::Fill)
    .clip(true);

    // Crisp 3px left accent indicator bar:
    // Web UI mode: active omits the separate 3px bar (4-sided 1px #2E508E/#78A7FF border from theme),
    // unmuted TO -> teal | unmuted unread -> mistgray
    // Standard themes: active -> accent_primary | unmuted TO -> danger | unmuted unread -> accent_primary
    let left_bar_color = room_left_indicator_color(
        is_active,
        has_unmuted_mention,
        has_unmuted_unread,
        web_ui,
        p,
    );
    let indicator_h = if web_ui {
        (row_height - 4.0).max(18.0)
    } else if compact {
        14.0
    } else {
        18.0
    };

    let active_bar = container(space().width(3).height(Length::Fixed(indicator_h))).style(
        move |_: &iced::Theme| container::Style {
            background: left_bar_color.map(Background::Color),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: if web_ui { 1.5.into() } else { 2.0.into() },
            },
            snap: true,
            ..Default::default()
        },
    );

    let mut row_content = row![active_bar, avatar, name_widget]
        .spacing(7)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fill);
    if badge_plan.badge_count > 0 {
        row_content = row_content.push(badges);
    }

    let raw_btn = button(row_content)
        .padding(Padding {
            top: 0.0,
            right: 5.0,
            bottom: 0.0,
            left: 2.0,
        })
        .width(Length::Fill)
        .height(Length::Fixed(row_height))
        .style(theme::sidebar_room_button_styled(
            is_active,
            has_unmuted_unread,
            has_unmuted_mention,
        ))
        .on_press(UiMessage::SelectRoom(room.room_id));

    let btn_el: Element<'a, UiMessage> = if was_truncated || badge_plan.hidden_secondary_note.is_some()
    {
        let tip_text = match badge_plan.hidden_secondary_note {
            Some(note) => format!("{display_name} · {note}"),
            None => display_name,
        };
        tooltip(
            raw_btn,
            container(
                text(tip_text)
                    .size(11)
                    .font(theme::active_ui_font())
                    .shaping(text::Shaping::Advanced),
            )
            .padding([4, 8])
            .style(theme::tooltip_box),
            tooltip::Position::Right,
        )
        .delay(Duration::from_millis(450))
        .into()
    } else {
        raw_btn.into()
    };

    // Real clickable sibling Pin/Unpin icon (frameless: solid filled when pinned, hollow outline when unpinned)
    let pin_icon = if room.sticky {
        icons::pin_filled()
    } else {
        icons::pin()
    };
    let pin_color = sidebar_pin_icon_color(room.sticky, web_ui, p);
    let pin_btn = button(
        container(icons::icon(pin_icon, 11.5, pin_color))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .padding(0)
    .width(Length::Fixed(ROOM_PIN_BUTTON_WIDTH_PX))
    .height(Length::Fixed(ROOM_PIN_BUTTON_WIDTH_PX))
    .style(frameless_pin_button_style(pin_color))
    .on_press(UiMessage::ToggleRoomPin(room.room_id));

    let pin_btn_el: Element<'a, UiMessage> = tooltip(
        pin_btn,
        container(
            text(room_pin_tooltip(s, room.sticky))
                .size(11)
                .font(theme::active_ui_font())
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Top,
    )
    .delay(Duration::from_millis(350))
    .into();

    let mut full_row = row![]
        .spacing(0)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fixed(row_height));
    if indent_depth > 0 {
        full_row = full_row.push(tree_guide_rails(indent_depth, row_height));
    }
    full_row
        .push(btn_el)
        .push(space().width(2))
        .push(pin_btn_el)
        .into()
}

/// Renders a single contact row in the collapsible "Other Users" sidebar section.
fn render_other_user_row<'a>(
    state: &'a NativeAppState,
    contact: &'a ContactItem,
    compact: bool,
) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let (row_height, avatar_size, font_px) = other_user_row_metrics(compact);

    let display_name = if contact.name.trim().is_empty() {
        format!("User #{}", contact.account_id)
    } else {
        contact.name.trim().to_string()
    };

    let other_avatar_url: std::borrow::Cow<'_, str> = if !contact.avatar_url.trim().is_empty() {
        std::borrow::Cow::Borrowed(contact.avatar_url.trim())
    } else {
        std::borrow::Cow::Owned(state.resolve_account_avatar_url(contact.account_id))
    };
    let avatar: Element<'a, UiMessage> =
        if let Some(handle) = state.media_handle(other_avatar_url.as_ref()) {
            image(handle.clone())
                .width(Length::Fixed(avatar_size))
                .height(Length::Fixed(avatar_size))
                .content_fit(ContentFit::Cover)
                .filter_method(image::FilterMethod::Linear)
                .into()
        } else {
            container(
                text(theme::initials(&display_name))
                    .size((avatar_size * 0.42).max(8.5))
                    .font(theme::font_bold())
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Fixed(avatar_size))
            .height(Length::Fixed(avatar_size))
            .center_x(Length::Fixed(avatar_size))
            .center_y(Length::Fixed(avatar_size))
            .style(theme::avatar_circle(theme::avatar_color(
                contact.account_id,
            )))
            .into()
        };

    let available_px = (state.effective_sidebar_width() - avatar_size - 56.0).max(44.0);
    let (short_name, was_truncated) = truncate_for_px(&display_name, available_px, font_px);

    let name_el = container(
        text(short_name)
            .size(font_px)
            .font(theme::active_ui_font())
            .color(p.text_primary)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
    )
    .width(Length::Fill)
    .clip(true);

    let row_content = row![
        space().width(3).height(1),
        avatar,
        name_el,
        icons::icon(icons::user(), 11.0, p.text_muted),
    ]
    .spacing(7)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fill);

    let raw_btn = button(row_content)
        .padding(Padding {
            top: 0.0,
            right: 7.0,
            bottom: 0.0,
            left: 2.0,
        })
        .width(Length::Fill)
        .height(Length::Fixed(row_height))
        .style(theme::sidebar_room_button_styled(false, false, false))
        .on_press(UiMessage::OpenOrStartDirectChat(contact.account_id));

    let has_meta = !contact.chatwork_id.trim().is_empty()
        || !contact.organization_name.trim().is_empty();

    if was_truncated || has_meta {
        let mut tip_lines = vec![display_name];
        if !contact.chatwork_id.trim().is_empty() {
            tip_lines.push(format!("@{}", contact.chatwork_id.trim()));
        }
        if !contact.organization_name.trim().is_empty() {
            tip_lines.push(contact.organization_name.trim().to_string());
        }
        tooltip(
            raw_btn,
            container(
                text(tip_lines.join(" · "))
                    .size(11)
                    .font(theme::active_ui_font())
                    .shaping(text::Shaping::Advanced),
            )
            .padding([4, 8])
            .style(theme::tooltip_box),
            tooltip::Position::Right,
        )
        .delay(Duration::from_millis(400))
        .into()
    } else {
        raw_btn.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::domain::folders::CategoryRecord;
    use crate::ui::state::UserProfile;

    #[test]
    fn truncates_cjk_and_vietnamese_cleanly_without_splitting_utf8() {
        let (short_jp, trunc_jp) = truncate_for_px("開発プロジェクト総合連絡ルーム", 90.0, 13.0);
        assert!(trunc_jp);
        assert!(short_jp.ends_with('…'));

        let (short_vi, trunc_vi) = truncate_for_px("Phòng họp nhóm", 200.0, 13.0);
        assert!(!trunc_vi);
        assert_eq!(short_vi, "Phòng họp nhóm");

        let (clean_nl, _) = truncate_for_px("Line 1\nLine 2", 200.0, 13.0);
        assert_eq!(clean_nl, "Line 1 Line 2");
    }

    #[test]
    fn resolves_fallback_names_for_direct_and_my_chat() {
        let mut state = NativeAppState::new(AppConfig::default());
        state.contacts.push(ContactItem {
            account_id: 42,
            name: "Nguyễn Văn A".to_string(),
            avatar_url: "https://appdata.chatwork.com/avatar/42.rsz.png".to_string(),
            ..Default::default()
        });
        let s = i18n::strings(Language::Vi);

        let dm = RoomItem {
            room_id: 100,
            room_type: RoomType::Direct,
            direct_partner_id: Some(42),
            ..Default::default()
        };
        assert_eq!(resolve_room_display_name(&state, &dm, s), "Nguyễn Văn A");
        assert_eq!(
            resolve_room_avatar_url(&state, &dm).as_ref(),
            "https://appdata.chatwork.com/avatar/42.rsz.png"
        );

        // Non-contact Direct partner resolved from known_accounts even when icon_url is whitespace
        state.known_accounts.insert(
            77,
            ContactItem {
                account_id: 77,
                name: "Sato Kenji".to_string(),
                avatar_url: "https://appdata.chatwork.com/avatar/77.rsz.png".to_string(),
                ..Default::default()
            },
        );
        let dm_known = RoomItem {
            room_id: 102,
            room_type: RoomType::Direct,
            icon_url: "   ".to_string(),
            direct_partner_id: Some(77),
            ..Default::default()
        };
        assert_eq!(
            resolve_room_avatar_url(&state, &dm_known).as_ref(),
            "https://appdata.chatwork.com/avatar/77.rsz.png"
        );

        let my = RoomItem {
            room_id: 101,
            room_type: RoomType::My,
            ..Default::default()
        };
        assert_eq!(resolve_room_display_name(&state, &my, s), s.my_chat);
    }

    #[test]
    fn sorts_rooms_into_pinned_to_unread_muted_and_read_priority_tiers() {
        let read_old = RoomItem {
            room_id: 1,
            last_update_time: 100,
            server_index: 0,
            ..Default::default()
        };
        let read_new = RoomItem {
            room_id: 2,
            last_update_time: 500,
            server_index: 1,
            ..Default::default()
        };
        let muted_unread = RoomItem {
            room_id: 3,
            is_muted: true,
            unread_num: 4,
            last_update_time: 600,
            server_index: 2,
            ..Default::default()
        };
        let unread_old = RoomItem {
            room_id: 4,
            unread_num: 2,
            last_update_time: 200,
            server_index: 3,
            ..Default::default()
        };
        let unread_new = RoomItem {
            room_id: 5,
            unread_num: 1,
            last_update_time: 700,
            server_index: 4,
            ..Default::default()
        };
        let mention = RoomItem {
            room_id: 6,
            mention_num: 1,
            unread_num: 1,
            last_update_time: 300,
            server_index: 5,
            ..Default::default()
        };
        let pinned_read = RoomItem {
            room_id: 7,
            sticky: true,
            last_update_time: 150,
            server_index: 6,
            ..Default::default()
        };
        let pinned_unread = RoomItem {
            room_id: 8,
            sticky: true,
            unread_num: 3,
            last_update_time: 250,
            server_index: 7,
            ..Default::default()
        };
        let pinned_mention = RoomItem {
            room_id: 9,
            sticky: true,
            mention_num: 2,
            unread_num: 2,
            last_update_time: 120,
            server_index: 8,
            ..Default::default()
        };

        let sorted = sort_room_refs(vec![
            &read_old,
            &read_new,
            &muted_unread,
            &unread_old,
            &unread_new,
            &mention,
            &pinned_read,
            &pinned_unread,
            &pinned_mention,
            &unread_new, // duplicate must be dropped
        ]);
        let ids: Vec<u64> = sorted.into_iter().map(|r| r.room_id).collect();
        assert_eq!(ids, vec![9, 8, 7, 6, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn other_users_deduplicates_self_existing_direct_chats_and_filters_accent_insensitively() {
        let mut state = NativeAppState::new(AppConfig::default());
        state.my_profile = Some(UserProfile {
            account_id: 1,
            name: "Me".into(),
            ..Default::default()
        });
        state.rooms.push(RoomItem {
            room_id: 500,
            room_type: RoomType::Direct,
            direct_partner_id: Some(10),
            member_ids: vec![1, 10],
            ..Default::default()
        });
        state.rooms.push(RoomItem {
            room_id: 501,
            room_type: RoomType::Direct,
            member_ids: vec![1, 11],
            ..Default::default()
        });
        state.contacts = vec![
            ContactItem {
                account_id: 1,
                name: "Me".into(),
                ..Default::default()
            },
            ContactItem {
                account_id: 10,
                name: "Existing Direct A".into(),
                room_id: Some(500),
                ..Default::default()
            },
            ContactItem {
                account_id: 11,
                name: "Existing Direct B".into(),
                ..Default::default()
            },
            ContactItem {
                account_id: 20,
                name: "Đỗ Thị Hương".into(),
                chatwork_id: "huong_dt".into(),
                ..Default::default()
            },
            ContactItem {
                account_id: 20,
                name: "Đỗ Thị Hương".into(),
                ..Default::default()
            },
            ContactItem {
                account_id: 21,
                name: "An Nguyễn".into(),
                ..Default::default()
            },
        ];

        let all_other = collect_other_users(&state, "");
        let all_ids: Vec<u64> = all_other.iter().map(|c| c.account_id).collect();
        assert_eq!(all_ids, vec![21, 20]);

        let filtered = collect_other_users(&state, &normalize_search("do huong"));
        let filt_ids: Vec<u64> = filtered.iter().map(|c| c.account_id).collect();
        assert_eq!(filt_ids, vec![20]);
    }

    #[test]
    fn partitions_rooms_unread_badges_and_cross_tab_search_between_group_and_user_tabs() {
        let mut state = NativeAppState::new(AppConfig::default());
        state.my_profile = Some(UserProfile {
            account_id: 1,
            name: "Me".into(),
            ..Default::default()
        });
        let g_unread = RoomItem {
            room_id: 10,
            name: "Backend Team".into(),
            room_type: RoomType::Group,
            unread_num: 3,
            ..Default::default()
        };
        let g_mention = RoomItem {
            room_id: 11,
            name: "Deploy Ops".into(),
            room_type: RoomType::Group,
            unread_num: 1,
            mention_num: 2,
            ..Default::default()
        };
        let g_muted = RoomItem {
            room_id: 12,
            name: "Muted Alerts".into(),
            room_type: RoomType::Group,
            unread_num: 9,
            mention_num: 1,
            is_muted: true,
            ..Default::default()
        };
        let dm_unread = RoomItem {
            room_id: 20,
            name: "Trần Minh".into(),
            room_type: RoomType::Direct,
            direct_partner_id: Some(99),
            unread_num: 2,
            ..Default::default()
        };
        let my_chat = RoomItem {
            room_id: 21,
            name: "My Chat".into(),
            room_type: RoomType::My,
            ..Default::default()
        };
        state.rooms = vec![
            g_unread.clone(),
            g_mention.clone(),
            g_muted.clone(),
            dm_unread.clone(),
            my_chat.clone(),
        ];
        state.contacts.push(ContactItem {
            account_id: 105,
            name: "Trần Anh Minh".into(),
            ..Default::default()
        });

        let refs: Vec<&RoomItem> = state.rooms.iter().collect();

        assert!(room_belongs_to_tab(&g_unread, SidebarTab::Group));
        assert!(!room_belongs_to_tab(&g_unread, SidebarTab::User));
        assert!(room_belongs_to_tab(&dm_unread, SidebarTab::User));
        assert!(room_belongs_to_tab(&my_chat, SidebarTab::User));
        assert!(!room_belongs_to_tab(&dm_unread, SidebarTab::Group));

        // Group tab: 2 unmuted unread/mention rooms (g_muted excluded), has_mention = true
        assert_eq!(tab_unread_badge_stats(&refs, SidebarTab::Group), (2, true));
        // User tab: 1 unmuted unread room (dm_unread), has_mention = false
        assert_eq!(tab_unread_badge_stats(&refs, SidebarTab::User), (1, false));

        // Searching "minh" while on Group tab finds 1 DM room + 1 Other User contact in User tab
        let s = i18n::strings(Language::Vi);
        let hits = count_other_tab_search_matches(
            &state,
            &refs,
            SidebarTab::User,
            RoomFilter::All,
            &normalize_search("minh"),
            s,
        );
        assert_eq!(hits, 2);
    }

    #[test]
    fn group_folder_tree_hides_categorized_from_outside_sections_and_partitions_uncategorized() {
        let state = NativeAppState::new(AppConfig::default());
        let s = i18n::strings(Language::Vi);

        let g_cat_pinned = RoomItem {
            room_id: 100,
            name: "General Eng".into(),
            room_type: RoomType::Group,
            sticky: true,
            unread_num: 2,
            last_update_time: 500,
            ..Default::default()
        };
        let g_cat_read = RoomItem {
            room_id: 102,
            name: "Eng Archive".into(),
            room_type: RoomType::Group,
            last_update_time: 200,
            ..Default::default()
        };
        let g_in_sub_to = RoomItem {
            room_id: 200,
            name: "Rust Core".into(),
            room_type: RoomType::Group,
            unread_num: 3,
            mention_num: 1,
            last_update_time: 600,
            ..Default::default()
        };
        let g_muted_in_sub = RoomItem {
            room_id: 201,
            name: "CI Bot".into(),
            room_type: RoomType::Group,
            unread_num: 9,
            mention_num: 2,
            is_muted: true,
            last_update_time: 700,
            ..Default::default()
        };
        let g_uncat_read = RoomItem {
            room_id: 300,
            name: "Watercooler".into(),
            room_type: RoomType::Group,
            last_update_time: 100,
            ..Default::default()
        };
        let g_uncat_pinned = RoomItem {
            room_id: 301,
            name: "Company Announcements".into(),
            room_type: RoomType::Group,
            sticky: true,
            last_update_time: 300,
            ..Default::default()
        };
        let g_uncat_to = RoomItem {
            room_id: 302,
            name: "Incident War Room".into(),
            room_type: RoomType::Group,
            unread_num: 2,
            mention_num: 1,
            last_update_time: 400,
            ..Default::default()
        };
        let g_uncat_muted = RoomItem {
            room_id: 303,
            name: "Muted Uncat".into(),
            room_type: RoomType::Group,
            unread_num: 5,
            is_muted: true,
            last_update_time: 450,
            ..Default::default()
        };

        let all_groups = vec![
            &g_cat_pinned,
            &g_cat_read,
            &g_in_sub_to,
            &g_muted_in_sub,
            &g_uncat_read,
            &g_uncat_pinned,
            &g_uncat_to,
            &g_uncat_muted,
        ];
        let group_map: HashMap<u64, &RoomItem> =
            all_groups.iter().map(|r| (r.room_id, *r)).collect();

        let categories = vec![
            CategoryRecord {
                id: "eng".into(),
                name: "Engineering".into(),
                room_ids: vec![102, 100, 200], // 200 also in sub-folder `rust`
            },
            CategoryRecord {
                id: "rust".into(),
                name: "Rust".into(),
                room_ids: vec![201, 200],
            },
        ];
        let mut parents = HashMap::new();
        parents.insert("rust".into(), "eng".into());
        let tree = build_tree(&categories, &parents, &HashMap::new());
        assert_eq!(tree.len(), 1);
        assert_eq!(tree[0].children.len(), 1);

        // Parent's direct groups exclude 200 (in child `rust`), and pinned 100 bubbles above read 102
        let parent_direct =
            direct_groups_in_folder(&state, &tree[0], &group_map, RoomFilter::All, "", s);
        let parent_direct_ids: Vec<u64> = parent_direct.iter().map(|r| r.room_id).collect();
        assert_eq!(parent_direct_ids, vec![100, 102]);

        // Child sub-folder `rust` sorts unmuted TO 200 ahead of muted 201
        let child_direct = direct_groups_in_folder(
            &state,
            &tree[0].children[0],
            &group_map,
            RoomFilter::All,
            "",
            s,
        );
        let child_direct_ids: Vec<u64> = child_direct.iter().map(|r| r.room_id).collect();
        assert_eq!(child_direct_ids, vec![200, 201]);

        // Parent's aggregated stats include {100, 102, 200, 201}: count 4, unmuted unread 5, unmuted TO 1
        assert_eq!(
            group_folder_subtree_stats(&state, &tree[0], &group_map, RoomFilter::All, "", s),
            (4, 5, 1)
        );

        // Outside sections strictly hide ALL categorized groups {100, 102, 200, 201} — even pinned 100 and TO 200!
        let (outside_pinned, outside_unread, outside_rest) =
            partition_group_outside_sections(&tree, &all_groups);
        let pinned_ids: Vec<u64> = outside_pinned.iter().map(|r| r.room_id).collect();
        let unread_ids: Vec<u64> = outside_unread.iter().map(|r| r.room_id).collect();
        let rest_ids: Vec<u64> = outside_rest.iter().map(|r| r.room_id).collect();
        assert_eq!(pinned_ids, vec![301]);
        assert_eq!(unread_ids, vec![302]);
        assert_eq!(rest_ids, vec![303, 300]);

        // When no folders exist, all groups partition cleanly below the folder header
        let (all_pinned, all_unread, all_rest) =
            partition_group_outside_sections(&[], &all_groups);
        assert_eq!(
            all_pinned.iter().map(|r| r.room_id).collect::<Vec<_>>(),
            vec![100, 301]
        );
        assert_eq!(
            all_unread.iter().map(|r| r.room_id).collect::<Vec<_>>(),
            vec![200, 302]
        );
        assert_eq!(
            all_rest.iter().map(|r| r.room_id).collect::<Vec<_>>(),
            vec![201, 303, 102, 300]
        );
    }

    #[test]
    fn room_task_badge_counts_only_my_tasks_and_reserves_width_cleanly() {
        let group_my_and_team = RoomItem {
            room_id: 1,
            room_type: RoomType::Group,
            mytask_num: 2,
            task_num: 7,
            ..Default::default()
        };
        assert_eq!(
            room_task_badge(&group_my_and_team),
            Some(RoomTaskBadgeKind::MyTasks(2))
        );
        assert_eq!(
            room_task_badge_width_px(RoomTaskBadgeKind::MyTasks(2)),
            32.0
        );
        assert!(task_badge_tooltip(Language::Vi, RoomTaskBadgeKind::MyTasks(2)).contains("2"));

        // Group with only team tasks (`task_num > 0`, `mytask_num == 0`) must NOT show a sidebar task badge
        let group_only_team = RoomItem {
            room_id: 2,
            room_type: RoomType::Group,
            mytask_num: 0,
            task_num: 12,
            ..Default::default()
        };
        assert_eq!(room_task_badge(&group_only_team), None);
        assert_eq!(
            room_task_badge_width_px(RoomTaskBadgeKind::MyTasks(12)),
            39.0
        );

        let group_many = RoomItem {
            room_id: 3,
            room_type: RoomType::Group,
            mytask_num: 120,
            task_num: 150,
            ..Default::default()
        };
        assert_eq!(
            room_task_badge_width_px(room_task_badge(&group_many).unwrap()),
            45.0
        );

        // Direct chat only shows task badge for personal mytask_num, not generic task_num
        let direct_team_only = RoomItem {
            room_id: 4,
            room_type: RoomType::Direct,
            mytask_num: 0,
            task_num: 3,
            ..Default::default()
        };
        assert_eq!(room_task_badge(&direct_team_only), None);

        let direct_my_task = RoomItem {
            room_id: 5,
            room_type: RoomType::Direct,
            mytask_num: 1,
            task_num: 1,
            ..Default::default()
        };
        assert_eq!(
            room_task_badge(&direct_my_task),
            Some(RoomTaskBadgeKind::MyTasks(1))
        );

        // Responsive width helper clamps sidebar cleanly on narrow windows
        let mut narrow = NativeAppState::new(AppConfig::default());
        narrow.config.sidebar_width = 360.0;
        narrow.config.show_right_panel = true;
        narrow.config.right_panel_width = 360.0;
        narrow.window_size = iced::Size::new(900.0, 600.0);
        assert!(narrow.effective_sidebar_width() <= 360.0);
        assert!(narrow.effective_center_width() >= 400.0);
    }

    #[test]
    fn sibling_pin_button_reserves_width_and_uses_localized_tooltips() {
        let s_vi = i18n::strings(Language::Vi);
        let s_en = i18n::strings(Language::En);
        let s_ja = i18n::strings(Language::Ja);

        assert_eq!(room_pin_tooltip(s_vi, false), s_vi.pin_room);
        assert_eq!(room_pin_tooltip(s_vi, true), s_vi.unpin_room);
        assert_eq!(room_pin_tooltip(s_en, false), s_en.pin_room);
        assert_eq!(room_pin_tooltip(s_en, true), s_en.unpin_room);
        assert_eq!(room_pin_tooltip(s_ja, false), s_ja.pin_room);
        assert_eq!(room_pin_tooltip(s_ja, true), s_ja.unpin_room);
        assert_ne!(s_vi.pin_room, s_vi.unpin_room);

        // Exactly reserves ROOM_PIN_BUTTON_WIDTH_PX (22px) relative to chrome budget
        let (_, default_avatar, _) = room_row_metrics_for_mode(false, false);
        let avail = room_name_available_px(260.0, 0.0, default_avatar, 0.0);
        assert_eq!(avail, 260.0 - default_avatar - ROOM_PIN_BUTTON_WIDTH_PX - 44.0);

        // Nested sub-folder + badges never drop below minimum 40px floor
        let deep_narrow =
            room_name_available_px(185.0, 3.0 * TREE_INDENT_STEP_PX, default_avatar, 90.0);
        assert_eq!(deep_narrow, 40.0);

        // Pin button style is completely frameless/transparent across all button states
        for pin_color in [theme::LIGHT.accent_primary, theme::LIGHT.text_muted] {
            let style_fn = frameless_pin_button_style(pin_color);
            for status in [
                button::Status::Active,
                button::Status::Hovered,
                button::Status::Pressed,
                button::Status::Disabled,
            ] {
                let st = style_fn(&iced::Theme::Light, status);
                assert!(st.background.is_none());
                assert_eq!(st.text_color, pin_color);
                assert_eq!(st.border.width, 0.0);
                assert_eq!(st.border.color, Color::TRANSPARENT);
                assert_eq!(st.shadow.color, Color::TRANSPARENT);
                assert_eq!(st.shadow.blur_radius, 0.0);
                assert!(st.snap);
            }
        }
    }

    #[test]
    fn unpinned_uncategorized_groups_always_render_even_when_merge_uncategorized_is_false() {
        let mut state = NativeAppState::new(AppConfig::default());
        // Simulate legacy config.json with `merge_uncategorized: false` while folders exist
        state.config.folder_prefs.merge_uncategorized = false;
        state.categories = vec![CategoryRecord {
            id: "proj".into(),
            name: "Projects".into(),
            room_ids: vec![10],
        }];
        state.rebuild_folder_tree();
        assert!(!state.folder_tree.is_empty());
        assert!(!state.folder_prefs().merge_uncategorized);

        let g_in_folder = RoomItem {
            room_id: 10,
            name: "Project Alpha".into(),
            room_type: RoomType::Group,
            ..Default::default()
        };
        let g_unpinned_1 = RoomItem {
            room_id: 20,
            name: "General Dev".into(),
            room_type: RoomType::Group,
            last_update_time: 500,
            ..Default::default()
        };
        let g_unpinned_2 = RoomItem {
            room_id: 21,
            name: "Random Chat".into(),
            room_type: RoomType::Group,
            last_update_time: 200,
            ..Default::default()
        };
        let g_pinned = RoomItem {
            room_id: 22,
            name: "Pinned Group".into(),
            room_type: RoomType::Group,
            sticky: true,
            ..Default::default()
        };
        let matched = vec![&g_in_folder, &g_unpinned_1, &g_unpinned_2, &g_pinned];

        let (uncat_pinned, uncat_unread, uncat_rest) =
            partition_group_outside_sections(&state.folder_tree, &matched);
        assert_eq!(
            uncat_pinned.iter().map(|r| r.room_id).collect::<Vec<_>>(),
            vec![22]
        );
        assert!(uncat_unread.is_empty());
        assert_eq!(
            uncat_rest.iter().map(|r| r.room_id).collect::<Vec<_>>(),
            vec![20, 21]
        );

        let s = i18n::strings(Language::Vi);
        // Must render under `Chưa phân loại` even with `merge_uncategorized == false`
        assert_eq!(
            uncategorized_rest_section(&state.folder_tree, &uncat_rest, Language::Vi, s),
            Some(s.uncategorized_chats)
        );
        // When no folders exist, renders under `Tất cả nhóm`
        assert_eq!(
            uncategorized_rest_section(&[], &uncat_rest, Language::Vi, s),
            Some(all_groups_section_label(Language::Vi))
        );
        // When no remaining uncategorized groups exist, section is omitted
        assert_eq!(
            uncategorized_rest_section(&state.folder_tree, &[], Language::Vi, s),
            None
        );
    }

    #[test]
    fn scheduled_badge_counts_pending_items_and_reserves_width_cleanly() {
        use crate::domain::scheduled::{ScheduledMessage, ScheduledMessageStatus};

        let mut state = NativeAppState::new(AppConfig::default());
        state.scheduled_messages = vec![
            ScheduledMessage {
                id: "s1".into(),
                room_id: 10,
                room_name: "Dev".into(),
                body: "Hi".into(),
                scheduled_at: 2_000_000_000,
                created_at: 1_700_000_000,
                status: ScheduledMessageStatus::Pending,
            },
            ScheduledMessage {
                id: "s2".into(),
                room_id: 10,
                room_name: "Dev".into(),
                body: "Sending".into(),
                scheduled_at: 2_000_000_100,
                created_at: 1_700_000_000,
                status: ScheduledMessageStatus::Sending,
            },
            ScheduledMessage {
                id: "s3".into(),
                room_id: 10,
                room_name: "Dev".into(),
                body: "Missed".into(),
                scheduled_at: 1_000,
                created_at: 500,
                status: ScheduledMessageStatus::Missed,
            },
            ScheduledMessage {
                id: "s4".into(),
                room_id: 20,
                room_name: "Ops".into(),
                body: "Deploy".into(),
                scheduled_at: 2_000_000_200,
                created_at: 1_700_000_000,
                status: ScheduledMessageStatus::Pending,
            },
        ];

        assert_eq!(state.pending_scheduled_count_for_room(10), 2);
        assert_eq!(state.pending_scheduled_count_for_room(20), 1);
        assert_eq!(state.pending_scheduled_count_for_room(99), 0);
        assert_eq!(state.total_pending_scheduled_count(), 3);

        assert_eq!(scheduled_badge_width_px(1), 32.0);
        assert_eq!(scheduled_badge_width_px(12), 39.0);
        assert_eq!(scheduled_badge_width_px(120), 45.0);
        assert!(scheduled_badge_tooltip(Language::Vi, 2).contains('2'));
        assert!(scheduled_badge_tooltip(Language::En, 1).contains("message"));
        assert!(scheduled_badge_tooltip(Language::Ja, 4).contains('4'));
    }

    #[test]
    fn folder_notification_badges_and_room_budget_never_clip_at_narrow_widths() {
        // Notification pill pairing: TO + unread compacts to ("TO", "99+")
        assert_eq!(
            notification_pill_texts(4, 150),
            (Some("TO".to_string()), Some("99+".to_string()))
        );
        assert_eq!(
            notification_pill_texts(3, 0),
            (Some("TO 3".to_string()), None)
        );
        assert_eq!(
            notification_pill_texts(0, 12),
            (None, Some("12".to_string()))
        );
        assert_eq!(notification_pill_texts(0, 0), (None, None));

        // Folder header title budget gains +42px from single `...` dropdown (chrome 76px vs 118px)
        let depth2_indent = 2.0 * TREE_INDENT_STEP_PX;
        let heavy_folder_badge_px = folder_notification_badges_px(5, 120);
        assert!(heavy_folder_badge_px > 45.0);
        assert!(folder_name_available_px(240.0, depth2_indent, heavy_folder_badge_px) >= 70.0);
        assert!(folder_name_available_px(260.0, depth2_indent, heavy_folder_badge_px) >= 90.0);

        let (_, default_avatar, _) = room_row_metrics_for_mode(false, false);
        // Room row at depth = 2 and 240px with TO + 99+ + secondary MyTasks + scheduled:
        // notification pills stay intact while secondary badges yield so title budget never clips!
        let plan_240 = plan_room_row_badges(
            240.0,
            depth2_indent,
            default_avatar,
            false,
            3,
            150,
            Some(RoomTaskBadgeKind::MyTasks(7)),
            2,
            Language::Vi,
        );
        assert_eq!(plan_240.mention_pill.as_deref(), Some("TO"));
        assert_eq!(plan_240.unread_pill.as_deref(), Some("99+"));
        // Secondary badges yield cleanly on narrow deeply-indented rows and move to hover tooltip
        assert_eq!(plan_240.task_badge, None);
        assert_eq!(plan_240.scheduled_count, 0);
        assert!(plan_240.hidden_secondary_note.is_some());
        let avail_240 = room_name_available_px(
            240.0,
            depth2_indent,
            default_avatar,
            plan_240.total_badges_px + 7.0,
        );
        assert!(avail_240 >= 40.0);

        // Clean room with zero badges has badge_count == 0 and total_badges_px == 0.0
        let plan_clean = plan_room_row_badges(
            260.0,
            0.0,
            default_avatar,
            false,
            0,
            0,
            None,
            0,
            Language::Vi,
        );
        assert_eq!(plan_clean.badge_count, 0);
        assert_eq!(plan_clean.total_badges_px, 0.0);

        // Wide sidebar (360px) retains BOTH primary notifications AND secondary badges cleanly
        let plan_wide = plan_room_row_badges(
            360.0,
            0.0,
            default_avatar,
            false,
            2,
            15,
            Some(RoomTaskBadgeKind::MyTasks(3)),
            1,
            Language::Vi,
        );
        assert_eq!(plan_wide.task_badge, Some(RoomTaskBadgeKind::MyTasks(3)));
        assert_eq!(plan_wide.scheduled_count, 1);
        assert!(plan_wide.hidden_secondary_note.is_none());
    }

    #[test]
    fn folder_dropdown_expands_title_budget_and_compact_avatar_density_metrics() {
        // Localized tooltips for the single `...` folder dropdown trigger
        assert_eq!(folder_actions_tooltip(Language::Vi), "Tùy chọn thư mục");
        assert_eq!(folder_actions_tooltip(Language::En), "Folder actions");
        assert_eq!(folder_actions_tooltip(Language::Ja), "フォルダ操作");

        // Replacing 3 inline buttons (`+`, `↳`, `✎`) with 1 `...` button saves 42px (118 -> 76)
        assert_eq!(folder_name_available_px(260.0, 0.0, 0.0), 184.0);
        assert_eq!(folder_name_available_px(260.0, TREE_INDENT_STEP_PX, 24.0), 146.0);

        // Higher-density folder / room / other-user row heights, avatars, and crisp integer font sizes
        assert_eq!(folder_row_height(false), 28.0);
        assert_eq!(folder_row_height(true), 26.0);
        assert_eq!(room_row_metrics_for_mode(false, false), (30.0, 22.0, 13.0));
        assert_eq!(room_row_metrics_for_mode(true, false), (26.0, 18.0, 12.0));
        assert_eq!(other_user_row_metrics(false), (28.0, 20.0, 12.0));
        assert_eq!(other_user_row_metrics(true), (26.0, 18.0, 12.0));
        assert_eq!(ROOM_PIN_BUTTON_WIDTH_PX, 22.0);

        // Accent-insensitive folder name matching for sidebar search
        assert!(folder_name_matches_query("Dự án Headless", &normalize_search("du an")));
        assert!(folder_name_matches_query("Projects / AI", &normalize_search("proj ai")));
        assert!(!folder_name_matches_query("Dự án", &normalize_search("marketing")));
        assert!(!folder_name_matches_query("Dự án", ""));
    }

    #[test]
    fn tab_button_layout_fits_vietnamese_labels_and_99_plus_across_narrow_widths() {
        for width in [220.0f32, 240.0, 260.0, 320.0] {
            for tab in [SidebarTab::Group, SidebarTab::User] {
                let layout = compute_tab_button_layout(tab, Language::Vi, 150, width);
                assert!(
                    layout.estimated_content_px <= layout.tab_width_px,
                    "tab {tab:?} at width={width} overflowed: content={}px > tab={}px",
                    layout.estimated_content_px,
                    layout.tab_width_px
                );
                if layout.tab_width_px < 126.0 {
                    assert!(
                        !layout.show_icon,
                        "expected icon hidden when unread > 0 and tab_w < 126px (width={width})"
                    );
                } else {
                    assert!(
                        layout.show_icon,
                        "expected icon visible on wide sidebar (width={width})"
                    );
                }
            }
        }
    }

    #[test]
    fn web_ui_sidebar_metrics_stripes_to_pill_and_proportional_truncation() {
        // Authentic Chatwork Web 100% sidebar row proportions vs standard themes
        assert_eq!(room_row_metrics_for_mode(false, true), (34.0, 26.0, 13.0));
        assert_eq!(room_row_metrics_for_mode(true, true), (28.0, 20.0, 12.0));
        assert_eq!(room_row_metrics_for_mode(false, false), (30.0, 22.0, 13.0));
        assert_eq!(room_row_metrics_for_mode(true, false), (26.0, 18.0, 12.0));

        // Active room omits separate 3px stripe in Web UI mode (theme draws full 4-sided 1px #2E508E/#78A7FF border)
        let (_, web_light) = theme::resolve_builtin_palette("chatwork-web-100").unwrap();
        let (_, web_dark) = theme::resolve_builtin_palette("chatwork-web-dark-100").unwrap();
        assert_eq!(
            room_left_indicator_color(true, false, false, true, web_light),
            None
        );
        assert_eq!(
            room_left_indicator_color(true, false, false, true, web_dark),
            None
        );
        assert_eq!(
            room_left_indicator_color(false, true, true, true, web_light),
            Some(web_light.tag_to_bg)
        );
        assert_eq!(
            room_left_indicator_color(false, false, true, true, web_light),
            Some(web_light.badge_unread)
        );
        // Pin icon tint uses authentic live Maruni #2A477F (Light) / #86A9BB (Dark) in Web UI mode
        assert_eq!(
            sidebar_pin_icon_color(true, true, web_light),
            theme::hex(0x2A477F)
        );
        assert_eq!(
            sidebar_pin_icon_color(true, true, web_dark),
            theme::hex(0x86A9BB)
        );
        assert_eq!(
            sidebar_pin_icon_color(true, false, theme::LIGHT),
            theme::LIGHT.accent_primary
        );
        assert_eq!(
            sidebar_pin_icon_color(false, false, theme::LIGHT),
            theme::LIGHT.text_muted
        );
        // Non-web themes preserve existing indicator colors
        assert_eq!(
            room_left_indicator_color(true, false, false, false, theme::LIGHT),
            Some(theme::LIGHT.accent_primary)
        );
        assert_eq!(
            room_left_indicator_color(false, true, false, false, theme::LIGHT),
            Some(theme::LIGHT.danger)
        );

        // Sidebar TO mention pill uses Chatwork Web iconic teal (`tag_to_bg` / `tag_to_fg`) in Web UI mode
        let light_to = sidebar_to_pill_style_for_palette(web_light, true);
        assert_eq!(light_to.background, Some(Background::Color(theme::hex(0x57CAB3))));
        assert_eq!(light_to.text_color, Some(theme::hex(0x004235)));
        let dark_to = sidebar_to_pill_style_for_palette(web_dark, true);
        assert_eq!(dark_to.background, Some(Background::Color(theme::hex(0x007A61))));
        assert_eq!(dark_to.text_color, Some(theme::hex(0xFFFFFF)));
        let std_to = sidebar_to_pill_style_for_palette(theme::LIGHT, false);
        assert_eq!(std_to.background, Some(Background::Color(theme::LIGHT.badge_mention)));

        // Proportional sans-serif in Web UI mode avoids premature truncation on narrow Latin glyphs
        let title = "iOS / Linux CI pipeline list";
        let (_, mono_trunc) = truncate_for_px_with_mono(title, 175.0, 13.0, true);
        let (sans_out, sans_trunc) = truncate_for_px_with_mono(title, 175.0, 13.0, false);
        assert!(mono_trunc);
        assert!(!sans_trunc);
        assert_eq!(sans_out, title);
    }
}
