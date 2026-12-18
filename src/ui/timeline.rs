//! Center-top Chat Workspace view in Iced 0.14 (100% Web Chatwork Light & Dark mode):
//! - Room Header (34px avatar, room name, pin toggle, readonly/mute badges, member avatars/count,
//!   Files, Chatwork Live, Room Settings, Info Panel toggle)
//! - Full-Page Translation Status Banner (translated count, error count, hide/show original, stop)
//! - Virtualized / Windowed Scrollable Message Timeline (date dividers, unread divider,
//!   "Load older messages", jump-target highlight, floating jump-to-latest button)

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use iced::alignment;
use iced::widget::{
    button, column, container, mouse_area, opaque, row, rule, scrollable, space, stack, text,
    tooltip,
};
use iced::{Color, Element, Length, Padding};

use crate::domain::i18n::{format_translated_count, strings, Language};
use crate::ui::icons;
use crate::ui::message_card::{self, render_avatar, resolved_lang, styled_tooltip};
use crate::ui::state::{
    ChatMessage, FullPageTranslateState, NativeAppState, RoomItem, RoomType, SyncStatus,
    TaskStatus, UiMessage,
};
use crate::ui::theme::{self, ChatworkPalette};

/// Render the center-top chat workspace: Room Header + Full-Page Translate Banner + Timeline.
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let lang = resolved_lang(state);
    let s = strings(lang);

    let Some(room) = state.active_room() else {
        return render_empty_workspace(state, &p, lang);
    };

    // 1. Center Top Room Header
    let mut banners = column![].width(Length::Fill);

    // 2. Optional Connection / Offline Status Strip
    if let Some(conn_banner) = render_connection_strip(state, &p, lang) {
        banners = banners.push(conn_banner);
    }

    // 3. Optional Full-Page Translation Status Banner
    if state.full_page_translate.active {
        banners = banners.push(render_full_page_translate_banner(
            &p,
            lang,
            &state.full_page_translate,
        ));
    }

    // 3b. Non-intrusive room message-load error banner when existing/cached messages are displayed
    if !state.active_messages().is_empty() {
        if let Some(err) = state.room_messages_error.get(&room.room_id) {
            banners = banners.push(render_room_error_banner(&p, lang, room.room_id, err));
        }
    }

    // 4. Virtualized / Windowed Scrollable Message Timeline + Floating Jump-to-Latest Button
    // Keeping a fixed 4-child Column (`header`, `rule`, `banners`, `timeline_area`) guarantees
    // `timeline_area` NEVER shifts index when banners appear/disappear (preserving Scrollable state!).
    let timeline_area = render_timeline_area(state, &p, lang, s, room);

    let content = column![
        render_room_header(state, &p, lang, room),
        rule::horizontal(1).style(theme::subtle_rule),
        banners,
        timeline_area,
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::timeline_panel)
        .into()
}

/// Welcome / empty state when no room is currently selected.
fn render_empty_workspace<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let variant = state.config.icon_variant().as_str();

    let center_box = column![
        icons::brand_icon(variant, 56.0),
        text("THK-Chat")
            .size(18.0)
            .font(theme::font_bold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
        text(s.select_room_prompt)
            .size(13.5)
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(10.0)
    .align_x(alignment::Horizontal::Center);

    container(center_box)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::timeline_panel)
        .into()
}

