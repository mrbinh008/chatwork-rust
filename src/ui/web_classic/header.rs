//! 48px Global Header Bar for Chatwork Web Classic (`#13202F` Maruni Navy).
//!
//! Matches live `https://www.chatwork.com/` 1:1:
//! - Far-left: `#F03748` 4-petal Chatwork brand mark (`22px`) + bold white `"Chatwork"` (`16px`)
//! - Search box (`#182D46`, `1px rgba(89,128,172,0.5)`, `4px` radius, `32px` tall)
//! - Right utility cluster (`32×32` buttons, `20px` `#CADAF7` icons, `#DF266A` count badges)
//! - Far-right user profile trigger (`24px` smooth circular avatar + `14px` `#FFFFFF` display name + chevron)

use std::sync::LazyLock;

use iced::alignment::Vertical;
use iced::widget::{button, container, row, space, svg, text, text_input};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Padding, Shadow};

use crate::app::{APP_NAME, APP_VERSION};
use crate::domain::i18n::{self, Language};
use crate::ui::icons;
use crate::ui::state::{NativeAppState, SettingsTab, SyncStatus, TasksGlobalTab, UiMessage};
use crate::ui::theme;

use super::{
    format_badge_count, render_avatar, resolve_language, styled_tooltip, truncate_for_px, web_text,
};

/// Authentic Chatwork Web red 4-petal brand mark (`#F03748`).
static CHATWORK_WEB_BRAND_MARK: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">"##,
            r##"<path d="M6.9 2.9a4 4 0 1 0 0 8h4v-4a4 4 0 0 0-4-4Z" fill="#F03748"/>"##,
            r##"<path d="M17.1 2.9a4 4 0 0 0-4 4v4h4a4 4 0 1 0 0-8Z" fill="#F03748"/>"##,
            r##"<path d="M17.1 21.1a4 4 0 1 0 0-8h-4v4a4 4 0 0 0 4 4Z" fill="#F03748"/>"##,
            r##"<path d="M6.9 21.1a4 4 0 0 0 4-4v-4h-4a4 4 0 1 0 0 8Z" fill="#F03748"/>"##,
            r#"</svg>"#,
        )
        .as_bytes(),
    )
});

/// Crisp `panel-left-open` SVG icon shown at far-left of header ONLY when the left sidebar is collapsed.
static SIDEBAR_OPEN_ICON: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
            r#"<rect x="3" y="3" width="18" height="18" rx="2" ry="2"/>"#,
            r#"<line x1="9" y1="3" x2="9" y2="21"/>"#,
            r#"<polyline points="14 9 17 12 14 15"/>"#,
            r#"</svg>"#,
        )
        .as_bytes(),
    )
});

fn show_left_sidebar_tooltip(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Hiện sidebar trái",
        Language::En => "Show left sidebar",
        Language::Ja => "左サイドバーを表示",
    }
}

const HEADER_BG: Color = theme::hex(0x13202F);
const SEARCH_BG: Color = theme::hex(0x182D46);
const SEARCH_BORDER: Color = theme::hex_alpha(0x5980AC, 0.5);
const UTILITY_ICON: Color = theme::hex(0xCADAF7);
const BADGE_PINK: Color = theme::hex(0xDF266A);
const PLACEHOLDER_MUTED: Color = theme::hex(0x9FB4CA);

fn search_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tìm tin nhắn hoặc phòng chat",
        Language::En => "Type to search for chat/message",
        Language::Ja => "チャット・メッセージを検索",
    }
}

fn theme_toggle_tooltip(lang: Language, is_dark: bool) -> &'static str {
    match (lang, is_dark) {
        (Language::Vi, true) => "Chuyển sang Chatwork Web 100% (Sáng)",
        (Language::Vi, false) => "Chuyển sang Chatwork Web Dark 100% (Tối)",
        (Language::En, true) => "Switch to Chatwork Web 100% (Light)",
        (Language::En, false) => "Switch to Chatwork Web Dark 100% (Dark)",
        (Language::Ja, true) => "Chatwork Web 100%（ライト）に切替",
        (Language::Ja, false) => "Chatwork Web Dark 100%（ダーク）に切替",
    }
}

