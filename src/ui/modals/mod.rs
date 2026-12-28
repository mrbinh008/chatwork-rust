//! Modal dialogs, popovers, and secondary management screens for THK-Chat Native UI (Iced 0.14).
//!
//! Provides:
//! - Dimmed modal backdrop with click-outside-to-close (`opaque` + `mouse_area`)
//! - Viewport-clamped sizing (`clamp_modal_bounds`) accounting for `zoom_factor`
//! - Bounded fixed-height (`modal_card`) and shrink-to-content (`modal_card_compact`)
//!   elevated card shells whose footers are NEVER clipped off-screen
//! - Escape-key helpers (`handle_escape` / `should_close_on_escape`)
//! - Dispatcher (`view`) rendering every variant of `ActiveModal`
//! - Built-in `ConfirmDeleteMessage` & `About` dialogs

mod api_usage;
pub mod contacts;
pub mod files_manager;
pub mod folder_editor;
pub mod member_action;
pub mod preview_msg;
pub mod room_settings;
pub mod schedule_modal;
pub mod search;
pub mod settings;
pub mod shortcuts_guide;
pub mod tasks_global;
pub mod translate_pop;
pub mod update_modal;

use chrono::{DateTime, Local};
use iced::widget::{
    button, center, column, container, mouse_area, opaque, row, rule, scrollable, space, text,
};
use iced::{Alignment, Element, Length};

use crate::app::{APP_NAME, APP_VERSION};
use crate::config::AppLanguage;
use crate::domain::bbcode;
use crate::domain::i18n::{self, Language, LanguageSetting, Strings};
use crate::ui::icons;
use crate::ui::state::{ActiveModal, NativeAppState, UiMessage};
use crate::ui::theme::{self, ChatworkPalette};

const GITHUB_REPO_URL: &str = "https://github.com/mrbinh008/chatwork-rust";

/// Compute viewport-clamped `(width, height)` in logical Iced pixels, accounting for
/// `state.config.zoom_factor` and leaving a `48px` total margin around the dialog.
pub fn clamp_modal_bounds(state: &NativeAppState, target_w: f32, target_h: f32) -> (f32, f32) {
    let zoom = (state.config.zoom_factor as f32).clamp(0.5, 2.0);
    let logical_w = if state.window_size.width > 0.0 {
        state.window_size.width / zoom
    } else {
        1280.0 / zoom
    };
    let logical_h = if state.window_size.height > 0.0 {
        state.window_size.height / zoom
    } else {
        820.0 / zoom
    };
    let avail_w = (logical_w - 48.0).max(320.0);
    let avail_h = (logical_h - 48.0).max(260.0);
    (target_w.min(avail_w), target_h.min(avail_h))
}

/// Renders the currently active modal overlaid on a dimmed backdrop, or `None` when no modal is open.
///
/// Clicking the dimmed backdrop outside the elevated dialog card emits [`UiMessage::CloseModal`],
/// while clicks inside the card are captured by `opaque` so they never leak to the underlying UI.
pub fn view<'a>(state: &'a NativeAppState) -> Option<Element<'a, UiMessage>> {
    let palette = theme::palette(state.is_dark());

    let card: Element<'a, UiMessage> = match &state.active_modal {
        ActiveModal::None => return None,
        ActiveModal::GlobalSearch(modal) => search::view(state, modal, &palette),
        ActiveModal::FileManager(modal) => files_manager::view(state, modal, &palette),
        ActiveModal::FolderEditor(modal) => folder_editor::view(state, modal, &palette),
        ActiveModal::MessagePreview(modal) => preview_msg::view(state, modal, &palette),
        ActiveModal::TranslatePopover(modal) => translate_pop::view(state, modal, &palette),
        ActiveModal::TasksAndBookmarks(modal) => tasks_global::view(state, modal),
        ActiveModal::TaskEditor(modal) => tasks_global::view_task_editor(state, modal),
        ActiveModal::Contacts(modal) => contacts::view(state, modal),
        ActiveModal::RoomSettings(modal) => room_settings::view(state, modal),
        ActiveModal::Settings(modal) => settings::view(state, modal),
        ActiveModal::ScheduleMessage(modal) => schedule_modal::view_schedule_editor(state, modal),
        ActiveModal::ScheduledList(modal) => schedule_modal::view_scheduled_list(state, modal),
        ActiveModal::Update(modal) => update_modal::view(state, modal),
        ActiveModal::ConfirmDeleteMessage {
            room_id,
            message_id,
            snippet,
        } => view_confirm_delete_message(state, *room_id, message_id, snippet, &palette),
        ActiveModal::About => view_about(state, &palette),
        ActiveModal::ShortcutsGuide => shortcuts_guide::view(state, &palette),
        ActiveModal::MemberAction(modal) => member_action::view(state, modal, &palette),
    };

    let dialog = opaque(card);
    let backdrop = mouse_area(
        container(center(dialog))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(20)
            .style(theme::modal_backdrop),
    )
    .on_press(UiMessage::CloseModal);

    Some(opaque(backdrop))
}