/// Center top Room Header (52px height, matching Web Chatwork `#_roomTitle` bar).
fn render_room_header<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    room: &'a RoomItem,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let room_id = room.room_id;

    // Room avatar
    let room_avatar: Element<'a, UiMessage> = if room.room_type == RoomType::My
        && room.icon_url.is_empty()
    {
        container(icons::icon(icons::my_chat(), 18.0, Color::WHITE))
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(34.0))
            .center_x(Length::Fixed(34.0))
            .center_y(Length::Fixed(34.0))
            .style(theme::avatar_circle(p.accent_primary))
            .into()
    } else {
        render_avatar(state, &room.icon_url, room_id, &room.name, 34.0)
    };

    let center_w = state.effective_center_width();

    // Room title (single-line clipped inside flexible `Length::Fill` so Pin, Mute & right icons never clip)
    let title_box = container(
        text(room.name.clone())
            .size(15.0)
            .font(theme::font_bold())
            .color(p.text_primary)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
    )
    .width(Length::Fill)
    .clip(true);

    // 1-Click Pin / Unpin toggle (shows compact label on wide screens, icon-only when narrower)
    let pin_icon = if room.sticky {
        icons::icon(icons::pin_filled(), 14.5, p.accent_primary)
    } else {
        icons::icon(icons::pin(), 14.5, p.text_secondary)
    };
    let pin_btn = if center_w >= 680.0 {
        let pin_label = match (lang, room.sticky) {
            (Language::Vi, true) => "Đã ghim",
            (Language::Vi, false) => "Ghim",
            (Language::Ja, true) => "ピン留め済",
            (Language::Ja, false) => "ピン留め",
            (Language::En, true) => "Pinned",
            (Language::En, false) => "Pin",
        };
        button(
            row![
                pin_icon,
                text(pin_label)
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(if room.sticky {
                        p.accent_primary
                    } else {
                        p.text_secondary
                    })
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(4.0)
            .align_y(alignment::Vertical::Center),
        )
        .padding([4, 8])
        .style(theme::toolbar_button(room.sticky))
        .on_press(UiMessage::ToggleRoomPin(room_id))
    } else {
        button(pin_icon)
            .padding([5, 6])
            .style(theme::toolbar_button(room.sticky))
            .on_press(UiMessage::ToggleRoomPin(room_id))
    };
    let pin_widget = styled_tooltip(
        pin_btn,
        if room.sticky {
            s.unpin_room
        } else {
            s.pin_room
        },
        tooltip::Position::Bottom,
    );

    // 1-Click Mute / Unmute toggle right beside Pin
    let mute_icon = if room.is_muted {
        icons::icon(icons::bell_off(), 14.5, p.warning)
    } else {
        icons::icon(icons::bell(), 14.5, p.text_secondary)
    };
    let mute_btn = button(mute_icon)
        .padding([5, 6])
        .style(theme::toolbar_button(room.is_muted))
        .on_press(UiMessage::ToggleRoomMute(room_id));
    let mute_widget = styled_tooltip(
        mute_btn,
        if room.is_muted {
            s.unmute_room
        } else {
            s.mute_room
        },
        tooltip::Position::Bottom,
    );

    // Left cluster: avatar + flex-clipped title + optional readonly badge + 1-click Pin & Mute
    let mut left_cluster = row![room_avatar, title_box]
        .spacing(if center_w < 560.0 { 7.0 } else { 10.0 })
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill);

    if room.is_readonly() {
        let readonly_pill = container(
            row![
                icons::icon(icons::lock(), 11.5, p.text_secondary),
                text(s.role_readonly)
                    .size(11.0)
                    .font(theme::font_semibold())
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(4.0)
            .align_y(alignment::Vertical::Center),
        )
        .padding([2, 8])
        .style(theme::muted_badge);

        let readonly_tip = match lang {
            Language::Vi => "Phòng chỉ đọc — khung nhập tin nhắn đã được ẩn",
            Language::Ja => "閲覧専用チャット — メッセージ入力欄は非表示です",
            Language::En => "Read-only room — message composer is hidden",
        };
        left_cluster = left_cluster.push(styled_tooltip(
            readonly_pill,
            readonly_tip,
            tooltip::Position::Bottom,
        ));
    }

    left_cluster = left_cluster.push(pin_widget).push(mute_widget);

    // Right cluster: Member avatars + count, Group Tasks, Files, Chatwork Live, Settings, Info Panel Toggle
    let mut right_cluster = row![].spacing(4.0).align_y(alignment::Vertical::Center);
    let max_member_avatars = if center_w < 560.0 { 2 } else { 4 };

    // Member avatars stack + count (hydrated from `members_for_room`, `room.member_ids`, or `room.member_roles`)
    let members = state.members_for_room(room_id);
    let member_count = members
        .len()
        .max(room.member_ids.len())
        .max(room.member_roles.len());
    if member_count > 0 || room.room_type == RoomType::Group {
        let mut av_row = row![].spacing(3.0).align_y(alignment::Vertical::Center);
        if !members.is_empty() {
            for m in members.iter().take(max_member_avatars) {
                let av_url = if !m.avatar_url.trim().is_empty() {
                    m.avatar_url.clone()
                } else {
                    state.resolve_account_avatar_url(m.account_id)
                };
                let name = message_card::resolve_best_sender_name(state, m.account_id, &m.name);
                av_row = av_row.push(render_avatar(state, &av_url, m.account_id, &name, 22.0));
            }
        } else if !room.member_ids.is_empty() {
            for &aid in room
                .member_ids
                .iter()
                .filter(|&&id| id != 0)
                .take(max_member_avatars)
            {
                let name = state.resolve_account_name(aid);
                let av_url = state.resolve_account_avatar_url(aid);
                av_row = av_row.push(render_avatar(state, &av_url, aid, &name, 22.0));
            }
        } else {
            av_row = av_row.push(icons::icon(icons::group(), 15.0, p.text_secondary));
        }
        av_row = av_row.push(
            text(member_count.to_string())
                .size(12.0)
                .font(theme::font_semibold())
                .color(p.text_secondary),
        );

        let members_btn = button(av_row)
            .padding([4, 8])
            .style(theme::ghost_button)
            .on_press(UiMessage::ToggleRightPanel);

        right_cluster = right_cluster.push(styled_tooltip(
            members_btn,
            format!("{} ({member_count})", s.room_members),
            tooltip::Position::Bottom,
        ));
    }

    // Quick Group Tasks button (shows open count, highlights when user has assigned tasks)
    let room_tasks = state.tasks_for_room(room_id);
    let my_id = state.my_account_id();
    let loaded_open = room_tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Open)
        .count();
    let loaded_my_open = if my_id != 0 {
        room_tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Open && t.assignee_account_id == my_id)
            .count()
    } else {
        0
    };
    let open_task_count = loaded_open
        .max(room.task_num as usize)
        .max(room.mytask_num as usize);
    let my_open_tasks = loaded_my_open.max(room.mytask_num as usize);
    let tasks_highlighted = my_open_tasks > 0;

    let mut tasks_inner = row![icons::icon(
        icons::tasks(),
        15.5,
        if tasks_highlighted {
            p.accent_primary
        } else {
            p.text_secondary
        },
    )]
    .spacing(4.0)
    .align_y(alignment::Vertical::Center);

    if open_task_count > 0 {
        tasks_inner = tasks_inner.push(
            container(
                text(open_task_count.to_string())
                    .size(10.5)
                    .font(theme::font_bold())
                    .color(if tasks_highlighted {
                        p.tag_reply_fg
                    } else {
                        p.text_secondary
                    }),
            )
            .padding([1, 5])
            .style(if tasks_highlighted {
                theme::reply_pill
            } else {
                theme::muted_badge
            }),
        );
    }

    let tasks_tip = match lang {
        Language::Vi => format!(
            "Task trong nhóm: {open_task_count} chưa xong ({my_open_tasks} của tôi)"
        ),
        Language::Ja => format!(
            "グループのタスク: 未完了 {open_task_count}件（自分 {my_open_tasks}件）"
        ),
        Language::En => format!(
            "Group tasks: {open_task_count} open ({my_open_tasks} mine)"
        ),
    };
    let tasks_btn = button(tasks_inner)
        .padding([5, 7])
        .style(theme::toolbar_button(tasks_highlighted))
        .on_press(UiMessage::FocusRoomTasks);
    right_cluster = right_cluster.push(styled_tooltip(
        tasks_btn,
        tasks_tip,
        tooltip::Position::Bottom,
    ));

    // Quick File Manager button
    let files_btn = button(icons::icon(icons::files(), 16.0, p.text_secondary))
        .padding([6, 7])
        .style(theme::toolbar_button(false))
        .on_press(UiMessage::OpenFileManager(room_id));
    right_cluster = right_cluster.push(styled_tooltip(
        files_btn,
        s.files_title,
        tooltip::Position::Bottom,
    ));

    // Chatwork Live video call button
    let live_btn = button(icons::icon(icons::video(), 16.0, p.text_secondary))
        .padding([6, 7])
        .style(theme::toolbar_button(false))
        .on_press(UiMessage::OpenChatworkLive(room_id));
    right_cluster = right_cluster.push(styled_tooltip(
        live_btn,
        s.chatwork_live,
        tooltip::Position::Bottom,
    ));

    // Room Settings button
    let settings_btn = button(icons::icon(icons::settings(), 16.0, p.text_secondary))
        .padding([6, 7])
        .style(theme::toolbar_button(false))
        .on_press(UiMessage::OpenRoomSettingsModal(room_id));
    right_cluster = right_cluster.push(styled_tooltip(
        settings_btn,
        s.room_settings_title,
        tooltip::Position::Bottom,
    ));

    // Right Info Panel Toggle button
    let info_active = state.config.show_right_panel;
    let info_btn = button(icons::icon(
        icons::info_panel(),
        16.0,
        if info_active {
            p.accent_primary
        } else {
            p.text_secondary
        },
    ))
    .padding([6, 7])
    .style(theme::toolbar_button(info_active))
    .on_press(UiMessage::ToggleRightPanel);
    right_cluster = right_cluster.push(styled_tooltip(
        info_btn,
        s.toggle_room_info,
        tooltip::Position::Bottom,
    ));

    let header_row = row![left_cluster, right_cluster]
        .spacing(8.0)
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill);

    container(header_row)
        .width(Length::Fill)
        .height(Length::Fixed(52.0))
        .padding([0, if center_w < 560.0 { 10 } else { 16 }])
        .center_y(Length::Fixed(52.0))
        .style(theme::room_header_bar)
        .into()
}

