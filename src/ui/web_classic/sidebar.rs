//! Left Room Sidebar for Chatwork Web Classic (`#EBEFF4` Light / `#0D1723` Dark).
//!
//! Matches live `https://www.chatwork.com/` 1:1:
//! - Top `49px` 3-Tab Mode Switcher (`Chat` / `Mentions` / `Bookmark`) with crisp stacked icons + labels
//! - `Chat` mode:
//!   - `44px` `Category | {filter} ▾` bar + `+` Folder & `+` New Group controls
//!   - Expandable inline status filter strip (`All`, `Unread`, `Mentions`, `Pinned`, `Groups`, `Direct`) + quick filter input
//!   - Seamless `#EBEFF4` / `#0D1723` room list (ZERO per-row bottom hairlines):
//!     1. Multi-level Folder Tree (`▾ D1`, `▾ Dự án`, recursive sub-folders + `...` menu)
//!     2. Crisp `1px` section divider
//!     3. `Uncategorized Chats` (ALL uncategorized Groups + My Chat + Direct chats together)
//!   - `44px` (`34px` compact) room rows with `28px` smooth circular avatars, full 4-sided
//!     `1px #2E508E` (`#78A7FF` dark) border on `rgba(204,223,245,0.5)` (`#09275A` dark) active fill,
//!     `#57CAB3` mention pills, `#DF266A` unread badges, and `#2A477F` (`#86A9BB` dark) pin triggers
//! - `Mentions` mode: unread mention rooms list (or localized empty state)
//! - `Bookmark` mode: inline clickable bookmarks (`JumpToMessage`) + shortcut to full Bookmarks modal

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use iced::widget::{
    button, column, container, row, rule, scrollable, space, svg, text, text_input, tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow};

use crate::domain::bbcode;
use crate::domain::folders::{
    all_categorized_room_ids, build_tree, descendant_room_ids, sort_rooms_for_folder, FolderNode,
    RoomSortKey,
};
use crate::domain::i18n::{self, Language};
use crate::domain::mention::normalize_search;
use crate::ui::icons;
use crate::ui::state::{
    NativeAppState, RoomFilter, RoomItem, RoomType, TasksGlobalTab, UiMessage, WebSidebarMode,
};
use crate::ui::theme;

use super::{
    format_badge_count, render_avatar, resolve_language, resolve_room_avatar_url,
    resolve_room_display_name, styled_tooltip, truncate_for_px, web_text,
};

const TREE_INDENT_STEP_PX: f32 = 14.0;
const MAX_VISUAL_TREE_DEPTH: usize = 5;

/// Crisp monochrome Home / My Chat icon matching live `www.chatwork.com` sidebar bar.
static SIDEBAR_HOME_ICON: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
            r#"<path d="M3 9l9-7 9 7v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#,
            r#"<polyline points="9 22 9 12 15 12 15 22"/>"#,
            r#"</svg>"#,
        )
        .as_bytes(),
    )
});

fn my_chat_home_tooltip(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Trò chuyện của tôi",
        Language::En => "My Chat",
        Language::Ja => "マイチャット",
    }
}

fn find_my_chat_room_id(rooms: &[RoomItem]) -> Option<u64> {
    rooms
        .iter()
        .find(|r| r.room_type == RoomType::My)
        .map(|r| r.room_id)
}

fn my_chat_home_icon_color(is_active: bool, wp: WebSidebarPalette) -> Color {
    if is_active {
        if wp.is_dark {
            theme::hex(0x78A7FF)
        } else {
            theme::hex(0x2A477F)
        }
    } else {
        wp.icon_navy
    }
}

const WEB_STATUS_FILTERS: &[RoomFilter] = &[
    RoomFilter::All,
    RoomFilter::Unread,
    RoomFilter::Mention,
    RoomFilter::Pinned,
    RoomFilter::Group,
    RoomFilter::Direct,
];

#[derive(Debug, Clone, Copy)]
struct WebSidebarPalette {
    is_dark: bool,
    sidebar_bg: Color,
    tab_bar_bg: Color,
    tab_inactive_bg: Color,
    tab_active_bg: Color,
    tab_active_border: Color,
    tab_inactive_border: Color,
    bar_bottom_border: Color,
    divider: Color,
    text_primary: Color,
    text_active: Color,
    text_secondary: Color,
    text_muted: Color,
    icon_navy: Color,
    row_hover: Color,
    row_pressed: Color,
    row_active_bg: Color,
    row_active_border: Color,
    card_bg: Color,
    mention_bg: Color,
    mention_fg: Color,
    unread_pink: Color,
    muted_badge_bg: Color,
    muted_badge_fg: Color,
}

fn web_sidebar_palette(is_dark: bool) -> WebSidebarPalette {
    if is_dark {
        WebSidebarPalette {
            is_dark: true,
            sidebar_bg: theme::hex(0x0D1723),
            tab_bar_bg: theme::hex(0x182D46),
            tab_inactive_bg: theme::hex(0x13202F),
            tab_active_bg: theme::hex(0x09275A),
            tab_active_border: theme::hex(0x78A7FF),
            tab_inactive_border: theme::hex(0x36506E),
            bar_bottom_border: theme::hex(0x153458),
            divider: theme::hex(0x203650),
            text_primary: theme::hex(0xDCE0E5),
            text_active: Color::WHITE,
            text_secondary: theme::hex(0xB8C0CA),
            text_muted: theme::hex(0x92A6B8),
            icon_navy: theme::hex(0x86A9BB),
            row_hover: theme::hex(0x16273B),
            row_pressed: theme::hex(0x1F3552),
            row_active_bg: theme::hex(0x09275A),
            row_active_border: theme::hex(0x78A7FF),
            card_bg: theme::hex(0x182D46),
            mention_bg: theme::hex(0x007A61),
            mention_fg: Color::WHITE,
            unread_pink: theme::hex(0xDF266A),
            muted_badge_bg: theme::hex(0x1F3552),
            muted_badge_fg: theme::hex(0x92A6B8),
        }
    } else {
        WebSidebarPalette {
            is_dark: false,
            sidebar_bg: theme::hex(0xEBEFF4),
            tab_bar_bg: Color::WHITE,
            tab_inactive_bg: theme::hex(0xF8FAFC),
            tab_active_bg: theme::hex_alpha(0xCCDFF5, 0.5),
            tab_active_border: theme::hex(0x2E5190),
            tab_inactive_border: theme::hex(0x8BA0B9),
            bar_bottom_border: theme::hex(0xA9BACE),
            divider: theme::hex(0xD2DBE5),
            text_primary: theme::hex(0x242424),
            text_active: Color::BLACK,
            text_secondary: theme::hex(0x474747),
            text_muted: theme::hex(0x5C646E),
            icon_navy: theme::hex(0x2A477F),
            row_hover: Color::WHITE,
            row_pressed: theme::hex(0xD2DBE5),
            row_active_bg: theme::hex_alpha(0xCCDFF5, 0.5),
            row_active_border: theme::hex(0x2E508E),
            card_bg: Color::WHITE,
            mention_bg: theme::hex(0x57CAB3),
            mention_fg: theme::hex(0x004235),
            unread_pink: theme::hex(0xDF266A),
            muted_badge_bg: theme::hex(0xD2DBE5),
            muted_badge_fg: theme::hex(0x474747),
        }
    }
}

