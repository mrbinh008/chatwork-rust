//! 100% Dedicated Chatwork Web Classic UI (`www.chatwork.com` Maruni Light & Dark).
//!
//! Completely detached from the default THK-Chat layout: reproduces live Chatwork Web's
//! exact 48px navy global header, 3-tab left sidebar (`Chat` / `Mentions` / `Bookmark`),
//! full-span 49px room header over BOTH center timeline and right panel, open timeline
//! with bottom-right hover toolbar, 3-part composer with sidebar/right-panel collapse
//! strips, and continuous single-flow right panel (`Chatwork AI` + `Description` + `Tasks`).

pub mod composer;
pub mod header;
pub mod right_panel;
pub mod room_header;
pub mod sidebar;
pub mod timeline;

use std::borrow::Cow;
use std::time::Duration;

use iced::widget::{column, container, image, mouse_area, row, space, stack, text, tooltip};
use iced::{Background, Color, ContentFit, Element, Length, mouse};

use crate::domain::i18n::{self, Language, LanguageSetting};
use crate::ui::state::{NativeAppState, RoomItem, RoomType, UiMessage};
use crate::ui::theme;

/// Root workspace view for `Chatwork Web 100%` (Light & Dark Maruni).
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let is_dark = state.is_dark();
    let canvas_bg = if is_dark {
        theme::hex(0x13202F)
    } else {
        theme::hex(0xF8FAFC)
    };

    // Fixed-depth 2-slot center column (timeline + mention overlay, composer) so Iced
    // NEVER resets `Scrollable` state when switching rooms or expanding/hiding the composer.
    let composer_hidden = state.active_room().is_none_or(|r| r.is_readonly());
    let (timeline_h, composer_h) = if composer_hidden {
        (Length::Fill, Length::Fixed(0.0))
    } else if state.composer.expanded {
        (Length::FillPortion(25), Length::FillPortion(75))
    } else {
        (Length::Fill, Length::Shrink)
    };

    let center_col = container(
        column![
            container(
                stack![
                    timeline::view(state),
                    crate::ui::composer::mention_overlay(state),
                ]
                .width(Length::Fill)
                .height(Length::Fill),
            )
            .width(Length::Fill)
            .height(timeline_h),
            container(composer::view(state))
                .width(Length::Fill)
                .height(composer_h)
                .clip(composer_hidden),
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_: &iced::Theme| container::Style {
        background: Some(Background::Color(canvas_bg)),
        snap: true,
        ..Default::default()
    });

    let mut content_row = row![center_col]
        .width(Length::Fill)
        .height(Length::Fill);

    if state.config.show_right_panel {
        let right_splitter = render_resize_splitter(
            state.resizing_right_panel,
            is_dark,
            UiMessage::StartResizeRightPanel,
        );
        content_row = content_row
            .push(right_splitter)
            .push(right_panel::view(state));
    }

    // Right side of the sidebar: FULL-SPAN 49px room header spanning BOTH timeline & right panel!
    let right_workspace = column![
        room_header::view(state),
        content_row,
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    let mut body_row = row![].width(Length::Fill).height(Length::Fill);
    if !state.web_sidebar_collapsed {
        let left_splitter = render_resize_splitter(
            state.resizing_sidebar,
            is_dark,
            UiMessage::StartResizeSidebar,
        );
        body_row = body_row
            .push(sidebar::view(state))
            .push(left_splitter);
    }
    body_row = body_row.push(right_workspace);

    let mut main_col = column![].width(Length::Fill).height(Length::Fill);
    if state.config.show_header {
        main_col = main_col.push(header::view(state));
    }
    main_col = main_col.push(
        container(body_row)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_: &iced::Theme| container::Style {
                background: Some(Background::Color(canvas_bg)),
                snap: true,
                ..Default::default()
            }),
    );

    main_col.into()
}

/// Subtle transparent 4px resize splitter (zero harsh vertical divider; highlights only while dragging).
fn render_resize_splitter<'a>(
    is_dragging: bool,
    is_dark: bool,
    on_press: UiMessage,
) -> Element<'a, UiMessage> {
    let bg = if is_dragging {
        Some(Background::Color(if is_dark {
            theme::hex_alpha(0x78A7FF, 0.45)
        } else {
            theme::hex_alpha(0x2E5190, 0.35)
        }))
    } else {
        None
    };

    mouse_area(
        container(space().width(Length::Fixed(4.0)).height(Length::Fill))
            .width(Length::Fixed(4.0))
            .height(Length::Fill)
            .style(move |_: &iced::Theme| container::Style {
                background: bg,
                snap: true,
                ..Default::default()
            }),
    )
    .interaction(mouse::Interaction::ResizingHorizontally)
    .on_press(on_press)
    .into()
}

// =============================================================================
// Shared Web Classic UI Helpers (used by header, sidebar, room_header)
// =============================================================================