/// Subtle sync/offline notice strip when reconnecting or viewing offline cache.
fn render_connection_strip<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
) -> Option<Element<'a, UiMessage>> {
    let s = strings(lang);

    let (msg_text, is_error, show_retry) = if state.offline_preview_mode {
        (s.offline.to_string(), false, true)
    } else {
        match &state.sync_status {
            SyncStatus::Reconnecting { attempt } => (
                format!("{} (#{attempt})", s.reconnecting),
                false,
                true,
            ),
            SyncStatus::Error(err) => (err.clone(), true, true),
            _ => return None,
        }
    };

    let mut strip = row![
        icons::icon(
            icons::alert(),
            14.0,
            if is_error { p.danger } else { p.warning },
        ),
        text(msg_text)
            .size(12.0)
            .color(if is_error { p.danger } else { p.text_primary })
            .shaping(text::Shaping::Advanced),
        space::horizontal(),
    ]
    .spacing(8.0)
    .align_y(alignment::Vertical::Center);

    if show_retry {
        strip = strip.push(
            button(
                text(s.retry)
                    .size(11.5)
                    .font(theme::font_semibold())
                    .shaping(text::Shaping::Advanced),
            )
            .padding([3, 10])
            .style(theme::secondary_button)
            .on_press(UiMessage::RetryReconnect),
        );
    }

    Some(
        container(strip)
            .width(Length::Fill)
            .padding([6, 16])
            .style(if is_error {
                theme::danger_banner
            } else {
                theme::edit_banner
            })
            .into(),
    )
}