fn mode_tab_label(lang: Language, mode: WebSidebarMode) -> &'static str {
    match (lang, mode) {
        (Language::Vi, WebSidebarMode::Chat) => "Chat",
        (Language::Vi, WebSidebarMode::Mentions) => "Nhắc đến",
        (Language::Vi, WebSidebarMode::Bookmark) => "Đánh dấu",
        (Language::En, WebSidebarMode::Chat) => "Chat",
        (Language::En, WebSidebarMode::Mentions) => "Mentions",
        (Language::En, WebSidebarMode::Bookmark) => "Bookmark",
        (Language::Ja, WebSidebarMode::Chat) => "チャット",
        (Language::Ja, WebSidebarMode::Mentions) => "メンション",
        (Language::Ja, WebSidebarMode::Bookmark) => "ブックマーク",
    }
}

fn filter_label(lang: Language, filter: RoomFilter) -> &'static str {
    match (lang, filter) {
        (Language::Vi, RoomFilter::All) => "Tất cả",
        (Language::Vi, RoomFilter::Unread) => "Chưa đọc",
        (Language::Vi, RoomFilter::Mention) => "Nhắc đến",
        (Language::Vi, RoomFilter::Pinned) => "Đã ghim",
        (Language::Vi, RoomFilter::Group) => "Nhóm",
        (Language::Vi, RoomFilter::Direct | RoomFilter::MyChat) => "Trực tiếp",
        (Language::En, RoomFilter::All) => "All",
        (Language::En, RoomFilter::Unread) => "Unread",
        (Language::En, RoomFilter::Mention) => "Mentions",
        (Language::En, RoomFilter::Pinned) => "Pinned",
        (Language::En, RoomFilter::Group) => "Groups",
        (Language::En, RoomFilter::Direct | RoomFilter::MyChat) => "Direct",
        (Language::Ja, RoomFilter::All) => "すべて",
        (Language::Ja, RoomFilter::Unread) => "未読",
        (Language::Ja, RoomFilter::Mention) => "TOあり",
        (Language::Ja, RoomFilter::Pinned) => "ピン留め",
        (Language::Ja, RoomFilter::Group) => "グループ",
        (Language::Ja, RoomFilter::Direct | RoomFilter::MyChat) => "ダイレクト",
    }
}

fn category_prefix(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Danh mục",
        Language::En => "Category",
        Language::Ja => "カテゴリー",
    }
}

fn filter_input_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Lọc tên phòng chat...",
        Language::En => "Filter chats...",
        Language::Ja => "チャット名で絞り込み...",
    }
}

fn no_unread_mentions_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Không có tin nhắn nhắc đến chưa đọc",
        Language::En => "No unread mentions",
        Language::Ja => "未読のメンションはありません",
    }
}

fn no_bookmarks_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chưa có tin nhắn được đánh dấu",
        Language::En => "No bookmarked messages yet",
        Language::Ja => "ブックマークされたメッセージはありません",
    }
}

fn open_all_bookmarks_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Mở tất cả đánh dấu",
        Language::En => "Open all bookmarks",
        Language::Ja => "すべて表示",
    }
}

fn new_folder_tooltip(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tạo thư mục mới",
        Language::En => "New category / folder",
        Language::Ja => "新規カテゴリー",
    }
}

fn folder_actions_tooltip(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tùy chọn thư mục",
        Language::En => "Folder actions",
        Language::Ja => "フォルダ操作",
    }
}

fn reparent_folder_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đổi thư mục cha / sắp xếp",
        Language::En => "Change parent / reorder",
        Language::Ja => "親フォルダ変更・並び替え",
    }
}

fn edit_folder_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Sửa thư mục & nhóm",
        Language::En => "Edit folder & chats",
        Language::Ja => "フォルダとチャットを編集",
    }
}

fn row_metrics(compact: bool) -> (f32, f32) {
    if compact {
        (34.0, 22.0)
    } else {
        (44.0, 28.0)
    }
}

fn room_matches(
    state: &NativeAppState,
    room: &RoomItem,
    filter: RoomFilter,
    norm_query: &str,
    s: &i18n::Strings,
) -> bool {
    let filter_ok = match filter {
        RoomFilter::All => true,
        RoomFilter::Unread => room.unread_num > 0,
        RoomFilter::Mention => room.mention_num > 0,
        RoomFilter::Pinned => room.sticky,
        RoomFilter::Group => room.room_type == RoomType::Group,
        RoomFilter::Direct => matches!(room.room_type, RoomType::Direct | RoomType::My),
        RoomFilter::MyChat => room.room_type == RoomType::My,
    };
    if !filter_ok {
        return false;
    }
    if norm_query.is_empty() {
        return true;
    }
    let name = resolve_room_display_name(state, room, s);
    let norm_name = normalize_search(&name);
    norm_query
        .split_whitespace()
        .all(|tok| norm_name.contains(tok))
}

