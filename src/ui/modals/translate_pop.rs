//! Vietnamese Translation modal/popover (100% parity with `src/injected.js`
//! lines 2906-3043).
//!
//! Displays the detected source language badge, balanced scrollable original &
//! translated Vietnamese text areas, "📋 Sao chép", "💬 Trích dẫn vào ô chat",
//! and detailed per-provider errors with "🔄 Thử lại".

use iced::widget::{button, column, container, row, rule, scrollable, text};
use iced::{Alignment, Element, Length, Padding};

use crate::domain::i18n::Language;
use crate::ui::icons;
use crate::ui::modals::{
    clamp_modal_bounds, modal_card_compact, resolve_language, resolve_strings,
};
use crate::ui::state::{NativeAppState, TranslatePopoverState, UiMessage};
use crate::ui::theme::{self, ChatworkPalette};

/// Maps ISO source language code to Vietnamese display label (parity with `src/injected.js`).
pub fn detected_language_label<'a>(code: Option<&'a str>, fallback: &'a str) -> &'a str {
    let Some(raw) = code.map(str::trim).filter(|s| !s.is_empty()) else {
        return fallback;
    };
    match raw {
        "ja" | "ja-JP" => "Tiếng Nhật",
        "en" | "en-US" | "en-GB" => "Tiếng Anh",
        "zh" | "zh-CN" | "zh-Hans" => "Tiếng Trung",
        "zh-TW" | "zh-Hant" => "Tiếng Trung (Phồn thể)",
        "ko" | "ko-KR" => "Tiếng Hàn",
        "fr" | "fr-FR" => "Tiếng Pháp",
        "de" | "de-DE" => "Tiếng Đức",
        "ru" | "ru-RU" => "Tiếng Nga",
        "es" | "es-ES" => "Tiếng Tây Ban Nha",
        "th" | "th-TH" => "Tiếng Thái",
        "vi" | "vi-VN" => "Tiếng Việt",
        other => other,
    }
}