/// Returns whether pressing `Escape` should close the active modal directly.
#[allow(dead_code)]
pub fn should_close_on_escape(state: &NativeAppState) -> bool {
    match &state.active_modal {
        ActiveModal::None => false,
        ActiveModal::Settings(s) if s.recording_shortcut.is_some() => false,
        _ => true,
    }
}

/// Maps an `Escape` key press to the appropriate modal message, respecting
/// sub-states like shortcut recording and in-modal file preview navigation.
pub fn handle_escape(state: &NativeAppState) -> Option<UiMessage> {
    match &state.active_modal {
        ActiveModal::None => None,
        ActiveModal::Settings(s) if s.recording_shortcut.is_some() => {
            Some(UiMessage::SettingsCancelRecordShortcut)
        }
        ActiveModal::FileManager(f) if f.previewing_file.is_some() => {
            Some(UiMessage::FileManagerBackToList)
        }
        ActiveModal::ScheduleMessage(_) | ActiveModal::ScheduledList(_) => {
            Some(UiMessage::CloseModal)
        }
        _ => Some(UiMessage::CloseModal),
    }
}

/// Elevated bounded-height modal card shell for scrollable/list/preview/editor dialogs.
///
/// Header (`padding([12, 18])`), `Length::Fill` body (`padding([14, 18])`), and optional
/// footer (`1px` rule + `padding([10, 18])`) live inside a viewport-clamped `(card_w, card_h)`
/// box so the footer is ALWAYS pinned cleanly at the bottom and never clipped off-screen.
pub fn modal_card<'a>(
    state: &'a NativeAppState,
    palette: &ChatworkPalette,
    title_content: Element<'a, UiMessage>,
    body: Element<'a, UiMessage>,
    footer: Option<Element<'a, UiMessage>>,
    target_width: f32,
    target_height: f32,
) -> Element<'a, UiMessage> {
    let (card_w, card_h) = clamp_modal_bounds(state, target_width, target_height);

    let close_btn = button(icons::icon(icons::close(), 16.0, palette.text_secondary))
        .padding(6)
        .style(theme::ghost_button)
        .on_press(UiMessage::CloseModal);

    let header = container(
        row![
            container(title_content).width(Length::Fill).clip(true),
            close_btn,
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([12, 18]);

    let mut content = column![
        header,
        rule::horizontal(1).style(theme::subtle_rule),
        container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([14, 18]),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    if let Some(footer_el) = footer {
        content = content
            .push(rule::horizontal(1).style(theme::subtle_rule))
            .push(container(footer_el).width(Length::Fill).padding([10, 18]));
    }

    container(content)
        .width(Length::Fixed(card_w))
        .height(Length::Fixed(card_h))
        .clip(true)
        .style(theme::modal_card)
        .into()
}

/// Elevated shrink-to-content modal card shell for compact dialogs (`ConfirmDeleteMessage`,
/// `About`, `TranslatePopover`).
///
/// Wraps `body` inside a viewport-bounded scrollable container so short dialogs hug their
/// content tightly while tall content or high zoom factors scroll smoothly without ever
/// pushing the footer off-screen.
pub fn modal_card_compact<'a>(
    state: &'a NativeAppState,
    palette: &ChatworkPalette,
    title_content: Element<'a, UiMessage>,
    body: Element<'a, UiMessage>,
    footer: Option<Element<'a, UiMessage>>,
    target_width: f32,
    max_target_height: f32,
) -> Element<'a, UiMessage> {
    let (card_w, max_h) = clamp_modal_bounds(state, target_width, max_target_height);
    let chrome_reserve = if footer.is_some() { 118.0 } else { 62.0 };
    let body_max_h = (max_h - chrome_reserve).max(120.0);

    let close_btn = button(icons::icon(icons::close(), 16.0, palette.text_secondary))
        .padding(6)
        .style(theme::ghost_button)
        .on_press(UiMessage::CloseModal);

    let header = container(
        row![
            container(title_content).width(Length::Fill).clip(true),
            close_btn,
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([12, 18]);

    let bounded_body = container(
        scrollable(container(body).width(Length::Fill).padding([14, 18]))
            .width(Length::Fill)
            .height(Length::Shrink)
            .direction(theme::thin_scrollbar())
            .style(theme::thin_scrollable),
    )
    .width(Length::Fill)
    .max_height(body_max_h);

    let mut content = column![
        header,
        rule::horizontal(1).style(theme::subtle_rule),
        bounded_body,
    ]
    .width(Length::Fill);

    if let Some(footer_el) = footer {
        content = content
            .push(rule::horizontal(1).style(theme::subtle_rule))
            .push(container(footer_el).width(Length::Fill).padding([10, 18]));
    }

    container(content)
        .width(Length::Fixed(card_w))
        .max_height(max_h)
        .clip(true)
        .style(theme::modal_card)
        .into()
}

/// Resolve the active concrete [`Language`] from `state.config.language`.
pub fn resolve_language(state: &NativeAppState) -> Language {
    let setting = match state.config.language {
        AppLanguage::Auto => LanguageSetting::Auto,
        AppLanguage::Vi => LanguageSetting::Vi,
        AppLanguage::En => LanguageSetting::En,
        AppLanguage::Ja => LanguageSetting::Ja,
    };
    Language::resolve(setting, state.config.local_language.as_deref())
}

/// Resolve the localized [`Strings`] table for the active language.
pub fn resolve_strings(state: &NativeAppState) -> &'static Strings {
    i18n::strings(resolve_language(state))
}

/// Slim vertical + horizontal scrollbars for wide previews (zoomed images, code, XLSX tables).
pub fn thin_both_scrollbars() -> scrollable::Direction {
    let bar = scrollable::Scrollbar::new()
        .width(6)
        .margin(1)
        .scroller_width(6);
    scrollable::Direction::Both {
        vertical: bar,
        horizontal: bar,
    }
}

/// Slim horizontal-only scrollbar for slide/sheet tab strips.
pub fn thin_horizontal_scrollbar() -> scrollable::Direction {
    scrollable::Direction::Horizontal(
        scrollable::Scrollbar::new()
            .width(5)
            .margin(1)
            .scroller_width(5),
    )
}

/// Format a Unix timestamp (seconds or milliseconds) as `YYYY/MM/DD HH:MM`.
pub fn format_timestamp(raw_ts: i64) -> String {
    if raw_ts <= 0 {
        return String::new();
    }
    let secs = if raw_ts > 1_000_000_000_000 {
        raw_ts / 1000
    } else {
        raw_ts
    };
    DateTime::from_timestamp(secs, 0)
        .map(|dt| dt.with_timezone(&Local).format("%Y/%m/%d %H:%M").to_string())
        .unwrap_or_default()
}

/// Format a Unix timestamp (seconds or milliseconds) as `YYYY/MM/DD`.
pub fn format_date_short(raw_ts: i64) -> String {
    if raw_ts <= 0 {
        return String::new();
    }
    let secs = if raw_ts > 1_000_000_000_000 {
        raw_ts / 1000
    } else {
        raw_ts
    };
    DateTime::from_timestamp(secs, 0)
        .map(|dt| dt.with_timezone(&Local).format("%Y/%m/%d").to_string())
        .unwrap_or_default()
}

/// Format byte sizes cleanly (`B`, `KB`, `MB`, `GB`).
pub fn format_filesize(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn view_confirm_delete_message<'a>(
    state: &'a NativeAppState,
    _room_id: u64,
    _message_id: &'a str,
    snippet: &'a str,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let s = resolve_strings(state);

    let title_row = row![
        icons::icon(icons::trash(), 18.0, palette.danger),
        text(s.delete)
            .size(16)
            .font(theme::font_semibold())
            .color(palette.text_primary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let cleaned = bbcode::to_plain_text(snippet);
    let preview_text = if cleaned.is_empty() {
        snippet.trim().to_string()
    } else {
        cleaned
    };

    let mut body = column![
        text(s.delete_message_confirm)
            .size(13.5)
            .color(palette.text_primary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(10)
    .width(Length::Fill);

    if !preview_text.is_empty() {
        let truncated: String = preview_text.chars().take(240).collect();
        let display = if preview_text.chars().count() > 240 {
            format!("{truncated}…")
        } else {
            truncated
        };
        body = body.push(
            container(
                text(display)
                    .size(12.5)
                    .color(palette.text_secondary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            )
            .width(Length::Fill)
            .padding([10, 12])
            .style(theme::subtle_card),
        );
    }

    let footer = row![
        space::horizontal(),
        button(text(s.cancel).size(12.5).shaping(text::Shaping::Advanced))
            .padding([7, 14])
            .style(theme::secondary_button)
            .on_press(UiMessage::CloseModal),
        button(
            row![
                icons::icon(icons::trash(), 14.0, theme::contrast_text_for(palette.danger)),
                text(s.delete)
                    .size(13)
                    .font(theme::font_semibold())
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 14])
        .style(theme::danger_button)
        .on_press(UiMessage::ConfirmDeleteMessage),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    modal_card_compact(
        state,
        palette,
        title_row.into(),
        body.into(),
        Some(footer.into()),
        460.0,
        380.0,
    )
}

fn view_about<'a>(
    state: &'a NativeAppState,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let s = resolve_strings(state);
    let lang = resolve_language(state);

    let title_row = row![
        icons::brand_icon(state.config.icon_variant().as_str(), 20.0),
        text(format!("{APP_NAME} Native"))
            .size(16)
            .font(theme::font_semibold())
            .color(palette.text_primary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let desc = match lang {
        Language::Vi => {
            "Ứng dụng Chatwork Native thuần Rust (Iced 0.14) tích hợp đầy đủ THK Toolkit: cây thư mục nhiều cấp, BBCode, dịch thuật, quản lý/xem trước file và cập nhật tự động."
        }
        Language::Ja => {
            "Pure Rust (Iced 0.14) ネイティブ Chatwork クライアント。THK Toolkit（多階層フォルダ、BBCode、翻訳、ファイル管理・プレビュー、自動更新）を完全統合。"
        }
        Language::En => {
            "Pure-Rust Native Chatwork client (Iced 0.14) with full THK Toolkit integration: nested folders, BBCode, Vietnamese translation, file manager/previewer, and OTA updates."
        }
    };

    let shortcuts_btn_label = match lang {
        Language::Vi => "Phím tắt",
        Language::Ja => "ショートカット",
        Language::En => "Shortcuts",
    };

    let actions = row![
        button(
            row![
                icons::icon(icons::keyboard(), 13.5, palette.text_primary),
                text(shortcuts_btn_label)
                    .size(12.5)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::secondary_button)
        .on_press(UiMessage::OpenShortcutsGuideModal),
        button(
            row![
                icons::icon(icons::refresh(), 13.5, palette.text_primary),
                text(s.check_updates)
                    .size(12.5)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::secondary_button)
        .on_press(UiMessage::OpenUpdateModal),
        button(
            row![
                icons::icon(icons::external_link(), 13.5, palette.text_primary),
                text(s.update_view_github)
                    .size(12.5)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::secondary_button)
        .on_press(UiMessage::OpenExternalUrl(GITHUB_REPO_URL.to_string())),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let body = column![
        row![
            icons::brand_icon(state.config.icon_variant().as_str(), 52.0),
            column![
                text(APP_NAME)
                    .size(18)
                    .font(theme::font_bold())
                    .color(palette.text_primary)
                    .shaping(text::Shaping::Advanced),
                text(format!("Version {APP_VERSION}"))
                    .size(12.5)
                    .color(palette.text_secondary),
            ]
            .spacing(3),
        ]
        .spacing(14)
        .align_y(Alignment::Center),
        text(desc)
            .size(13)
            .color(palette.text_secondary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
        actions,
    ]
    .spacing(14)
    .width(Length::Fill);

    let footer = row![
        space::horizontal(),
        button(text(s.close).size(12.5).shaping(text::Shaping::Advanced))
            .padding([7, 16])
            .style(theme::primary_button)
            .on_press(UiMessage::CloseModal),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    modal_card_compact(
        state,
        palette,
        title_row.into(),
        body.into(),
        Some(footer.into()),
        480.0,
        400.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::ui::state::{FileItem, FileManagerState, SettingsModalState};
    use iced::Size;

    #[test]
    fn clamp_modal_bounds_respects_viewport_and_zoom_factor() {
        let mut state = NativeAppState::new(AppConfig::default());
        state.window_size = Size::new(1280.0, 820.0);
        state.config.zoom_factor = 1.0;

        let (w, h) = clamp_modal_bounds(&state, 760.0, 640.0);
        assert_eq!(w, 760.0);
        assert_eq!(h, 640.0);

        // At 150% zoom: logical viewport is 853.33 x 546.67 -> clamped to <= 805.33 x 498.67
        state.config.zoom_factor = 1.5;
        let (zw, zh) = clamp_modal_bounds(&state, 860.0, 690.0);
        assert!(zw <= (1280.0 / 1.5 - 48.0) + 0.01);
        assert!(zh <= (820.0 / 1.5 - 48.0) + 0.01);
        assert!(zw >= 320.0 && zh >= 260.0);

        // Narrow window clamps cleanly without collapsing below minimum readable floor
        state.window_size = Size::new(400.0, 320.0);
        state.config.zoom_factor = 1.0;
        let (nw, nh) = clamp_modal_bounds(&state, 760.0, 640.0);
        assert_eq!(nw, 352.0);
        assert_eq!(nh, 272.0);
    }

    #[test]
    fn format_filesize_scales_units() {
        assert_eq!(format_filesize(512), "512 B");
        assert_eq!(format_filesize(2048), "2.0 KB");
        assert_eq!(format_filesize(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_filesize(2 * 1024 * 1024 * 1024), "2.0 GB");
    }

    #[test]
    fn escape_behavior_respects_shortcut_recording_and_file_preview() {
        let mut state = NativeAppState::new(AppConfig::default());
        assert!(!should_close_on_escape(&state));
        assert!(handle_escape(&state).is_none());

        state.active_modal = ActiveModal::About;
        assert!(should_close_on_escape(&state));
        assert!(matches!(handle_escape(&state), Some(UiMessage::CloseModal)));

        state.active_modal = ActiveModal::ShortcutsGuide;
        assert!(should_close_on_escape(&state));
        assert!(matches!(handle_escape(&state), Some(UiMessage::CloseModal)));

        state.active_modal = ActiveModal::ScheduledList(crate::ui::state::ScheduledListModalState::default());
        assert!(should_close_on_escape(&state));
        assert!(matches!(handle_escape(&state), Some(UiMessage::CloseModal)));

        state.active_modal = ActiveModal::MemberAction(crate::ui::state::MemberActionModalState::default());
        assert!(should_close_on_escape(&state));
        assert!(matches!(handle_escape(&state), Some(UiMessage::CloseModal)));

        state.active_modal = ActiveModal::Settings(SettingsModalState {
            recording_shortcut: Some("info".to_string()),
            ..SettingsModalState::default()
        });
        assert!(!should_close_on_escape(&state));
        assert!(matches!(
            handle_escape(&state),
            Some(UiMessage::SettingsCancelRecordShortcut)
        ));

        state.active_modal = ActiveModal::FileManager(FileManagerState {
            previewing_file: Some(FileItem {
                file_id: 42,
                filename: "spec.docx".to_string(),
                ..FileItem::default()
            }),
            ..FileManagerState::default()
        });
        assert!(matches!(
            handle_escape(&state),
            Some(UiMessage::FileManagerBackToList)
        ));
    }

    #[test]
    fn translate_language_labels_match_legacy_table() {
        assert_eq!(
            translate_pop::detected_language_label(Some("ja"), "Tự động"),
            "Tiếng Nhật"
        );
        assert_eq!(
            translate_pop::detected_language_label(Some("zh-CN"), "Tự động"),
            "Tiếng Trung"
        );
        assert_eq!(
            translate_pop::detected_language_label(None, "Tự động"),
            "Tự động"
        );
    }
}