/// Full-Page Translation Status Banner (1:1 parity with `#thk-full-trans-banner`).
fn render_full_page_translate_banner<'a>(
    p: &ChatworkPalette,
    lang: Language,
    fp: &FullPageTranslateState,
) -> Element<'a, UiMessage> {
    let s = strings(lang);

    let count_text = if fp.in_progress > 0 {
        format!(
            "{} ({}) · {}",
            s.translate_page_scanning,
            fp.in_progress,
            format_translated_count(lang, fp.translated_count, fp.error_count)
        )
    } else {
        format_translated_count(lang, fp.translated_count, fp.error_count)
    };

    let info_cluster = row![
        icons::icon(icons::translate(), 16.0, p.accent_primary),
        text(s.translate_page_active)
            .size(12.5)
            .font(theme::font_semibold())
            .color(p.accent_primary)
            .shaping(text::Shaping::Advanced),
        text(count_text)
            .size(11.5)
            .color(if fp.error_count > 0 {
                p.danger
            } else {
                p.text_secondary
            })
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(8.0)
    .align_y(alignment::Vertical::Center);

    let toggle_orig_btn = button(
        text(if fp.hide_original {
            s.translate_show_original
        } else {
            s.translate_hide_original
        })
        .size(11.5)
        .font(theme::font_semibold())
        .shaping(text::Shaping::Advanced),
    )
    .padding([4, 10])
    .style(theme::secondary_button)
    .on_press(UiMessage::ToggleFullPageHideOriginal);

    let stop_btn = button(
        row![
            icons::icon(icons::close(), 12.0, p.danger),
            text(s.translate_stop)
                .size(11.5)
                .font(theme::font_semibold())
                .color(p.danger)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4.0)
        .align_y(alignment::Vertical::Center),
    )
    .padding([4, 10])
    .style(theme::secondary_button)
    .on_press(UiMessage::StopFullPageTranslate);

    let banner_row = row![
        info_cluster,
        space::horizontal(),
        toggle_orig_btn,
        stop_btn,
    ]
    .spacing(8.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    container(banner_row)
        .width(Length::Fill)
        .padding([8, 16])
        .style(theme::translation_banner)
        .into()
}

/// Virtualized / Windowed Scrollable Message Timeline with Date Dividers,
/// Unread Divider, Load Older Messages button, and Floating Jump-to-Latest pill.
fn render_timeline_area<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    s: &'static crate::domain::i18n::Strings,
    room: &'a RoomItem,
) -> Element<'a, UiMessage> {
    let messages = state.active_messages();

    if state.loading_room_messages && messages.is_empty() {
        return container(
            text(s.loading)
                .size(13.5)
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into();
    }

    if messages.is_empty() {
        if let Some(err) = state.room_messages_error.get(&room.room_id) {
            return render_room_error_empty_state(p, lang, room.room_id, err);
        }
        return container(
            column![
                icons::icon(icons::my_chat(), 28.0, p.text_muted),
                text(s.no_messages)
                    .size(13.5)
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(8.0)
            .align_x(alignment::Horizontal::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into();
    }

    // Windowed slice: keep render tree bounded to `timeline_visible_window` (default 35, min 20)
    // while guaranteeing any active `highlighted_message_id` jump target stays visible.
    let window = state.timeline_visible_window.max(20);
    let mut start_idx = messages.len().saturating_sub(window);
    if let Some(target_id) = &state.highlighted_message_id {
        if let Some(target_pos) = messages.iter().position(|m| &m.message_id == target_id) {
            if target_pos < start_idx {
                start_idx = target_pos.saturating_sub(12);
            }
        }
    }
    let visible_slice = &messages[start_idx..];

    let mut list_items: Vec<Element<'a, UiMessage>> =
        Vec::with_capacity(visible_slice.len() + 8);

    // Top slot (ALWAYS 1 element at index 0 for widget-tree stability):
    // loading indicator, "Load older messages" button, or zero-height spacer.
    let server_has_more = state
        .has_more_older
        .get(&room.room_id)
        .copied()
        .unwrap_or(true);
    let top_slot: Element<'a, UiMessage> = if state.loading_older_messages {
        container(
            container(
                text(s.loading)
                    .size(12.0)
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([5, 14])
            .style(theme::date_divider_pill),
        )
        .width(Length::Fill)
        .center_x(Length::Fill)
        .padding([10, 0])
        .into()
    } else if start_idx > 0 || server_has_more {
        let label = if start_idx > 0 {
            format!("{} (+{})", s.load_older_messages, start_idx)
        } else {
            s.load_older_messages.to_string()
        };
        let load_btn = button(
            row![
                icons::icon(icons::arrow_up(), 13.0, p.accent_primary),
                text(label)
                    .size(12.0)
                    .font(theme::font_semibold())
                    .color(p.accent_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6.0)
            .align_y(alignment::Vertical::Center),
        )
        .padding([6, 14])
        .style(theme::secondary_button)
        .on_press(UiMessage::LoadOlderMessages);

        container(load_btn)
            .width(Length::Fill)
            .center_x(Length::Fill)
            .padding([10, 0])
            .into()
    } else {
        container(space().height(Length::Fixed(0.0)))
            .width(Length::Fill)
            .into()
    };
    list_items.push(top_slot);

    let today = Local::now().date_naive();
    let mut prev_date: Option<NaiveDate> = None;
    let mut prev_msg: Option<&ChatMessage> = None;

    for msg in visible_slice {
        let cur_date = message_local_date(msg.send_time);
        let date_changed = cur_date != prev_date;

        // Date Divider
        if date_changed {
            if let Some(d) = cur_date {
                list_items.push(render_date_divider(p, lang, d, today));
            }
        }

        // Unread Divider
        let is_unread_divider = state
            .unread_divider_message_id
            .as_deref()
            .is_some_and(|uid| uid == msg.message_id);
        if is_unread_divider {
            list_items.push(render_unread_divider(s.unread_divider));
        }

        // Consecutive sender grouping (same sender, same calendar date, <= 5 min apart,
        // and not broken by unread divider, deleted message, or centered system notice).
        // Uses pre-computed `msg.is_pure_system` (ZERO BBCode parsing during `view()`!).
        let cur_is_system =
            !msg.is_deleted && msg.file_attachments.is_empty() && msg.is_pure_system;
        let grouped = !date_changed
            && !is_unread_divider
            && !cur_is_system
            && prev_msg.is_some_and(|prev| {
                !prev.is_deleted
                    && !msg.is_deleted
                    && !(prev.file_attachments.is_empty() && prev.is_pure_system)
                    && prev.account_id == msg.account_id
                    && (msg.send_time - prev.send_time).abs() <= 300
            });

        list_items.push(message_card::view(state, msg, grouped));

        prev_date = cur_date;
        prev_msg = Some(msg);
    }

    // Bottom breathing room so the last message clears the composer border nicely
    list_items.push(space().height(Length::Fixed(12.0)).into());

    let timeline_col = mouse_area(column(list_items).width(Length::Fill))
        .on_exit(UiMessage::MessageHovered(None));

    let scroll = scrollable(timeline_col)
        .id(state.timeline_scroll_id.clone())
        .width(Length::Fill)
        .height(Length::Fill)
        .direction(theme::thin_scrollbar_bottom())
        .style(theme::thin_scrollable)
        .on_scroll(UiMessage::TimelineScrolled);

    // CRITICAL WIDGET-TREE STABILITY:
    // ALWAYS return `stack![scroll, floating_overlay]` unconditionally (NEVER switch between
    // `container(scroll)` and `stack![scroll, floating_jump]`!). Changing the root widget tag
    // around `scrollable` destroys Iced's `Scrollable` tree state and snaps scroll offset back
    // to 0.0 the moment `timeline_scrolled_up` flips true!
    let floating_overlay: Element<'a, UiMessage> = if state.timeline_scrolled_up {
        let mut jump_row = row![
            icons::icon(icons::arrow_down(), 14.0, p.text_on_accent),
            text(s.jump_to_latest)
                .size(12.0)
                .font(theme::font_semibold())
                .color(p.text_on_accent)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6.0)
        .align_y(alignment::Vertical::Center);

        if room.unread_num > 0 {
            jump_row = jump_row.push(
                container(
                    text(room.unread_num.to_string())
                        .size(10.5)
                        .font(theme::font_bold())
                        .color(Color::WHITE),
                )
                .padding([1, 6])
                .style(theme::mention_badge),
            );
        }

        let jump_btn = button(jump_row)
            .padding([7, 14])
            .style(theme::primary_button)
            .on_press(UiMessage::JumpToLatestMessages);

        container(opaque(jump_btn))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(alignment::Horizontal::Right)
            .align_y(alignment::Vertical::Bottom)
            .padding(Padding {
                top: 0.0,
                right: 20.0,
                bottom: 14.0,
                left: 0.0,
            })
            .into()
    } else {
        container(space())
            .width(Length::Fill)
            .height(Length::Fixed(0.0))
            .into()
    };

    stack![scroll, floating_overlay]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn message_local_date(ts: i64) -> Option<NaiveDate> {
    if ts <= 0 {
        return None;
    }
    Local.timestamp_opt(ts, 0).single().map(|dt| dt.date_naive())
}

/// Centered date divider (`Hôm nay` / `Hôm qua` / `DD/MM/YYYY`) with subtle horizontal lines.
fn render_date_divider<'a>(
    p: &ChatworkPalette,
    lang: Language,
    date: NaiveDate,
    today: NaiveDate,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let label = if date == today {
        s.today.to_string()
    } else if today.pred_opt() == Some(date) {
        s.yesterday.to_string()
    } else if lang == Language::Ja {
        format!("{}/{:02}/{:02}", date.year(), date.month(), date.day())
    } else {
        format!("{:02}/{:02}/{}", date.day(), date.month(), date.year())
    };

    let pill = container(
        text(label)
            .size(11.0)
            .font(theme::font_semibold())
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced),
    )
    .padding([3, 12])
    .style(theme::date_divider_pill);

    let divider = row![
        container(rule::horizontal(1).style(theme::subtle_rule)).width(Length::Fill),
        pill,
        container(rule::horizontal(1).style(theme::subtle_rule)).width(Length::Fill),
    ]
    .spacing(10.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    mouse_area(
        container(divider)
            .width(Length::Fill)
            .padding([10, 16]),
    )
    .on_enter(UiMessage::MessageHovered(None))
    .into()
}

/// Red Chatwork "Unread messages" horizontal divider.
fn render_unread_divider<'a>(label: &str) -> Element<'a, UiMessage> {
    let badge = container(
        text(label.to_string())
            .size(11.0)
            .font(theme::font_bold())
            .color(Color::WHITE)
            .shaping(text::Shaping::Advanced),
    )
    .padding([3, 12])
    .style(theme::mention_badge);

    let divider = row![
        container(rule::horizontal(2).style(theme::unread_rule)).width(Length::Fill),
        badge,
        container(rule::horizontal(2).style(theme::unread_rule)).width(Length::Fill),
    ]
    .spacing(10.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    mouse_area(
        container(divider)
            .width(Length::Fill)
            .padding([10, 16]),
    )
    .on_enter(UiMessage::MessageHovered(None))
    .into()
}

/// Compact non-intrusive error banner shown at the top of a non-empty timeline when refreshing
/// or loading older messages fails, with a one-click "Thử tải lại" retry action.
fn render_room_error_banner<'a>(
    p: &ChatworkPalette,
    lang: Language,
    room_id: u64,
    err: &str,
) -> Element<'a, UiMessage> {
    let retry_label = match lang {
        Language::Vi => "Thử tải lại",
        Language::Ja => "再読み込み",
        Language::En => "Retry",
    };
    let short_err: String = if err.chars().count() > 220 {
        let mut t: String = err.chars().take(220).collect();
        t.push('…');
        t
    } else {
        err.to_string()
    };

    let strip = row![
        icons::icon(icons::alert(), 14.0, p.danger),
        text(short_err)
            .size(12.0)
            .color(p.danger)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
        space::horizontal(),
        button(
            row![
                icons::icon(icons::refresh(), 12.0, p.text_primary),
                text(retry_label)
                    .size(11.5)
                    .font(theme::font_semibold())
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5.0)
            .align_y(alignment::Vertical::Center),
        )
        .padding([3, 10])
        .style(theme::secondary_button)
        .on_press(UiMessage::RetryLoadRoomMessages(room_id)),
    ]
    .spacing(8.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    container(strip)
        .width(Length::Fill)
        .padding([6, 16])
        .style(theme::danger_banner)
        .into()
}

/// Clear centered error state when loading messages fails and no cached messages exist yet,
/// displaying the real error detail + "Thử tải lại" retry CTA (plus Re-login if auth failed).
fn render_room_error_empty_state<'a>(
    p: &ChatworkPalette,
    lang: Language,
    room_id: u64,
    err: &str,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let title = match lang {
        Language::Vi => "Không thể tải tin nhắn của phòng này",
        Language::Ja => "このチャットのメッセージを読み込めませんでした",
        Language::En => "Could not load messages for this room",
    };
    let retry_label = match lang {
        Language::Vi => "Thử tải lại",
        Language::Ja => "再読み込み",
        Language::En => "Retry",
    };

    let lower = err.to_ascii_lowercase();
    let looks_auth_error = lower.contains("session")
        || lower.contains("401")
        || lower.contains("unauthorized")
        || lower.contains("login")
        || lower.contains("token");

    let detail_box = container(
        text(err.to_string())
            .size(12.0)
            .font(theme::font_mono())
            .color(p.danger)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    )
    .width(Length::Fill)
    .padding([8, 12])
    .style(theme::danger_banner);

    let retry_btn = button(
        row![
            icons::icon(icons::refresh(), 14.0, p.text_on_accent),
            text(retry_label)
                .size(12.5)
                .font(theme::font_semibold())
                .color(p.text_on_accent)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6.0)
        .align_y(alignment::Vertical::Center),
    )
    .padding([7, 16])
    .style(theme::primary_button)
    .on_press(UiMessage::RetryLoadRoomMessages(room_id));

    let mut actions = row![retry_btn]
        .spacing(8.0)
        .align_y(alignment::Vertical::Center);

    if looks_auth_error {
        let relogin_btn = button(
            text(s.login_relogin)
                .size(12.5)
                .font(theme::font_semibold())
                .shaping(text::Shaping::Advanced),
        )
        .padding([7, 14])
        .style(theme::secondary_button)
        .on_press(UiMessage::StartLogin);
        actions = actions.push(relogin_btn);
    }

    let card = container(
        column![
            icons::icon(icons::alert(), 28.0, p.danger),
            text(title)
                .size(14.5)
                .font(theme::font_bold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            detail_box,
            actions,
        ]
        .spacing(12.0)
        .align_x(alignment::Horizontal::Center)
        .width(Length::Fill),
    )
    .max_width(520.0)
    .padding([20, 24])
    .style(theme::card);

    container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .padding(20)
        .into()
}
