//! Live Chatwork BBCode Message Preview modal (100% parity with `src/injected.js`
//! lines 2526-2624).
//!
//! Reuses `crate::ui::message_card::render_bbcode_nodes` so rendered `[info]`,
//! `[title]`, `[code]`, `[qt]`, `[hr]`, `[To:]`, `[toall]`, `[rp]`, `[picon]`,
//! emoticons, links, and attachments look identical to the main timeline.

use iced::widget::{button, column, container, row, scrollable, space, text};
use iced::{Alignment, Element, Length, Padding};

use crate::domain::bbcode;
use crate::domain::i18n::Language;
use crate::ui::icons;
use crate::ui::message_card;
use crate::ui::modals::{modal_card, resolve_language, resolve_strings};
use crate::ui::state::{MessagePreviewState, NativeAppState, PreviewTarget, UiMessage};
use crate::ui::theme::{self, ChatworkPalette};

pub fn view<'a>(
    state: &'a NativeAppState,
    modal: &'a MessagePreviewState,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let s = resolve_strings(state);
    let lang = resolve_language(state);

    let char_count = modal.body.chars().count();
    let line_count = if modal.body.is_empty() {
        0
    } else {
        modal.body.lines().count().max(1)
    };
    let stats_badge = match lang {
        Language::Vi => format!("{char_count} ký tự • {line_count} dòng"),
        Language::Ja => format!("{char_count}文字 • {line_count}行"),
        Language::En => format!("{char_count} chars • {line_count} lines"),
    };

    let mut header_title = row![
        icons::icon(icons::preview(), 18.0, palette.accent_primary),
        text(s.preview_modal_title)
            .size(16)
            .font(theme::font_semibold())
            .color(palette.text_primary)
            .shaping(text::Shaping::Advanced),
        container(
            text(stats_badge)
                .size(11.5)
                .color(palette.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .padding([2, 8])
        .style(theme::muted_badge),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if modal.target != PreviewTarget::Composer {
        header_title = header_title.push(
            container(
                text(s.room_description)
                    .size(11)
                    .font(theme::font_semibold())
                    .color(palette.accent_primary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([2, 8])
            .style(theme::reply_pill),
        );
    }

    let room_id = state.active_room_id.unwrap_or(0);

    // Live BBCode AST preview reusing `message_card::render_bbcode_nodes`
    let rendered_preview: Element<'a, UiMessage> = if modal.body.trim().is_empty() {
        let empty_msg = match lang {
            Language::Vi => "Chưa có nội dung để xem trước.",
            Language::Ja => "プレビューする内容がありません。",
            Language::En => "Nothing to preview yet.",
        };
        container(
            text(empty_msg)
                .size(13)
                .color(palette.text_muted)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill)
        .padding(24)
        .center_x(Length::Fill)
        .into()
    } else {
        let nodes = bbcode::parse_bbcode(&modal.body);
        container(message_card::render_bbcode_nodes(state, &nodes, room_id))
            .width(Length::Fill)
            .padding(Padding {
                top: 12.0,
                right: 16.0,
                bottom: 12.0,
                left: 14.0,
            })
            .into()
    };

    let preview_height = if modal.show_raw {
        Length::FillPortion(6)
    } else {
        Length::Fill
    };

    let preview_box = container(
        scrollable(rendered_preview)
            .width(Length::Fill)
            .height(Length::Fill)
            .direction(theme::thin_scrollbar())
            .style(theme::thin_scrollable),
    )
    .width(Length::Fill)
    .height(preview_height)
    .style(theme::card);

    // Collapsible raw BBCode source viewer
    let chevron = if modal.show_raw {
        icons::chevron_down()
    } else {
        icons::chevron_right()
    };

    let raw_toggle = button(
        row![
            icons::icon(chevron, 14.0, palette.text_secondary),
            icons::icon(icons::code(), 14.0, palette.text_secondary),
            text(s.preview_raw_source)
                .size(12.5)
                .font(theme::font_semibold())
                .color(palette.text_secondary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([5, 8])
    .style(theme::ghost_button)
    .on_press(UiMessage::MessagePreviewToggleRaw);

    let mut body = column![preview_box, raw_toggle]
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill);

    if modal.show_raw {
        let raw_text = if modal.body.is_empty() {
            " "
        } else {
            modal.body.as_str()
        };
        let raw_box = container(
            scrollable(
                container(
                    text(raw_text)
                        .size(12)
                        .font(theme::font_mono())
                        .color(palette.text_primary)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                )
                .width(Length::Fill)
                .padding(Padding {
                    top: 10.0,
                    right: 14.0,
                    bottom: 10.0,
                    left: 12.0,
                }),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .direction(theme::thin_scrollbar())
            .style(theme::thin_scrollable),
        )
        .width(Length::Fill)
        .height(Length::FillPortion(4))
        .style(theme::code_block);

        body = body.push(raw_box);
    }

    // Footer: Copy code/source (left) | Close + Send Now (right)
    let copy_payload =
        bbcode::extract_code_tag_content(&modal.body).unwrap_or_else(|| modal.body.clone());

    let mut copy_btn = button(
        row![
            icons::icon(icons::copy(), 13.5, palette.text_primary),
            text(s.copy_code)
                .size(12.5)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 12])
    .style(theme::secondary_button);
    if !copy_payload.is_empty() {
        copy_btn = copy_btn.on_press(UiMessage::CopyPlainText(copy_payload));
    }

    let mut footer = row![
        copy_btn,
        space::horizontal(),
        button(
            text(format!("{} (Esc)", s.close))
                .size(12.5)
                .shaping(text::Shaping::Advanced),
        )
        .padding([7, 14])
        .style(theme::secondary_button)
        .on_press(UiMessage::CloseModal),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if modal.target == PreviewTarget::Composer {
        let can_send = !modal.body.trim().is_empty() && !state.composer.sending;
        let mut send_btn = button(
            row![
                icons::icon(icons::send(), 13.5, palette.text_on_accent),
                text(s.preview_send_now)
                    .size(12.5)
                    .font(theme::font_semibold())
                    .shaping(text::Shaping::Advanced),
                container(text("Ctrl+↵").size(10.5).font(theme::font_mono()))
                    .padding([1, 5])
                    .style(theme::header_bar),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 14])
        .style(theme::primary_button);
        if can_send {
            send_btn = send_btn.on_press(UiMessage::MessagePreviewSendNow);
        }
        footer = footer.push(send_btn);
    }

    modal_card(
        state,
        palette,
        header_title.wrap().vertical_spacing(4).into(),
        body.into(),
        Some(footer.into()),
        720.0,
        620.0,
    )
}