pub fn view<'a>(
    state: &'a NativeAppState,
    modal: &'a TranslatePopoverState,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let s = resolve_strings(state);
    let lang = resolve_language(state);
    let has_result = modal.translated_text.is_some() && !modal.loading;

    // Derive balanced scrollable pane caps from the viewport-clamped modal height
    let (_, clamped_h) = clamp_modal_bounds(state, 560.0, 560.0);
    let avail_body = (clamped_h - 140.0).max(160.0);
    let orig_max_h = (avail_body * 0.28).clamp(58.0, 110.0);
    let result_max_h = (avail_body * 0.62).clamp(110.0, 290.0);
    let err_max_h = (avail_body * 0.50).clamp(90.0, 190.0);

    let mut header_row = row![icons::icon(
        icons::translate(),
        18.0,
        palette.accent_primary
    )]
    .spacing(8)
    .align_y(Alignment::Center);

    if has_result {
        let lang_label =
            detected_language_label(modal.source_lang.as_deref(), s.translate_auto_lang);
        header_row = header_row
            .push(
                text(s.translate_result_title)
                    .size(15.5)
                    .font(theme::font_semibold())
                    .color(palette.text_primary)
                    .shaping(text::Shaping::Advanced),
            )
            .push(
                container(
                    text(lang_label)
                        .size(11)
                        .font(theme::font_semibold())
                        .color(palette.accent_primary)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([2, 8])
                .style(theme::reply_pill),
            );
    } else {
        header_row = header_row.push(
            text(s.translate_to_vi_title)
                .size(15.5)
                .font(theme::font_semibold())
                .color(palette.text_primary)
                .shaping(text::Shaping::Advanced),
        );
    }

    let mut body = column![].spacing(10).width(Length::Fill);

    // Original source text strip (balanced bounded scroll)
    if !modal.source_text.trim().is_empty() {
        let orig_label = match lang {
            Language::Vi => "Văn bản gốc",
            Language::Ja => "原文",
            Language::En => "Original text",
        };
        let orig_box = container(
            column![
                text(orig_label)
                    .size(10.5)
                    .font(theme::font_semibold())
                    .color(palette.text_muted)
                    .shaping(text::Shaping::Advanced),
                container(
                    scrollable(
                        container(
                            text(&modal.source_text)
                                .size(12)
                                .color(palette.text_secondary)
                                .wrapping(text::Wrapping::WordOrGlyph)
                                .shaping(text::Shaping::Advanced),
                        )
                        .width(Length::Fill)
                        .padding(Padding {
                            top: 0.0,
                            right: 8.0,
                            bottom: 0.0,
                            left: 0.0,
                        }),
                    )
                    .width(Length::Fill)
                    .height(Length::Shrink)
                    .direction(theme::thin_scrollbar())
                    .style(theme::thin_scrollable),
                )
                .width(Length::Fill)
                .max_height(orig_max_h),
            ]
            .spacing(4)
            .width(Length::Fill),
        )
        .width(Length::Fill)
        .padding([8, 10])
        .style(theme::subtle_card);
        body = body.push(orig_box);
    }

    // Main translation state: Loading / Result / Error
    if modal.loading {
        let loading_box = container(
            row![
                icons::icon(icons::translate(), 18.0, palette.accent_primary),
                text(s.translate_loading)
                    .size(13)
                    .color(palette.text_secondary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([22, 14])
        .center_x(Length::Fill)
        .style(theme::subtle_card);
        body = body.push(loading_box);
    } else if let Some(translated) = &modal.translated_text {
        let result_box = container(
            container(
                scrollable(
                    container(
                        text(translated)
                            .size(13.5)
                            .color(palette.text_primary)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .shaping(text::Shaping::Advanced),
                    )
                    .width(Length::Fill)
                    .padding(Padding {
                        top: 0.0,
                        right: 8.0,
                        bottom: 0.0,
                        left: 0.0,
                    }),
                )
                .width(Length::Fill)
                .height(Length::Shrink)
                .direction(theme::thin_scrollbar())
                .style(theme::thin_scrollable),
            )
            .width(Length::Fill)
            .max_height(result_max_h),
        )
        .width(Length::Fill)
        .padding([12, 14])
        .style(theme::translation_box);
        body = body.push(result_box);
    } else {
        // Detailed per-provider error view (matching src/injected.js lines 3026-3039)
        let mut err_list = column![].spacing(4).width(Length::Fill);
        if modal.provider_errors.is_empty() {
            err_list = err_list.push(
                text("• Lỗi không xác định")
                    .size(12)
                    .color(palette.danger)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            );
        } else {
            for detail in &modal.provider_errors {
                err_list = err_list.push(
                    text(format!("• {}: {}", detail.provider, detail.message))
                        .size(12)
                        .color(palette.danger)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                );
            }
        }

        let err_card = container(
            column![
                row![
                    icons::icon(icons::alert(), 16.0, palette.danger),
                    text(format!("❌ {}", s.translate_error_title))
                        .size(13.5)
                        .font(theme::font_bold())
                        .color(palette.danger)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                text(s.translate_error_desc)
                    .size(12)
                    .color(palette.text_secondary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
                rule::horizontal(1).style(theme::subtle_rule),
                container(
                    scrollable(container(err_list).width(Length::Fill).padding(Padding {
                        top: 0.0,
                        right: 8.0,
                        bottom: 0.0,
                        left: 0.0,
                    }))
                    .width(Length::Fill)
                    .height(Length::Shrink)
                    .direction(theme::thin_scrollbar())
                    .style(theme::thin_scrollable),
                )
                .max_height(err_max_h)
                .width(Length::Fill),
            ]
            .spacing(8)
            .width(Length::Fill),
        )
        .width(Length::Fill)
        .padding([12, 14])
        .style(theme::danger_banner);

        body = body.push(err_card);
    }

    // Footer toolbar: primary/copy actions left (wrapping cleanly), Close button right
    let mut left_actions = row![].spacing(8).align_y(Alignment::Center);

    if let Some(translated) = modal.translated_text.as_ref().filter(|_| !modal.loading) {
        let copy_btn = button(
            row![
                icons::icon(icons::copy(), 13.5, palette.text_primary),
                text(format!("📋 {}", s.translate_copy))
                    .size(12.5)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::secondary_button)
        .on_press(UiMessage::CopyPlainText(translated.clone()));

        let can_quote = modal.target_room_id.or(state.active_room_id).is_some();
        let mut quote_btn = button(
            row![
                icons::icon(icons::quote(), 13.5, palette.text_on_accent),
                text(format!("💬 {}", s.translate_quote_to_chat))
                    .size(12.5)
                    .font(theme::font_semibold())
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::primary_button);
        if can_quote {
            quote_btn = quote_btn.on_press(UiMessage::QuoteTranslationToChat(translated.clone()));
        }

        left_actions = left_actions.push(copy_btn).push(quote_btn);
    } else if !modal.loading {
        let retry_btn = button(
            row![
                icons::icon(icons::refresh(), 13.5, palette.text_on_accent),
                text(format!("🔄 {}", s.translate_retry))
                    .size(12.5)
                    .font(theme::font_semibold())
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 14])
        .style(theme::primary_button)
        .on_press(UiMessage::RetryTranslatePopover);

        left_actions = left_actions.push(retry_btn);
    }

    let footer = row![
        container(left_actions.wrap().vertical_spacing(6)).width(Length::Fill),
        button(text(s.close).size(12.5).shaping(text::Shaping::Advanced))
            .padding([7, 14])
            .style(theme::secondary_button)
            .on_press(UiMessage::CloseModal),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    modal_card_compact(
        state,
        palette,
        header_row.into(),
        body.into(),
        Some(footer.into()),
        560.0,
        560.0,
    )
}
