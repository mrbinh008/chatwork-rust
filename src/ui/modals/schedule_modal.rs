//! Scheduled Messages Editor & Queue Management Modals (Iced 0.14).
//!
//! Renders:
//! - `ActiveModal::ScheduleMessage` (`view_schedule_editor`): pick a preset or custom
//!   local date/time, compose or edit message text, and queue for automatic sending.
//! - `ActiveModal::ScheduledList` (`view_scheduled_list`): inspect, filter, send now,
//!   edit, or cancel queued scheduled messages across rooms.

use chrono::Local;
use iced::border::Border;
use iced::widget::{
    button, column, container, row, scrollable, space, text, text_editor, text_input, Row,
};
use iced::{Alignment, Background, Element, Length, Padding, Shadow};

use crate::domain::i18n::Language;
use crate::domain::scheduled::{
    format_countdown, format_scheduled_display, parse_local_date_time, preset_in_minutes,
    preset_next_monday_9am, preset_tomorrow_9am, ScheduledMessage, ScheduledMessageStatus,
};
use crate::ui::icons;
use crate::ui::modals::{modal_card, resolve_language, resolve_strings};
use crate::ui::state::{
    NativeAppState, ScheduleMessageModalState, ScheduledListModalState, UiMessage,
};
use crate::ui::theme::{self, ChatworkPalette};