fn folder_name_matches_query(folder_name: &str, norm_query: &str) -> bool {
    if norm_query.is_empty() {
        return false;
    }
    let norm = normalize_search(folder_name);
    norm_query.split_whitespace().all(|tok| norm.contains(tok))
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

fn folder_subtree_stats(
    state: &NativeAppState,
    node: &FolderNode,
    room_map: &HashMap<u64, &RoomItem>,
    filter: RoomFilter,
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
        if let Some(room) = room_map.get(&id) {
            if room_matches(state, room, filter, norm_query, s) {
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

fn direct_rooms_in_folder<'a>(
    state: &'a NativeAppState,
    node: &FolderNode,
    room_map: &HashMap<u64, &'a RoomItem>,
    filter: RoomFilter,
    norm_query: &str,
    s: &i18n::Strings,
) -> Vec<&'a RoomItem> {
    let desc_ids = descendant_room_ids(node);
    let direct: Vec<&'a RoomItem> = node
        .room_ids
        .iter()
        .filter(|id| !desc_ids.contains(id))
        .filter_map(|id| room_map.get(id).copied())
        .filter(|r| room_matches(state, r, filter, norm_query, s))
        .collect();
    sort_room_refs(direct)
}

fn render_mode_tab<'a>(
    mode: WebSidebarMode,
    active: bool,
    lang: Language,
    mention_rooms_count: usize,
    wp: WebSidebarPalette,
) -> Element<'a, UiMessage> {
    let icon_handle = match mode {
        WebSidebarMode::Chat => icons::my_chat(),
        WebSidebarMode::Mentions => icons::at_sign(),
        WebSidebarMode::Bookmark => icons::bookmark(),
    };
    let fg = if active { wp.text_active } else { wp.text_primary };
    let icon_color = if active { wp.tab_active_border } else { wp.text_secondary };

    let icon_row: Element<'a, UiMessage> =
        if mode == WebSidebarMode::Mentions && mention_rooms_count > 0 {
            let dot = container(
                text(format_badge_count(mention_rooms_count.min(u32::MAX as usize) as u32))
                    .size(9)
                    .font(theme::font_bold())
                    .color(wp.mention_fg)
                    .wrapping(text::Wrapping::None),
            )
            .padding([0, 4])
            .style(move |_: &iced::Theme| container::Style {
                background: Some(Background::Color(wp.mention_bg)),
                text_color: Some(wp.mention_fg),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 8.0.into(),
                },
                snap: true,
                ..Default::default()
            });
            row![icons::icon(icon_handle, 16.0, icon_color), dot]
                .spacing(3)
                .align_y(Alignment::Center)
                .into()
        } else {
            icons::icon(icon_handle, 16.0, icon_color).into()
        };

    let tab_body = column![
        icon_row,
        text(mode_tab_label(lang, mode))
            .size(11)
            .font(if active {
                theme::font_semibold()
            } else {
                theme::active_ui_font()
            })
            .color(fg)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(3)
    .align_x(Alignment::Center)
    .width(Length::Fill);

    button(
        container(tab_body)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .padding(0)
    .width(Length::FillPortion(1))
    .height(Length::Fixed(48.0))
    .style(move |_: &iced::Theme, status: button::Status| {
        let bg = if active {
            wp.tab_active_bg
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            wp.row_hover
        } else {
            wp.tab_inactive_bg
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: if active {
                    wp.tab_active_border
                } else {
                    wp.tab_inactive_border
                },
                width: 1.0,
                radius: 0.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    })
    .on_press(UiMessage::WebSetSidebarMode(mode))
    .into()
}

fn render_web_room_row<'a>(
    state: &'a NativeAppState,
    room: &'a RoomItem,
    indent_depth: usize,
    compact: bool,
    wp: WebSidebarPalette,
    s: &'static i18n::Strings,
) -> Element<'a, UiMessage> {
    let is_active = state.active_room_id == Some(room.room_id);
    let has_unmuted_mention = !room.is_muted && room.mention_num > 0;
    let has_unmuted_unread = !room.is_muted && room.unread_num > 0;
    let (row_h, avatar_sz) = row_metrics(compact);
    let indent_px = (indent_depth.min(MAX_VISUAL_TREE_DEPTH) as f32) * TREE_INDENT_STEP_PX;

    let display_name = resolve_room_display_name(state, room, s);
    let avatar_url = resolve_room_avatar_url(state, room);

    let avatar: Element<'a, UiMessage> = if let Some(handle) = state.media_handle(avatar_url.as_ref()) {
        iced::widget::image(handle.clone())
            .width(Length::Fixed(avatar_sz))
            .height(Length::Fixed(avatar_sz))
            .content_fit(iced::ContentFit::Cover)
            .filter_method(iced::widget::image::FilterMethod::Linear)
            .into()
    } else if room.room_type == RoomType::My {
        container(icons::icon(
            icons::my_chat(),
            avatar_sz * 0.54,
            Color::WHITE,
        ))
        .width(Length::Fixed(avatar_sz))
        .height(Length::Fixed(avatar_sz))
        .center_x(Length::Fixed(avatar_sz))
        .center_y(Length::Fixed(avatar_sz))
        .style(theme::avatar_circle(theme::hex(0x1A51B7)))
        .into()
    } else {
        render_avatar(state, "", &display_name, room.room_id, avatar_sz)
    };

    // Right notification badges (`#57CAB3` mention pill + `#DF266A` unread count pill)
    let mut badges_px = 0.0f32;
    let mut badges = row![].spacing(4).align_y(Alignment::Center).width(Length::Shrink);
    let mut has_badges = false;

    if room.is_muted {
        badges = badges.push(icons::icon(icons::bell_off(), 11.0, wp.text_muted));
        badges_px += 15.0;
        has_badges = true;
    }

    if room.mention_num > 0 {
        let to_text = if room.unread_num > 0 {
            "TO".to_string()
        } else if room.mention_num > 1 {
            format!("TO {}", format_badge_count(room.mention_num))
        } else {
            "TO".to_string()
        };
        badges_px += (to_text.len() as f32 * 6.5) + 14.0;
        badges = badges.push(
            container(
                text(to_text)
                    .size(10)
                    .font(theme::font_bold())
                    .color(wp.mention_fg)
                    .wrapping(text::Wrapping::None),
            )
            .padding([1, 5])
            .style(move |_: &iced::Theme| container::Style {
                background: Some(Background::Color(wp.mention_bg)),
                text_color: Some(wp.mention_fg),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 9.0.into(),
                },
                snap: true,
                ..Default::default()
            }),
        );
        has_badges = true;
    }

    if room.unread_num > 0 {
        let unread_text = format_badge_count(room.unread_num);
        badges_px += (unread_text.len() as f32 * 6.5) + 14.0;
        let (bg, fg) = if room.is_muted {
            (wp.muted_badge_bg, wp.muted_badge_fg)
        } else {
            (wp.unread_pink, Color::WHITE)
        };
        badges = badges.push(
            container(
                text(unread_text)
                    .size(10)
                    .font(theme::font_bold())
                    .color(fg)
                    .wrapping(text::Wrapping::None),
            )
            .padding([1, 5])
            .style(move |_: &iced::Theme| container::Style {
                background: Some(Background::Color(bg)),
                text_color: Some(fg),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 9.0.into(),
                },
                snap: true,
                ..Default::default()
            }),
        );
        has_badges = true;
    }

    let sb_w = state.effective_sidebar_width();
    let avail_px = (sb_w - indent_px - avatar_sz - badges_px - 62.0).max(48.0);
    let (short_name, was_truncated) = truncate_for_px(&display_name, avail_px, 12.0);

    let title_color = if is_active {
        wp.text_active
    } else if room.is_muted {
        wp.text_secondary
    } else {
        wp.text_primary
    };

    let title_el = container(
        text(short_name)
            .size(12)
            .font(if has_unmuted_mention || has_unmuted_unread || is_active {
                theme::font_bold()
            } else {
                theme::active_ui_font()
            })
            .color(title_color)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
    )
    .width(Length::Fill)
    .clip(true);

    let mut row_inner = row![avatar, title_el]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fill);

    if has_badges {
        row_inner = row_inner.push(badges);
    }

    let room_btn = button(row_inner)
        .padding([6, 8])
        .width(Length::Fill)
        .height(Length::Fixed(row_h))
        .style(move |_: &iced::Theme, status: button::Status| {
            let (bg, border_color) = if is_active {
                (Some(Background::Color(wp.row_active_bg)), wp.row_active_border)
            } else {
                match status {
                    button::Status::Hovered => (Some(Background::Color(wp.row_hover)), Color::TRANSPARENT),
                    button::Status::Pressed => (Some(Background::Color(wp.row_pressed)), Color::TRANSPARENT),
                    _ => (None, Color::TRANSPARENT),
                }
            };
            button::Style {
                background: bg,
                text_color: title_color,
                border: Border {
                    color: border_color,
                    width: 1.0,
                    radius: 3.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        })
        .on_press(UiMessage::SelectRoom(room.room_id));

    let room_btn_el: Element<'a, UiMessage> = if was_truncated {
        styled_tooltip(room_btn, display_name, tooltip::Position::Right)
    } else {
        room_btn.into()
    };

    // Right-side frameless `#2A477F` (`#86A9BB` dark) pin icon (solid when pinned, hollow outline when unpinned)
    let pin_icon = if room.sticky {
        icons::pin_filled()
    } else {
        icons::pin()
    };
    let pin_color = if room.sticky {
        wp.icon_navy
    } else {
        Color {
            a: 0.55,
            ..wp.icon_navy
        }
    };
    let pin_btn = styled_tooltip(
        button(
            container(icons::icon(pin_icon, 13.0, pin_color))
                .width(Length::Fixed(22.0))
                .height(Length::Fixed(22.0))
                .center_x(Length::Fixed(22.0))
                .center_y(Length::Fixed(22.0)),
        )
        .padding(0)
        .style(move |_: &iced::Theme, _status: button::Status| button::Style {
            background: None,
            text_color: pin_color,
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        })
        .on_press(UiMessage::ToggleRoomPin(room.room_id)),
        if room.sticky { s.unpin_room } else { s.pin_room },
        tooltip::Position::Top,
    );

    let mut full_row = row![]
        .spacing(2)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fixed(row_h));

    if indent_px > 0.0 {
        full_row = full_row.push(space().width(Length::Fixed(indent_px)));
    }

    full_row
        .push(room_btn_el)
        .push(pin_btn)
        .into()
}