fn compute_search_width(logical_w: f32) -> f32 {
    if logical_w >= 1220.0 {
        376.0
    } else if logical_w >= 1020.0 {
        (logical_w * 0.28).clamp(240.0, 340.0)
    } else {
        (logical_w * 0.25).clamp(180.0, 240.0)
    }
}

fn pink_badge_style(_theme: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BADGE_PINK)),
        text_color: Some(Color::WHITE),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 9.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Renders the 48px live Chatwork Web Global Navigation Header.
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let lang = resolve_language(state);
    let s = i18n::strings(lang);
    let is_dark = state.is_dark();

    let zoom = (state.config.zoom_factor as f32).clamp(0.5, 2.0);
    let logical_w = (state.window_size.width / zoom).max(720.0);
    let search_w = compute_search_width(logical_w);

    // 1. Far-left Brand Mark (`22px`) + bold white `"Chatwork"` (`16px`)
    let sync_label = match &state.sync_status {
        SyncStatus::Connected => s.connected,
        SyncStatus::Connecting => s.connecting,
        SyncStatus::Reconnecting { .. } => s.reconnecting,
        SyncStatus::Disconnected | SyncStatus::Error(_) => s.offline,
    };
    let is_disconnected = matches!(
        state.sync_status,
        SyncStatus::Disconnected | SyncStatus::Error(_)
    );

    let brand_btn = styled_tooltip(
        button(
            row![
                svg(CHATWORK_WEB_BRAND_MARK.clone())
                    .width(Length::Fixed(22.0))
                    .height(Length::Fixed(22.0))
                    .content_fit(ContentFit::Contain),
                text("Chatwork")
                    .size(16)
                    .font(theme::font_bold())
                    .color(Color::WHITE)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .padding([4, 4])
        .style(theme::header_icon_button)
        .on_press(if is_disconnected {
            UiMessage::RetryReconnect
        } else {
            UiMessage::OpenAboutModal
        }),
        format!("{APP_NAME} v{APP_VERSION} · {sync_label}"),
        iced::widget::tooltip::Position::Bottom,
    );

    // 2. Live Global Search Box (`32px` tall, `#182D46`, `1px rgba(89,128,172,0.5)`, `4px` radius)
    let has_query = !state.header_search_query.is_empty();
    let search_icon_msg = if !state.header_search_query.trim().is_empty() {
        UiMessage::HeaderSearchSubmit
    } else {
        UiMessage::OpenGlobalSearch
    };

    let search_icon_btn = button(icons::icon(icons::search(), 16.0, Color::WHITE))
        .padding([4, 6])
        .style(theme::header_icon_button)
        .on_press(search_icon_msg);

    let search_input = text_input(search_placeholder(lang), &state.header_search_query)
        .id(state.header_search_input_id.clone())
        .on_input(UiMessage::HeaderSearchQueryChanged)
        .on_submit(UiMessage::HeaderSearchSubmit)
        .font(theme::active_ui_font())
        .size(13)
        .padding([4, 4])
        .width(Length::Fill)
        .style(|_theme: &iced::Theme, _status: text_input::Status| text_input::Style {
            background: Background::Color(Color::TRANSPARENT),
            border: Border::default(),
            icon: PLACEHOLDER_MUTED,
            placeholder: PLACEHOLDER_MUTED,
            value: Color::WHITE,
            selection: theme::hex(0x2E5190),
        });

    let mut search_inner = row![search_icon_btn, search_input]
        .spacing(2)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    if has_query {
        search_inner = search_inner.push(
            button(icons::icon(icons::close(), 12.0, UTILITY_ICON))
                .padding([4, 6])
                .style(theme::header_icon_button)
                .on_press(UiMessage::HeaderSearchQueryChanged(String::new())),
        );
    }

    let search_box = container(search_inner)
        .padding([0, 4])
        .width(Length::Fixed(search_w))
        .height(Length::Fixed(32.0))
        .align_y(Vertical::Center)
        .style(|_: &iced::Theme| container::Style {
            background: Some(Background::Color(SEARCH_BG)),
            border: Border {
                color: SEARCH_BORDER,
                width: 1.0,
                radius: 4.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
            ..Default::default()
        });

    let mut left_group = row![].spacing(0).align_y(Alignment::Center);

    // Safety reopen button ONLY when left sidebar is collapsed (zero extra clutter when open)
    if state.web_sidebar_collapsed {
        let reopen_sidebar_btn = styled_tooltip(
            button(
                container(icons::icon(SIDEBAR_OPEN_ICON.clone(), 18.0, UTILITY_ICON))
                    .width(Length::Fixed(32.0))
                    .height(Length::Fixed(32.0))
                    .center_x(Length::Fixed(32.0))
                    .center_y(Length::Fixed(32.0)),
            )
            .padding(0)
            .style(theme::header_icon_button)
            .on_press(UiMessage::WebToggleSidebarCollapsed),
            show_left_sidebar_tooltip(lang),
            iced::widget::tooltip::Position::Bottom,
        );
        left_group = left_group.push(reopen_sidebar_btn).push(space().width(6.0));
    }

    left_group = left_group
        .push(brand_btn)
        .push(space().width(if logical_w >= 1000.0 { 24.0 } else { 12.0 }))
        .push(search_box);

    if state.offline_preview_mode {
        left_group = left_group.push(space().width(8.0)).push(
            container(
                text(s.offline)
                    .size(10)
                    .font(theme::font_bold())
                    .color(Color::WHITE)
                    .wrapping(text::Wrapping::None),
            )
            .padding([2, 6])
            .style(pink_badge_style),
        );
    }

    // 3. Right Utility Cluster (`32×32`, `20px` `#CADAF7` icons, `#DF266A` badges)
    let tasks_content: Element<'a, UiMessage> = if state.total_my_tasks_count > 0 {
        row![
            icons::icon(icons::tasks(), 19.0, UTILITY_ICON),
            container(
                text(format_badge_count(state.total_my_tasks_count))
                    .size(10)
                    .font(theme::font_bold())
                    .wrapping(text::Wrapping::None),
            )
            .padding([1, 5])
            .style(pink_badge_style),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
    } else {
        container(icons::icon(icons::tasks(), 19.0, UTILITY_ICON))
            .width(Length::Fixed(32.0))
            .height(Length::Fixed(32.0))
            .center_x(Length::Fixed(32.0))
            .center_y(Length::Fixed(32.0))
            .into()
    };
    let tasks_btn = styled_tooltip(
        button(tasks_content)
            .padding(if state.total_my_tasks_count > 0 {
                [4, 6]
            } else {
                [0, 0]
            })
            .height(Length::Fixed(32.0))
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenTasksGlobalModal(
                TasksGlobalTab::AssignedToMe,
            )),
        s.my_tasks,
        iced::widget::tooltip::Position::Bottom,
    );

    let bookmarks_btn = styled_tooltip(
        button(
            container(icons::icon(icons::bookmark(), 19.0, UTILITY_ICON))
                .width(Length::Fixed(32.0))
                .height(Length::Fixed(32.0))
                .center_x(Length::Fixed(32.0))
                .center_y(Length::Fixed(32.0)),
        )
        .padding(0)
        .style(theme::header_icon_button)
        .on_press(UiMessage::OpenTasksGlobalModal(TasksGlobalTab::Bookmarks)),
        s.bookmarks,
        iced::widget::tooltip::Position::Bottom,
    );

    let pending_contacts = state.incoming_requests.len() as u32;
    let contacts_content: Element<'a, UiMessage> = if pending_contacts > 0 {
        row![
            icons::icon(icons::contacts(), 19.0, UTILITY_ICON),
            container(
                text(format_badge_count(pending_contacts))
                    .size(10)
                    .font(theme::font_bold())
                    .wrapping(text::Wrapping::None),
            )
            .padding([1, 5])
            .style(pink_badge_style),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
    } else {
        container(icons::icon(icons::contacts(), 19.0, UTILITY_ICON))
            .width(Length::Fixed(32.0))
            .height(Length::Fixed(32.0))
            .center_x(Length::Fixed(32.0))
            .center_y(Length::Fixed(32.0))
            .into()
    };
    let contacts_btn = styled_tooltip(
        button(contacts_content)
            .padding(if pending_contacts > 0 { [4, 6] } else { [0, 0] })
            .height(Length::Fixed(32.0))
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenContactsModal),
        s.contacts,
        iced::widget::tooltip::Position::Bottom,
    );

    let theme_btn = styled_tooltip(
        button(
            container(icons::icon(
                if is_dark { icons::sun() } else { icons::moon() },
                19.0,
                UTILITY_ICON,
            ))
            .width(Length::Fixed(32.0))
            .height(Length::Fixed(32.0))
            .center_x(Length::Fixed(32.0))
            .center_y(Length::Fixed(32.0)),
        )
        .padding(0)
        .style(theme::header_icon_button)
        .on_press(UiMessage::QuickToggleTheme),
        theme_toggle_tooltip(lang, is_dark),
        iced::widget::tooltip::Position::Bottom,
    );

    let settings_btn = styled_tooltip(
        button(
            container(icons::icon(icons::settings(), 19.0, UTILITY_ICON))
                .width(Length::Fixed(32.0))
                .height(Length::Fixed(32.0))
                .center_x(Length::Fixed(32.0))
                .center_y(Length::Fixed(32.0)),
        )
        .padding(0)
        .style(theme::header_icon_button)
        .on_press(UiMessage::OpenSettingsModal(SettingsTab::General)),
        s.settings_title,
        iced::widget::tooltip::Position::Bottom,
    );

    // 4. Far-right User Profile Trigger (`24px` avatar + `14px` `#FFFFFF` display name + chevron)
    let profile_name = state
        .my_profile
        .as_ref()
        .map(|u| u.name.as_str())
        .filter(|n| !n.is_empty())
        .unwrap_or(s.profile);
    let profile_id = state.my_account_id();
    let profile_avatar_url = state
        .my_profile
        .as_ref()
        .map(|u| u.avatar_url.as_str())
        .unwrap_or("");

    let avatar_el = render_avatar(state, profile_avatar_url, profile_name, profile_id, 24.0);
    let mut profile_row = row![avatar_el].spacing(8).align_y(Alignment::Center);
    if logical_w >= 880.0 {
        let (display_name, _) = truncate_for_px(profile_name, 140.0, 14.0);
        profile_row = profile_row.push(
            web_text(display_name)
                .size(14)
                .color(Color::WHITE)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        );
    }
    profile_row = profile_row.push(icons::icon(icons::chevron_down(), 14.0, Color::WHITE));

    let profile_btn = button(profile_row)
        .height(Length::Fixed(32.0))
        .padding([4, 8])
        .style(if state.show_header_profile_menu {
            theme::header_active_button
        } else {
            theme::header_icon_button
        })
        .on_press(UiMessage::ToggleHeaderProfileMenu);

    let right_group = row![
        tasks_btn,
        bookmarks_btn,
        contacts_btn,
        theme_btn,
        settings_btn,
        space().width(4.0),
        profile_btn,
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    container(
        row![left_group, space::horizontal(), right_group]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .padding(Padding {
        top: 0.0,
        right: 10.0,
        bottom: 0.0,
        left: 20.0,
    })
    .width(Length::Fill)
    .height(Length::Fixed(48.0))
    .style(|_: &iced::Theme| container::Style {
        background: Some(Background::Color(HEADER_BG)),
        text_color: Some(Color::WHITE),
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
    fn web_classic_header_sizing_tokens_and_labels_match_spec() {
        assert_eq!(compute_search_width(1366.0), 376.0);
        assert!(compute_search_width(1080.0) >= 240.0);
        assert!(compute_search_width(800.0) >= 180.0);

        for lang in [Language::Vi, Language::En, Language::Ja] {
            assert!(!search_placeholder(lang).is_empty());
            assert!(!theme_toggle_tooltip(lang, false).is_empty());
            assert!(!theme_toggle_tooltip(lang, true).is_empty());
            assert!(!show_left_sidebar_tooltip(lang).is_empty());
        }

        assert_eq!(HEADER_BG, theme::hex(0x13202F));
        assert_eq!(SEARCH_BG, theme::hex(0x182D46));
        assert_eq!(UTILITY_ICON, theme::hex(0xCADAF7));
        assert_eq!(BADGE_PINK, theme::hex(0xDF266A));
        let _mark = CHATWORK_WEB_BRAND_MARK.clone();
        let _open_icon = SIDEBAR_OPEN_ICON.clone();
    }
}