/// Render `ActiveModal::ScheduleMessage` (`540 × 520` clamped).
pub fn view_schedule_editor<'a>(
    state: &'a NativeAppState,
    modal: &'a ScheduleMessageModalState,
) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let lang = resolve_language(state);
    let s = resolve_strings(state);
    let now_ts = Local::now().timestamp();
    let is_editing = modal.editing_id.is_some();

    let modal_title = if is_editing {
        match lang {
            Language::Vi => "Sửa tin nhắn hẹn giờ",
            Language::Ja => "予約メッセージを編集",
            Language::En => "Edit Scheduled Message",
        }
    } else {
        match lang {
            Language::Vi => "Hẹn giờ gửi tin nhắn",
            Language::Ja => "メッセージ送信を予約",
            Language::En => "Schedule Message",
        }
    };

    let room_label = if !modal.room_name.trim().is_empty() {
        modal.room_name.as_str()
    } else {
        state
            .rooms
            .iter()
            .find(|r| r.room_id == modal.room_id)
            .map(|r| r.name.as_str())
            .unwrap_or("Room")
    };

    let title_row = row![
        icons::icon(icons::clock(), 18.0, p.accent_primary),
        text(modal_title)
            .size(16)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
        container(
            text(truncate_chars(room_label, 24))
                .size(11)
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .padding([2, 8])
        .style(theme::muted_badge),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // Quick presets row (wrapping)
    let presets_label = match lang {
        Language::Vi => "Chọn nhanh thời gian",
        Language::Ja => "クイック選択",
        Language::En => "Quick presets",
    };

    let preset_specs: [(&str, i64); 5] = [
        (
            match lang {
                Language::Vi => "+15 phút",
                Language::Ja => "+15分",
                Language::En => "+15 min",
            },
            preset_in_minutes(15),
        ),
        (
            match lang {
                Language::Vi => "+30 phút",
                Language::Ja => "+30分",
                Language::En => "+30 min",
            },
            preset_in_minutes(30),
        ),
        (
            match lang {
                Language::Vi => "+1 giờ",
                Language::Ja => "+1時間",
                Language::En => "+1 hour",
            },
            preset_in_minutes(60),
        ),
        (
            match lang {
                Language::Vi => "Sáng mai 09:00",
                Language::Ja => "明日 09:00",
                Language::En => "Tomorrow 09:00",
            },
            preset_tomorrow_9am(),
        ),
        (
            match lang {
                Language::Vi => "Thứ 2 tới 09:00",
                Language::Ja => "来週月曜 09:00",
                Language::En => "Next Mon 09:00",
            },
            preset_next_monday_9am(),
        ),
    ];

    let preset_buttons: Vec<Element<'a, UiMessage>> = preset_specs
        .into_iter()
        .map(|(label, ts)| {
            button(
                text(label)
                    .size(11.5)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([5, 10])
            .style(theme::secondary_button)
            .on_press(UiMessage::ScheduleModalApplyPreset(ts))
            .into()
        })
        .collect();

    let presets_section = column![
        text(presets_label)
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced),
        Row::with_children(preset_buttons)
            .spacing(6)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(6),
    ]
    .spacing(6)
    .width(Length::Fill);

    // Date & Time inputs side-by-side
    let date_label = match lang {
        Language::Vi => "Ngày gửi (YYYY-MM-DD)",
        Language::Ja => "送信日 (YYYY-MM-DD)",
        Language::En => "Send date (YYYY-MM-DD)",
    };
    let time_label = match lang {
        Language::Vi => "Giờ gửi (HH:MM)",
        Language::Ja => "送信時刻 (HH:MM)",
        Language::En => "Send time (HH:MM)",
    };

    let date_time_row = row![
        column![
            text(date_label)
                .size(11.5)
                .font(theme::font_semibold())
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
            text_input("2026-12-31", &modal.date_str)
                .on_input(UiMessage::ScheduleModalDateChanged)
                .on_submit(UiMessage::ScheduleModalSubmit)
                .padding([7, 10])
                .size(13)
                .style(theme::form_input),
        ]
        .spacing(4)
        .width(Length::FillPortion(3)),
        column![
            text(time_label)
                .size(11.5)
                .font(theme::font_semibold())
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
            text_input("09:00", &modal.time_str)
                .on_input(UiMessage::ScheduleModalTimeChanged)
                .on_submit(UiMessage::ScheduleModalSubmit)
                .padding([7, 10])
                .size(13)
                .style(theme::form_input),
        ]
        .spacing(4)
        .width(Length::FillPortion(2)),
    ]
    .spacing(10)
    .width(Length::Fill);

    // Live countdown preview or validation notice
    let schedule_preview: Element<'a, UiMessage> =
        match parse_local_date_time(&modal.date_str, &modal.time_str) {
            Ok(ts) if ts > now_ts => {
                let display = format_scheduled_display(ts);
                let countdown = format_countdown(ts, now_ts, lang);
                let summary = match lang {
                    Language::Vi => format!("Sẽ gửi lúc {display} · {countdown}"),
                    Language::Ja => format!("{display} に送信予定 · {countdown}"),
                    Language::En => format!("Will send at {display} · {countdown}"),
                };
                let bg = p.accent_soft;
                let border_c = p.accent_primary;
                let fg = p.accent_primary;
                container(
                    row![
                        icons::icon(icons::clock(), 14.0, fg),
                        text(summary)
                            .size(12)
                            .font(theme::font_semibold())
                            .color(fg)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center),
                )
                .padding([7, 11])
                .width(Length::Fill)
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(bg)),
                    text_color: Some(fg),
                    border: Border {
                        color: border_c,
                        width: 1.0,
                        radius: 7.0.into(),
                    },
                    shadow: Shadow::default(),
                    snap: true,
                })
                .into()
            }
            Ok(_) => {
                let past_msg = match lang {
                    Language::Vi => "Thời gian đã chọn nằm trong quá khứ — hãy chọn thời điểm tương lai.",
                    Language::Ja => "過去の時刻が指定されています。未来の日時を指定してください。",
                    Language::En => "Selected time is in the past — please pick a future time.",
                };
                error_banner(past_msg, &p)
            }
            Err(parse_err) => error_banner(&parse_err, &p),
        };

    // Message body editor
    let body_label = match lang {
        Language::Vi => "Nội dung tin nhắn",
        Language::Ja => "メッセージ内容",
        Language::En => "Message content",
    };
    let body_placeholder = match lang {
        Language::Vi => "Nhập nội dung tin nhắn cần hẹn giờ…",
        Language::Ja => "予約送信するメッセージを入力…",
        Language::En => "Type the message to schedule…",
    };

    let body_section = column![
        text(body_label)
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced),
        text_editor(&modal.body)
            .placeholder(body_placeholder)
            .on_action(UiMessage::ScheduleModalBodyAction)
            .height(Length::Fixed(126.0))
            .padding(10)
            .size(13)
            .style(theme::composer_editor),
    ]
    .spacing(5)
    .width(Length::Fill);

    // Subtle tray / background auto-send note
    let auto_send_note = match lang {
        Language::Vi => {
            "Tin nhắn hẹn giờ sẽ tự động được gửi đúng giờ khi THK-Chat đang chạy (kể cả khi thu gọn xuống khay hệ thống)."
        }
        Language::Ja => {
            "予約メッセージは THK-Chat の起動中（システムトレイ常駐中を含む）に自動で送信されます。"
        }
        Language::En => {
            "Scheduled messages send automatically while THK-Chat is running (including minimized to the system tray)."
        }
    };

    let note_card = container(
        row![
            icons::icon(icons::info_box(), 14.0, p.text_muted),
            text(auto_send_note)
                .size(11.5)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(8)
        .align_y(Alignment::Start),
    )
    .padding([8, 10])
    .width(Length::Fill)
    .style(theme::subtle_card);

    let mut form_col = column![presets_section, date_time_row, schedule_preview]
        .spacing(10)
        .width(Length::Fill);

    if let Some(err) = &modal.error {
        form_col = form_col.push(error_banner(err, &p));
    }

    form_col = form_col.push(body_section).push(note_card);

    let body = scrollable(
        container(form_col)
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: 8.0,
                bottom: 4.0,
                left: 0.0,
            }),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .direction(theme::thin_scrollbar())
    .style(theme::thin_scrollable);

    // Footer
    let submit_label = if is_editing {
        match lang {
            Language::Vi => "Lưu thay đổi",
            Language::Ja => "変更を保存",
            Language::En => "Save changes",
        }
    } else {
        match lang {
            Language::Vi => "Lên lịch gửi",
            Language::Ja => "送信を予約",
            Language::En => "Schedule send",
        }
    };

    let can_submit = !modal.body.text().trim().is_empty();
    let mut submit_btn = button(
        row![
            icons::icon(icons::clock(), 13.5, p.text_on_accent),
            text(submit_label)
                .size(12.5)
                .font(theme::font_semibold())
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 15])
    .style(theme::primary_button);

    if can_submit {
        submit_btn = submit_btn.on_press(UiMessage::ScheduleModalSubmit);
    }

    let footer = row![
        space::horizontal(),
        button(
            text(s.cancel)
                .size(12.5)
                .shaping(text::Shaping::Advanced),
        )
        .padding([7, 14])
        .style(theme::secondary_button)
        .on_press(UiMessage::CloseModal),
        submit_btn,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    modal_card(
        state,
        &p,
        title_row.into(),
        body.into(),
        Some(footer.into()),
        540.0,
        520.0,
    )
}