#[allow(clippy::too_many_arguments)]
fn render_folder_branch<'a>(
    state: &'a NativeAppState,
    node: &FolderNode,
    depth: usize,
    room_map: &HashMap<u64, &'a RoomItem>,
    filter: RoomFilter,
    norm_query: &str,
    filter_active: bool,
    compact: bool,
    lang: Language,
    wp: WebSidebarPalette,
    s: &'static i18n::Strings,
) -> Vec<Element<'a, UiMessage>> {
    let self_matches = folder_name_matches_query(&node.name, norm_query);
    let child_query = if self_matches { "" } else { norm_query };
    let (subtree_count, subtree_unread, subtree_mentions) =
        folder_subtree_stats(state, node, room_map, filter, child_query, s);

    if filter_active && subtree_count == 0 && !(self_matches && filter == RoomFilter::All) {
        return Vec::new();
    }

    let is_collapsed = !filter_active && state.folder_prefs().collapsed.contains(&node.id);
    let indent_px = (depth.min(MAX_VISUAL_TREE_DEPTH) as f32) * TREE_INDENT_STEP_PX;

    let chevron = if is_collapsed {
        icons::chevron_right()
    } else {
        icons::chevron_down()
    };

    let avail_px = (state.effective_sidebar_width() - indent_px - 78.0).max(48.0);
    let (folder_label, folder_trunc) = truncate_for_px(&node.name, avail_px, 12.0);

    let mut header_left = row![
        icons::icon(chevron, 11.0, wp.text_secondary),
        container(
            text(folder_label)
                .size(12)
                .font(theme::font_semibold())
                .color(wp.text_primary)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill)
        .clip(true),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if subtree_mentions > 0 {
        header_left = header_left.push(
            container(
                text("TO")
                    .size(9)
                    .font(theme::font_bold())
                    .color(wp.mention_fg)
                    .wrapping(text::Wrapping::None),
            )
            .padding([1, 4])
            .style(move |_: &iced::Theme| container::Style {
                background: Some(Background::Color(wp.mention_bg)),
                text_color: Some(wp.mention_fg),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 8.0.into(),
                },
                snap: true,
                ..Default::default()
            }),
        );
    }

    if subtree_unread > 0 {
        header_left = header_left.push(
            container(
                text(format_badge_count(subtree_unread))
                    .size(9.5)
                    .font(theme::font_bold())
                    .color(Color::WHITE)
                    .wrapping(text::Wrapping::None),
            )
            .padding([1, 5])
            .style(move |_: &iced::Theme| container::Style {
                background: Some(Background::Color(wp.unread_pink)),
                text_color: Some(Color::WHITE),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 8.0.into(),
                },
                snap: true,
                ..Default::default()
            }),
        );
    }

    let toggle_btn = button(header_left)
        .padding([4, 6])
        .width(Length::Fill)
        .height(Length::Fixed(30.0))
        .style(move |_: &iced::Theme, status: button::Status| {
            let bg = if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                Some(Background::Color(wp.row_hover))
            } else {
                None
            };
            button::Style {
                background: bg,
                text_color: wp.text_primary,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 3.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        })
        .on_press(UiMessage::ToggleFolderCollapse(node.id.clone()));

    let toggle_el: Element<'a, UiMessage> = if folder_trunc {
        styled_tooltip(toggle_btn, node.name.clone(), tooltip::Position::Right)
    } else {
        toggle_btn.into()
    };

    let is_menu_open = state.open_folder_menu_id.as_deref() == Some(node.id.as_str());
    let more_btn = styled_tooltip(
        button(
            container(icons::icon(
                icons::more_horizontal(),
                12.0,
                if is_menu_open {
                    wp.icon_navy
                } else {
                    wp.text_muted
                },
            ))
            .width(Length::Fixed(22.0))
            .height(Length::Fixed(22.0))
            .center_x(Length::Fixed(22.0))
            .center_y(Length::Fixed(22.0)),
        )
        .padding(0)
        .style(theme::toolbar_button(is_menu_open))
        .on_press(UiMessage::ToggleFolderMenu(Some(node.id.clone()))),
        folder_actions_tooltip(lang),
        tooltip::Position::Top,
    );

    let mut header_row = row![]
        .spacing(2)
        .align_y(Alignment::Center)
        .width(Length::Fill);
    if indent_px > 0.0 {
        header_row = header_row.push(space().width(Length::Fixed(indent_px)));
    }
    header_row = header_row.push(toggle_el).push(more_btn);

    let mut out: Vec<Element<'a, UiMessage>> = vec![header_row.into()];

    if is_menu_open {
        let menu_item = |icon_h: iced::widget::svg::Handle,
                         tint: Color,
                         label: &'a str,
                         msg: UiMessage|
         -> Element<'a, UiMessage> {
            button(
                row![
                    icons::icon(icon_h, 12.0, tint),
                    web_text(label)
                        .size(12)
                        .color(wp.text_primary)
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
                    wp.icon_navy,
                    s.add_subfolder,
                    UiMessage::OpenCreateSubfolder {
                        parent_id: node.id.clone(),
                    },
                ),
                menu_item(
                    icons::reparent(),
                    wp.text_secondary,
                    reparent_folder_label(lang),
                    UiMessage::OpenReparentFolder {
                        folder_id: node.id.clone(),
                    },
                ),
                menu_item(
                    icons::edit(),
                    wp.text_secondary,
                    edit_folder_label(lang),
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
        .style(move |_: &iced::Theme| container::Style {
            background: Some(Background::Color(wp.card_bg)),
            text_color: Some(wp.text_primary),
            border: Border {
                color: wp.divider,
                width: 1.0,
                radius: 4.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        });

        out.push(
            container(menu_card)
                .padding(Padding {
                    top: 2.0,
                    right: 4.0,
                    bottom: 4.0,
                    left: (indent_px + 12.0).min(64.0),
                })
                .width(Length::Fill)
                .into(),
        );
    }

    if !is_collapsed {
        for child in &node.children {
            out.extend(render_folder_branch(
                state,
                child,
                depth + 1,
                room_map,
                filter,
                child_query,
                filter_active,
                compact,
                lang,
                wp,
                s,
            ));
        }

        let direct_rooms = direct_rooms_in_folder(state, node, room_map, filter, child_query, s);
        for room in direct_rooms {
            out.push(render_web_room_row(state, room, depth + 1, compact, wp, s));
        }
    }

    out
}

fn render_chat_mode<'a>(
    state: &'a NativeAppState,
    unique_rooms: &[&'a RoomItem],
    lang: Language,
    wp: WebSidebarPalette,
    s: &'static i18n::Strings,
) -> Element<'a, UiMessage> {
    let compact = state.config.compact_mode;
    let filter = state.room_filter;
    let norm_query = normalize_search(state.sidebar_search.trim());
    let filter_active = !norm_query.is_empty() || filter != RoomFilter::All;

    // 1. 44px Filter / Category Bar (`[Home]` + `Category | {current filter} ▾` + `+ Folder` + `+ Group`)
    let my_chat_room_id = find_my_chat_room_id(&state.rooms);
    let is_my_chat_active =
        my_chat_room_id.is_some() && state.active_room_id == my_chat_room_id;
    let home_color = my_chat_home_icon_color(is_my_chat_active, wp);
    let home_msg = match my_chat_room_id {
        Some(rid) => UiMessage::SelectRoom(rid),
        None => UiMessage::SetRoomFilter(RoomFilter::MyChat),
    };
    let home_btn = styled_tooltip(
        button(
            container(icons::icon(SIDEBAR_HOME_ICON.clone(), 15.0, home_color))
                .width(Length::Fixed(26.0))
                .height(Length::Fixed(26.0))
                .center_x(Length::Fixed(26.0))
                .center_y(Length::Fixed(26.0)),
        )
        .padding(0)
        .style(move |_: &iced::Theme, status: button::Status| {
            let (bg, border_color) = if is_my_chat_active {
                (Some(Background::Color(wp.row_active_bg)), wp.row_active_border)
            } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                (Some(Background::Color(wp.row_hover)), Color::TRANSPARENT)
            } else {
                (None, Color::TRANSPARENT)
            };
            button::Style {
                background: bg,
                text_color: home_color,
                border: Border {
                    color: border_color,
                    width: if is_my_chat_active { 1.0 } else { 0.0 },
                    radius: 4.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        })
        .on_press(home_msg),
        my_chat_home_tooltip(lang),
        tooltip::Position::Bottom,
    );

    let category_btn = button(
        row![
            text(format!(
                "{} | {}",
                category_prefix(lang),
                filter_label(lang, filter)
            ))
            .size(13)
            .font(theme::font_semibold())
            .color(wp.icon_navy)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
            icons::icon(
                if state.web_category_dropdown_open {
                    icons::chevron_up()
                } else {
                    icons::chevron_down()
                },
                12.0,
                wp.icon_navy,
            ),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([5, 5])
    .style(theme::ghost_button)
    .on_press(UiMessage::WebToggleCategoryDropdown);

    let new_folder_btn = styled_tooltip(
        button(icons::icon(icons::folder_plus(), 15.0, wp.icon_navy))
            .padding([5, 5])
            .style(theme::ghost_button)
            .on_press(UiMessage::OpenCreateSubfolder {
                parent_id: String::new(),
            }),
        new_folder_tooltip(lang),
        tooltip::Position::Bottom,
    );

    let new_group_btn = styled_tooltip(
        button(icons::icon(icons::plus(), 16.0, wp.icon_navy))
            .padding([5, 5])
            .style(theme::ghost_button)
            .on_press(UiMessage::OpenCreateGroupModal),
        s.new_group_chat,
        tooltip::Position::Bottom,
    );

    let category_bar = container(
        row![
            home_btn,
            category_btn,
            space::horizontal(),
            new_folder_btn,
            new_group_btn,
        ]
        .spacing(2)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding([6, 10])
    .width(Length::Fill)
    .height(Length::Fixed(44.0));

    // Compact always-ready filter search bar (`#FFFFFF`/`#182D46`, `1px #D2DBE5`, `4px` radius)
    let mut search_bar_row = row![
        text_input(filter_input_placeholder(lang), &state.sidebar_search)
            .on_input(UiMessage::SidebarSearchChanged)
            .font(theme::active_ui_font())
            .padding([4, 8])
            .size(12)
            .width(Length::Fill)
            .style(move |_: &iced::Theme, status: text_input::Status| {
                let border_color = match status {
                    text_input::Status::Focused { .. } => wp.tab_active_border,
                    _ => wp.divider,
                };
                text_input::Style {
                    background: Background::Color(wp.card_bg),
                    border: Border {
                        color: border_color,
                        width: 1.0,
                        radius: 4.0.into(),
                    },
                    icon: wp.text_muted,
                    placeholder: wp.text_muted,
                    value: wp.text_primary,
                    selection: wp.row_active_bg,
                }
            }),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if !state.sidebar_search.is_empty() {
        search_bar_row = search_bar_row.push(
            button(icons::icon(icons::close(), 12.0, wp.text_muted))
                .padding([4, 5])
                .style(theme::ghost_button)
                .on_press(UiMessage::SidebarSearchChanged(String::new())),
        );
    }

    let mut top_section = column![
        category_bar,
        container(search_bar_row).padding(Padding {
            top: 0.0,
            right: 8.0,
            bottom: 6.0,
            left: 8.0,
        }),
    ]
    .spacing(0)
    .width(Length::Fill);

    // Inline Category / Status Filter Dropdown when open
    if state.web_category_dropdown_open {
        let mut pills = row![].spacing(4);
        for &f in WEB_STATUS_FILTERS {
            let active = filter == f;
            let pill_bg = if active {
                if wp.is_dark {
                    theme::hex(0x2E5190)
                } else {
                    theme::hex(0x1A51B7)
                }
            } else {
                wp.tab_inactive_bg
            };
            let pill_fg = if active { Color::WHITE } else { wp.text_primary };
            let pill_border = if active { pill_bg } else { wp.divider };

            pills = pills.push(
                button(
                    web_text(filter_label(lang, f))
                        .size(11)
                        .color(pill_fg)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([3, 8])
                .style(move |_: &iced::Theme, status: button::Status| {
                    let bg = if active {
                        pill_bg
                    } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                        wp.row_hover
                    } else {
                        pill_bg
                    };
                    button::Style {
                        background: Some(Background::Color(bg)),
                        text_color: pill_fg,
                        border: Border {
                            color: pill_border,
                            width: 1.0,
                            radius: 3.0.into(),
                        },
                        shadow: Shadow::default(),
                        snap: true,
                    }
                })
                .on_press(UiMessage::SetRoomFilter(f)),
            );
        }

        let dropdown_card = container(pills.wrap().vertical_spacing(4))
            .padding([8, 8])
            .width(Length::Fill)
            .style(move |_: &iced::Theme| container::Style {
                background: Some(Background::Color(wp.card_bg)),
                text_color: Some(wp.text_primary),
                border: Border {
                    color: wp.divider,
                    width: 1.0,
                    radius: 4.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            });

        top_section = top_section.push(
            container(dropdown_card).padding(Padding {
                top: 0.0,
                right: 8.0,
                bottom: 6.0,
                left: 8.0,
            }),
        );
    }

    // 2. Scrollable Room List: Folder Tree -> 1px divider -> Uncategorized Chats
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

    let room_map: HashMap<u64, &'a RoomItem> =
        unique_rooms.iter().map(|r| (r.room_id, *r)).collect();

    let mut folder_elements: Vec<Element<'a, UiMessage>> = Vec::new();
    for node in effective_tree {
        folder_elements.extend(render_folder_branch(
            state,
            node,
            0,
            &room_map,
            filter,
            &norm_query,
            filter_active,
            compact,
            lang,
            wp,
            s,
        ));
    }

    let categorized_ids = all_categorized_room_ids(effective_tree);
    let uncategorized: Vec<&'a RoomItem> = sort_room_refs(
        unique_rooms
            .iter()
            .copied()
            .filter(|r| !categorized_ids.contains(&r.room_id))
            .filter(|r| room_matches(state, r, filter, &norm_query, s))
            .collect(),
    );

    let mut list_col = column![].spacing(1).padding([2, 6]).width(Length::Fill);
    let has_folders = !folder_elements.is_empty();

    if has_folders {
        for el in folder_elements {
            list_col = list_col.push(el);
        }
    }

    if !uncategorized.is_empty() {
        if has_folders {
            let div_color = wp.divider;
            list_col = list_col.push(
                container(rule::horizontal(1).style(move |_: &iced::Theme| rule::Style {
                    color: div_color,
                    radius: 0.0.into(),
                    fill_mode: rule::FillMode::Full,
                    snap: true,
                }))
                .padding([8, 4]),
            );
        }

        list_col = list_col.push(
            container(
                text(s.uncategorized_chats)
                    .size(12)
                    .font(theme::font_semibold())
                    .color(wp.text_primary)
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced),
            )
            .padding(Padding {
                top: if has_folders { 4.0 } else { 8.0 },
                right: 8.0,
                bottom: 6.0,
                left: 8.0,
            }),
        );

        for room in uncategorized {
            list_col = list_col.push(render_web_room_row(state, room, 0, compact, wp, s));
        }
    } else if !has_folders {
        list_col = list_col.push(
            container(
                column![
                    icons::icon(icons::search(), 20.0, wp.text_muted),
                    web_text(s.no_rooms_found)
                        .size(12)
                        .color(wp.text_muted)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(6)
                .align_x(Alignment::Center),
            )
            .padding([28, 12])
            .center_x(Length::Fill),
        );
    }

    let scroll = scrollable(list_col)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .width(Length::Fill)
        .height(Length::Fill);

    column![top_section, scroll]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn render_mentions_mode<'a>(
    state: &'a NativeAppState,
    unique_rooms: &[&'a RoomItem],
    lang: Language,
    wp: WebSidebarPalette,
    s: &'static i18n::Strings,
) -> Element<'a, UiMessage> {
    let compact = state.config.compact_mode;
    let mut mention_rooms: Vec<&'a RoomItem> = unique_rooms
        .iter()
        .copied()
        .filter(|r| r.mention_num > 0)
        .collect();
    mention_rooms.sort_by(|a, b| {
        a.is_muted
            .cmp(&b.is_muted)
            .then_with(|| b.mention_num.cmp(&a.mention_num))
            .then_with(|| b.last_update_time.cmp(&a.last_update_time))
    });

    let mut list_col = column![].spacing(1).padding([6, 6]).width(Length::Fill);
    if mention_rooms.is_empty() {
        list_col = list_col.push(
            container(
                column![
                    icons::icon(icons::at_sign(), 22.0, wp.text_muted),
                    web_text(no_unread_mentions_label(lang))
                        .size(12)
                        .color(wp.text_muted)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(8)
                .align_x(Alignment::Center),
            )
            .padding([32, 16])
            .center_x(Length::Fill),
        );
    } else {
        for room in mention_rooms {
            list_col = list_col.push(render_web_room_row(state, room, 0, compact, wp, s));
        }
    }

    scrollable(list_col)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn render_bookmarks_mode<'a>(
    state: &'a NativeAppState,
    lang: Language,
    wp: WebSidebarPalette,
) -> Element<'a, UiMessage> {
    let header_bar = container(
        row![
            text(format!(
                "{} ({})",
                mode_tab_label(lang, WebSidebarMode::Bookmark),
                state.bookmarks.len()
            ))
            .size(12)
            .font(theme::font_semibold())
            .color(wp.text_primary)
            .shaping(text::Shaping::Advanced),
            space::horizontal(),
            button(
                web_text(open_all_bookmarks_label(lang))
                    .size(11)
                    .color(wp.icon_navy)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([3, 6])
            .style(theme::ghost_button)
            .on_press(UiMessage::OpenTasksGlobalModal(TasksGlobalTab::Bookmarks)),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding(Padding {
        top: 10.0,
        right: 10.0,
        bottom: 6.0,
        left: 12.0,
    });

    let mut list_col = column![].spacing(6).padding([4, 8]).width(Length::Fill);

    if state.bookmarks.is_empty() {
        list_col = list_col.push(
            container(
                column![
                    icons::icon(icons::bookmark(), 22.0, wp.text_muted),
                    web_text(no_bookmarks_label(lang))
                        .size(12)
                        .color(wp.text_muted)
                        .shaping(text::Shaping::Advanced),
                    button(
                        web_text(open_all_bookmarks_label(lang))
                            .size(12)
                            .color(wp.icon_navy)
                            .shaping(text::Shaping::Advanced),
                    )
                    .padding([5, 10])
                    .style(move |_: &iced::Theme, status: button::Status| button::Style {
                        background: Some(Background::Color(
                            if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                                wp.row_hover
                            } else {
                                wp.card_bg
                            },
                        )),
                        text_color: wp.icon_navy,
                        border: Border {
                            color: wp.divider,
                            width: 1.0,
                            radius: 3.0.into(),
                        },
                        shadow: Shadow::default(),
                        snap: true,
                    })
                    .on_press(UiMessage::OpenTasksGlobalModal(TasksGlobalTab::Bookmarks)),
                ]
                .spacing(8)
                .align_x(Alignment::Center),
            )
            .padding([28, 12])
            .center_x(Length::Fill),
        );
    } else {
        let card_avail = (state.effective_sidebar_width() - 40.0).max(120.0);
        for bm in &state.bookmarks {
            let room_label = if bm.room_name.trim().is_empty() {
                format!("Room #{}", bm.room_id)
            } else {
                bm.room_name.trim().to_string()
            };
            let sender_label = if bm.sender_name.trim().is_empty() {
                state.resolve_account_name(bm.account_id)
            } else {
                bm.sender_name.trim().to_string()
            };
            let plain = bbcode::to_plain_text_resolved(&bm.body, lang.code(), |aid| {
                state.resolve_known_account_name(aid)
            });
            let (short_room, _) = truncate_for_px(&room_label, card_avail, 11.0);
            let (short_sender, _) = truncate_for_px(&sender_label, card_avail, 12.0);
            let (short_body, _) = truncate_for_px(&plain, card_avail * 1.8, 12.0);

            let bm_card = button(
                column![
                    web_text(short_room)
                        .size(11)
                        .color(wp.icon_navy)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced),
                    text(short_sender)
                        .size(12)
                        .font(theme::font_bold())
                        .color(wp.text_primary)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced),
                    web_text(short_body)
                        .size(12)
                        .color(wp.text_secondary)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(3)
                .width(Length::Fill),
            )
            .padding([8, 10])
            .width(Length::Fill)
            .style(move |_: &iced::Theme, status: button::Status| button::Style {
                background: Some(Background::Color(
                    if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                        wp.row_active_bg
                    } else {
                        wp.card_bg
                    },
                )),
                text_color: wp.text_primary,
                border: Border {
                    color: if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                        wp.row_active_border
                    } else {
                        wp.divider
                    },
                    width: 1.0,
                    radius: 4.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            })
            .on_press(UiMessage::JumpToMessage {
                room_id: bm.room_id,
                message_id: bm.message_id.clone(),
            });

            list_col = list_col.push(bm_card);
        }
    }

    let scroll = scrollable(list_col)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .width(Length::Fill)
        .height(Length::Fill);

    column![header_bar, scroll]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Renders the live Chatwork Web Left Sidebar (`260px` / `state.effective_sidebar_width()`).
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let wp = web_sidebar_palette(state.is_dark());
    let lang = resolve_language(state);
    let s = i18n::strings(lang);

    let mut unique_rooms: Vec<&'a RoomItem> = Vec::with_capacity(state.rooms.len());
    let mut seen_ids: HashSet<u64> = HashSet::with_capacity(state.rooms.len());
    for room in &state.rooms {
        if seen_ids.insert(room.room_id) {
            unique_rooms.push(room);
        }
    }

    let unmuted_mention_rooms = unique_rooms
        .iter()
        .filter(|r| !r.is_muted && r.mention_num > 0)
        .count();

    // Top 49px 3-Tab Mode Switcher (`Chat` | `Mentions` | `Bookmark`) + 1px bottom rule aligned with Room Header
    let tab_strip = container(
        row![
            render_mode_tab(
                WebSidebarMode::Chat,
                state.web_sidebar_mode == WebSidebarMode::Chat,
                lang,
                unmuted_mention_rooms,
                wp,
            ),
            render_mode_tab(
                WebSidebarMode::Mentions,
                state.web_sidebar_mode == WebSidebarMode::Mentions,
                lang,
                unmuted_mention_rooms,
                wp,
            ),
            render_mode_tab(
                WebSidebarMode::Bookmark,
                state.web_sidebar_mode == WebSidebarMode::Bookmark,
                lang,
                unmuted_mention_rooms,
                wp,
            ),
        ]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fixed(48.0)),
    )
    .width(Length::Fill)
    .height(Length::Fixed(48.0))
    .style(move |_: &iced::Theme| container::Style {
        background: Some(Background::Color(wp.tab_bar_bg)),
        snap: true,
        ..Default::default()
    });

    let tab_bottom_border = rule::horizontal(1).style(move |_: &iced::Theme| rule::Style {
        color: wp.bar_bottom_border,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    });

    let mode_body = match state.web_sidebar_mode {
        WebSidebarMode::Chat => render_chat_mode(state, &unique_rooms, lang, wp, s),
        WebSidebarMode::Mentions => render_mentions_mode(state, &unique_rooms, lang, wp, s),
        WebSidebarMode::Bookmark => render_bookmarks_mode(state, lang, wp),
    };

    container(
        column![tab_strip, tab_bottom_border, mode_body]
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fixed(state.effective_sidebar_width()))
    .height(Length::Fill)
    .style(move |_: &iced::Theme| container::Style {
        background: Some(Background::Color(wp.sidebar_bg)),
        text_color: Some(wp.text_primary),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_classic_sidebar_palettes_metrics_and_labels_match_live_maruni() {
        let light = web_sidebar_palette(false);
        let dark = web_sidebar_palette(true);

        assert_eq!(light.sidebar_bg, theme::hex(0xEBEFF4));
        assert_eq!(light.tab_bar_bg, Color::WHITE);
        assert_eq!(light.row_active_border, theme::hex(0x2E508E));
        assert_eq!(light.mention_bg, theme::hex(0x57CAB3));
        assert_eq!(light.unread_pink, theme::hex(0xDF266A));
        assert_eq!(light.icon_navy, theme::hex(0x2A477F));

        assert_eq!(dark.sidebar_bg, theme::hex(0x0D1723));
        assert_eq!(dark.tab_bar_bg, theme::hex(0x182D46));
        assert_eq!(dark.row_active_bg, theme::hex(0x09275A));
        assert_eq!(dark.row_active_border, theme::hex(0x78A7FF));
        assert_eq!(dark.icon_navy, theme::hex(0x86A9BB));

        assert_eq!(row_metrics(false), (44.0, 28.0));
        assert_eq!(row_metrics(true), (34.0, 22.0));

        for lang in [Language::Vi, Language::En, Language::Ja] {
            for mode in [
                WebSidebarMode::Chat,
                WebSidebarMode::Mentions,
                WebSidebarMode::Bookmark,
            ] {
                assert!(!mode_tab_label(lang, mode).is_empty());
            }
            for &filter in WEB_STATUS_FILTERS {
                assert!(!filter_label(lang, filter).is_empty());
            }
            assert!(!my_chat_home_tooltip(lang).is_empty());
        }

        // Home / My Chat quick button target & highlight colors
        let rooms = vec![
            RoomItem {
                room_id: 10,
                room_type: RoomType::Group,
                ..Default::default()
            },
            RoomItem {
                room_id: 42,
                room_type: RoomType::My,
                ..Default::default()
            },
        ];
        assert_eq!(find_my_chat_room_id(&rooms), Some(42));
        assert_eq!(find_my_chat_room_id(&rooms[..1]), None);
        assert_eq!(my_chat_home_icon_color(true, light), theme::hex(0x2A477F));
        assert_eq!(my_chat_home_icon_color(true, dark), theme::hex(0x78A7FF));
        let _home_svg = SIDEBAR_HOME_ICON.clone();
    }
}