pub(super) fn resolve_language(state: &NativeAppState) -> Language {
    let setting = LanguageSetting::from_code(state.config.language.code());
    Language::resolve(setting, state.config.local_language.as_deref())
}

pub(super) fn format_badge_count(count: u32) -> String {
    if count > 99 {
        "99+".to_string()
    } else {
        count.to_string()
    }
}

/// Smooth analytical-AA circular avatar (pre-masked by `media_cache`, `FilterMethod::Linear`, no hard SDF `border_radius`).
pub(super) fn render_avatar<'a>(
    state: &'a NativeAppState,
    url: &str,
    name: &str,
    seed_id: u64,
    size: f32,
) -> Element<'a, UiMessage> {
    if let Some(handle) = state.media_handle(url) {
        image(handle.clone())
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .content_fit(ContentFit::Cover)
            .filter_method(image::FilterMethod::Linear)
            .into()
    } else {
        container(
            text(theme::initials(name))
                .size((size * 0.40).max(9.0))
                .font(theme::font_bold())
                .wrapping(text::Wrapping::None),
        )
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .style(theme::avatar_circle(theme::avatar_color(seed_id)))
        .into()
    }
}

pub(super) fn resolve_room_display_name(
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

pub(super) fn resolve_room_avatar_url<'a>(
    state: &'a NativeAppState,
    room: &'a RoomItem,
) -> Cow<'a, str> {
    let trimmed = room.icon_url.trim();
    if !trimmed.is_empty() {
        return Cow::Borrowed(trimmed);
    }
    match room.room_type {
        RoomType::My => {
            let my_id = state.my_account_id();
            if my_id > 0 {
                Cow::Owned(state.resolve_account_avatar_url(my_id))
            } else {
                Cow::Borrowed(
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
                Cow::Owned(state.resolve_account_avatar_url(pid))
            } else {
                Cow::Borrowed("")
            }
        }
        RoomType::Group => Cow::Borrowed(""),
    }
}

fn char_width_units(c: char) -> f32 {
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

/// Proportional sans-serif single-line truncation returning `(display_text, was_truncated)`.
pub(super) fn truncate_for_px(input: &str, available_px: f32, font_px: f32) -> (String, bool) {
    let single_line = input.replace(['\r', '\n'], " ");
    let trimmed = single_line.trim();
    let unit_px = (font_px * 0.56).max(5.0);
    let max_units = (available_px / unit_px).max(4.0);

    let total_units: f32 = trimmed.chars().map(char_width_units).sum();
    if total_units <= max_units {
        return (trimmed.to_string(), false);
    }

    let budget = (max_units - 1.0).max(2.0);
    let mut acc = 0.0f32;
    let mut out = String::new();
    for ch in trimmed.chars() {
        let w = char_width_units(ch);
        if acc + w > budget && !out.is_empty() {
            break;
        }
        out.push(ch);
        acc += w;
    }
    (format!("{}…", out.trim_end()), true)
}

pub(super) fn web_text<'a>(content: impl text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    text(content).font(theme::active_ui_font())
}

pub(super) fn styled_tooltip<'a>(
    content: impl Into<Element<'a, UiMessage>>,
    label: impl Into<String>,
    pos: tooltip::Position,
) -> Element<'a, UiMessage> {
    tooltip(
        content,
        container(
            web_text(label.into())
                .size(11)
                .color(Color::WHITE)
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        pos,
    )
    .delay(Duration::from_millis(320))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::ui::state::ContactItem;

    #[test]
    fn badge_formatting_and_proportional_truncation_behave_cleanly() {
        assert_eq!(format_badge_count(0), "0");
        assert_eq!(format_badge_count(88), "88");
        assert_eq!(format_badge_count(99), "99");
        assert_eq!(format_badge_count(120), "99+");

        let (fit, fit_trunc) = truncate_for_px("Source Code Review", 200.0, 12.0);
        assert!(!fit_trunc);
        assert_eq!(fit, "Source Code Review");

        let (jp, jp_trunc) = truncate_for_px("案件管理システム【Hanoi】開発プロジェクト", 90.0, 12.0);
        assert!(jp_trunc);
        assert!(jp.ends_with('…'));
    }

    #[test]
    fn resolves_direct_and_my_chat_display_names() {
        let mut state = NativeAppState::new(AppConfig::default());
        state.contacts.push(ContactItem {
            account_id: 42,
            name: "Nguyen Huu Binh".into(),
            ..Default::default()
        });
        let s = i18n::strings(Language::En);

        let dm = RoomItem {
            room_id: 1,
            room_type: RoomType::Direct,
            direct_partner_id: Some(42),
            ..Default::default()
        };
        assert_eq!(resolve_room_display_name(&state, &dm, s), "Nguyen Huu Binh");

        let my = RoomItem {
            room_id: 2,
            room_type: RoomType::My,
            ..Default::default()
        };
        assert_eq!(resolve_room_display_name(&state, &my, s), s.my_chat);
    }
}