/// Render `ActiveModal::ScheduledList` (`680 × 580` clamped).
pub fn view_scheduled_list<'a>(
    state: &'a NativeAppState,
    modal: &'a ScheduledListModalState,
) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let lang = resolve_language(state);
    let s = resolve_strings(state);
    let now_ts = Local::now().timestamp();

    let total_pending = state.total_pending_scheduled_count();
    let title_text = match lang {
        Language::Vi => "Tin nhắn hẹn giờ",
        Language::Ja => "予約メッセージ",
        Language::En => "Scheduled Messages",
    };

    let mut title_row = row![
        icons::icon(icons::clock(), 18.0, p.accent_primary),
        text(title_text)
            .size(16)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if total_pending > 0 {
        title_row = title_row.push(
            container(
                text(total_pending.to_string())
                    .size(11)
                    .font(theme::font_bold()),
            )
            .padding([2, 7])
            .style(theme::unread_badge),
        );
    }

    // Filter controls: Current Room vs All Rooms + quick "New schedule" button
    let current_room_label = match lang {
        Language::Vi => "Phòng hiện tại",
        Language::Ja => "現在のルーム",
        Language::En => "Current room",
    };
    let all_rooms_label = match lang {
        Language::Vi => "Tất cả phòng",
        Language::Ja => "すべてのルーム",
        Language::En => "All rooms",
    };

    let current_room_count = state
        .active_room_id
        .map(|rid| {
            state
                .scheduled_messages
                .iter()
                .filter(|m| m.room_id == rid)
                .count()
        })
        .unwrap_or(0);
    let all_count = state.scheduled_messages.len();

    let mut filter_pills = row![
        filter_pill(
            format!("{current_room_label} ({current_room_count})"),
            modal.filter_current_room_only,
            UiMessage::ScheduledListFilterToggled(true),
        ),
        filter_pill(
            format!("{all_rooms_label} ({all_count})"),
            !modal.filter_current_room_only,
            UiMessage::ScheduledListFilterToggled(false),
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if state.active_room_id.is_some() {
        let new_label = match lang {
            Language::Vi => "Hẹn giờ mới",
            Language::Ja => "新規予約",
            Language::En => "New schedule",
        };
        filter_pills = filter_pills.push(space::horizontal()).push(
            button(
                row![
                    icons::icon(icons::plus(), 12.5, p.text_on_accent),
                    text(new_label)
                        .size(12)
                        .font(theme::font_semibold())
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([5, 11])
            .style(theme::primary_button)
            .on_press(UiMessage::OpenScheduleMessageModal),
        );
    }

    let items = collect_sorted_scheduled(
        &state.scheduled_messages,
        modal.filter_current_room_only,
        state.active_room_id,
    );
    let shown_count = items.len();

    let list_el: Element<'a, UiMessage> = if items.is_empty() {
        let empty_title = if modal.filter_current_room_only {
            match lang {
                Language::Vi => "Chưa có tin nhắn hẹn giờ nào trong phòng hiện tại.",
                Language::Ja => "現在のルームに予約メッセージはありません。",
                Language::En => "No scheduled messages in the current room.",
            }
        } else {
            match lang {
                Language::Vi => "Chưa có tin nhắn hẹn giờ nào.",
                Language::Ja => "予約メッセージはありません。",
                Language::En => "No scheduled messages yet.",
            }
        };
        let empty_hint = match lang {
            Language::Vi => "Nhấn biểu tượng đồng hồ cạnh nút Gửi để hẹn giờ gửi tin nhắn.",
            Language::Ja => "送信ボタン横の時計アイコンからメッセージを予約できます。",
            Language::En => "Click the clock icon next to Send in the composer to schedule a message.",
        };
        container(
            column![
                icons::icon(icons::clock(), 30.0, p.text_muted),
                text(empty_title)
                    .size(13.5)
                    .font(theme::font_semibold())
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
                text(empty_hint)
                    .size(12)
                    .color(p.text_muted)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .center_x(Length::Fill)
        .padding([42, 20])
        .into()
    } else {
        let mut cards = column![].spacing(8).width(Length::Fill);
        for item in items {
            cards = cards.push(scheduled_item_card(state, item, now_ts, &p, lang));
        }
        cards.into()
    };

    let scrollable_list = scrollable(
        container(list_el)
            .width(Length::Fill)
            .padding(Padding {
                top: 2.0,
                right: 8.0,
                bottom: 4.0,
                left: 0.0,
            }),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .direction(theme::thin_scrollbar())
    .style(theme::thin_scrollable);

    let body = column![filter_pills, scrollable_list]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill);

    let footer_summary = match lang {
        Language::Vi => format!("{shown_count} mục · {total_pending} đang chờ gửi"),
        Language::Ja => format!("{shown_count}件 · {total_pending}件待機中"),
        Language::En => format!("{shown_count} items · {total_pending} pending"),
    };

    let footer = row![
        text(footer_summary)
            .size(12)
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced),
        space::horizontal(),
        button(
            text(s.close)
                .size(12.5)
                .shaping(text::Shaping::Advanced),
        )
        .padding([7, 16])
        .style(theme::secondary_button)
        .on_press(UiMessage::CloseModal),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    modal_card(
        state,
        &p,
        title_row.into(),
        body.into(),
        Some(footer.into()),
        680.0,
        580.0,
    )
}

/// Filter and sort scheduled messages ascending by `scheduled_at` (then `created_at`).
pub fn collect_sorted_scheduled<'a>(
    items: &'a [ScheduledMessage],
    filter_current_room_only: bool,
    active_room_id: Option<u64>,
) -> Vec<&'a ScheduledMessage> {
    let mut out: Vec<&'a ScheduledMessage> = items
        .iter()
        .filter(|item| {
            if !filter_current_room_only {
                true
            } else if let Some(rid) = active_room_id {
                item.room_id == rid
            } else {
                true
            }
        })
        .collect();
    out.sort_by_key(|m| (m.scheduled_at, m.created_at));
    out
}

fn scheduled_item_card<'a>(
    state: &'a NativeAppState,
    item: &'a ScheduledMessage,
    now_ts: i64,
    p: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let room_label = if !item.room_name.trim().is_empty() {
        item.room_name.as_str()
    } else {
        state
            .rooms
            .iter()
            .find(|r| r.room_id == item.room_id)
            .map(|r| r.name.as_str())
            .unwrap_or("Room")
    };

    let display_dt = format_scheduled_display(item.scheduled_at);
    let is_sending = matches!(item.status, ScheduledMessageStatus::Sending);

    let (status_text, status_bg, status_fg, status_border) = match &item.status {
        ScheduledMessageStatus::Pending => (
            format_countdown(item.scheduled_at, now_ts, lang),
            p.accent_soft,
            p.accent_primary,
            p.accent_primary,
        ),
        ScheduledMessageStatus::Sending => (
            match lang {
                Language::Vi => "Đang gửi…".to_string(),
                Language::Ja => "送信中…".to_string(),
                Language::En => "Sending…".to_string(),
            },
            p.accent_soft,
            p.accent_primary,
            p.accent_primary,
        ),
        ScheduledMessageStatus::Missed => (
            match lang {
                Language::Vi => "Đã lỡ giờ".to_string(),
                Language::Ja => "送信期限超過".to_string(),
                Language::En => "Missed".to_string(),
            },
            theme::hex_alpha(0xD97706, if p.is_dark { 0.22 } else { 0.14 }),
            p.warning,
            p.warning,
        ),
        ScheduledMessageStatus::Failed(_) => (
            match lang {
                Language::Vi => "Gửi thất bại".to_string(),
                Language::Ja => "送信失敗".to_string(),
                Language::En => "Failed".to_string(),
            },
            p.danger_soft,
            p.danger,
            p.danger,
        ),
    };

    let status_pill = container(
        text(status_text)
            .size(10.5)
            .font(theme::font_semibold())
            .color(status_fg)
            .shaping(text::Shaping::Advanced),
    )
    .padding([2, 8])
    .style(move |_t: &iced::Theme| container::Style {
        background: Some(Background::Color(status_bg)),
        text_color: Some(status_fg),
        border: Border {
            color: status_border,
            width: 0.75,
            radius: 10.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    });

    let top_row = row![
        button(
            text(truncate_chars(room_label, 30))
                .size(11.5)
                .font(theme::font_semibold())
                .color(p.accent_primary)
                .shaping(text::Shaping::Advanced),
        )
        .padding([2, 6])
        .style(theme::ghost_button)
        .on_press(UiMessage::SelectRoom(item.room_id)),
        space::horizontal(),
        icons::icon(icons::clock(), 12.5, p.text_muted),
        text(display_dt)
            .size(11.5)
            .font(theme::font_mono())
            .color(p.text_secondary),
        status_pill,
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let preview_text = truncate_chars(item.body.trim(), 280);

    let send_now_label = match lang {
        Language::Vi => "Gửi ngay",
        Language::Ja => "今すぐ送信",
        Language::En => "Send now",
    };
    let edit_label = match lang {
        Language::Vi => "Sửa",
        Language::Ja => "編集",
        Language::En => "Edit",
    };
    let cancel_label = match lang {
        Language::Vi => "Hủy",
        Language::Ja => "キャンセル",
        Language::En => "Cancel",
    };

    let mut send_now_btn = button(
        row![
            icons::icon(icons::send(), 12.0, p.accent_primary),
            text(send_now_label)
                .size(11.5)
                .font(theme::font_semibold())
                .color(p.accent_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([4, 9])
    .style(theme::secondary_button);
    if !is_sending {
        send_now_btn = send_now_btn.on_press(UiMessage::ScheduledSendNow(item.id.clone()));
    }

    let mut edit_btn = button(
        row![
            icons::icon(icons::edit_pencil(), 12.0, p.text_secondary),
            text(edit_label)
                .size(11.5)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([4, 9])
    .style(theme::ghost_button);
    if !is_sending {
        edit_btn = edit_btn.on_press(UiMessage::OpenEditScheduledMessage(item.id.clone()));
    }

    let mut cancel_btn = button(
        row![
            icons::icon(icons::trash(), 12.0, p.danger),
            text(cancel_label)
                .size(11.5)
                .color(p.danger)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([4, 9])
    .style(theme::ghost_button);
    if !is_sending {
        cancel_btn = cancel_btn.on_press(UiMessage::ScheduledCancel(item.id.clone()));
    }

    let actions_row = row![space::horizontal(), send_now_btn, edit_btn, cancel_btn]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    let mut card_col = column![
        top_row,
        container(
            text(preview_text)
                .size(13)
                .color(p.text_primary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        )
        .padding([6, 8])
        .width(Length::Fill)
        .style(theme::subtle_card),
    ]
    .spacing(7)
    .width(Length::Fill);

    if let ScheduledMessageStatus::Failed(err_msg) = &item.status {
        if !err_msg.trim().is_empty() {
            card_col = card_col.push(
                text(format!("⚠ {}", err_msg.trim()))
                    .size(11.5)
                    .color(p.danger)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            );
        }
    }

    card_col = card_col.push(actions_row);

    container(card_col)
        .padding([10, 12])
        .width(Length::Fill)
        .style(theme::card)
        .into()
}

fn filter_pill<'a>(label: String, active: bool, msg: UiMessage) -> Element<'a, UiMessage> {
    button(
        text(label)
            .size(12)
            .font(if active {
                theme::font_semibold()
            } else {
                theme::active_ui_font()
            })
            .shaping(text::Shaping::Advanced),
    )
    .padding([5, 11])
    .style(theme::filter_pill_button(active))
    .on_press(msg)
    .into()
}

fn error_banner<'a>(msg: &str, p: &ChatworkPalette) -> Element<'a, UiMessage> {
    container(
        row![
            icons::icon(icons::alert(), 14.5, p.danger),
            text(msg.to_string())
                .size(12)
                .color(p.danger)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .padding([7, 10])
    .width(Length::Fill)
    .style(theme::danger_banner)
    .into()
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    let mut chars = input.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_sorted_scheduled_orders_ascending_and_filters_by_room() {
        let items = vec![
            ScheduledMessage {
                id: "b".into(),
                room_id: 10,
                room_name: "Alpha".into(),
                body: "Later".into(),
                scheduled_at: 2_000,
                created_at: 100,
                status: ScheduledMessageStatus::Pending,
            },
            ScheduledMessage {
                id: "a".into(),
                room_id: 20,
                room_name: "Beta".into(),
                body: "Sooner".into(),
                scheduled_at: 1_000,
                created_at: 200,
                status: ScheduledMessageStatus::Pending,
            },
            ScheduledMessage {
                id: "c".into(),
                room_id: 10,
                room_name: "Alpha".into(),
                body: "Middle".into(),
                scheduled_at: 1_500,
                created_at: 150,
                status: ScheduledMessageStatus::Missed,
            },
        ];

        let all = collect_sorted_scheduled(&items, false, Some(10));
        let all_ids: Vec<&str> = all.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(all_ids, vec!["a", "c", "b"]);

        let room10 = collect_sorted_scheduled(&items, true, Some(10));
        let room10_ids: Vec<&str> = room10.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(room10_ids, vec!["c", "b"]);
    }
}
