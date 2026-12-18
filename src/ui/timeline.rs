//! Center-top Chat Workspace view in Iced 0.14 (100% Web Chatwork Light & Dark mode):
//! - Room Header (48px / 28px avatar in Chatwork Web 100% UI mode; 52px / 34px otherwise:
//!   room name, pin toggle, readonly/mute badges, member avatars/count pill,
//!   Files, Chatwork Live, Room Settings, Info Panel toggle)
//! - Full-Page Translation Status Banner (translated count, error count, hide/show original, stop)
//! - Virtualized / Windowed Scrollable Message Timeline (date dividers, unread divider,
//!   "Load older messages", jump-target highlight, floating jump-to-latest button)

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use iced::alignment;
use iced::border::Border;
use iced::widget::{
    button, column, container, mouse_area, opaque, row, rule, scrollable, space, stack, text,
    tooltip,
};
use iced::{Background, Color, Element, Length, Padding, Shadow, Theme};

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

    let header_rule = if theme::is_chatwork_web_ui_mode() {
        rule::horizontal(1).style(theme::hr_rule)
    } else {
        rule::horizontal(1).style(theme::subtle_rule)
    };

    let content = column![
        render_room_header(state, &p, lang, room),
        header_rule,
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
            .size(14.0)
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

/// Room header dimensions `(header_height, room_avatar_size, member_avatar_size)`:
/// Chatwork Web 100% mode uses compact 48px Maruni header with 28px room avatar;
/// other themes keep the 52px header with 34px room avatar.
fn room_header_metrics(web_ui: bool) -> (f32, f32, f32) {
    if web_ui {
        (48.0, 28.0, 20.0)
    } else {
        (52.0, 34.0, 22.0)
    }
}

/// Authentic Chatwork Web Maruni tint for room header utility icons (`#2A477F` Light / `#86A9BB` Dark).
fn web_header_icon_color(p: &ChatworkPalette, web_ui: bool) -> Color {
    if web_ui {
        if p.is_dark {
            theme::hex(0x86A9BB)
        } else {
            theme::hex(0x2A477F)
        }
    } else {
        p.text_secondary
    }
}

/// Chatwork Web 100% date divider pill palette `(background, border, text)`.
fn web_date_divider_colors(p: &ChatworkPalette) -> (Color, Color, Color) {
    if p.is_dark {
        (theme::hex(0x182D46), theme::hex(0x36506E), theme::hex(0x86A9BB))
    } else {
        (theme::hex(0xFFFFFF), theme::hex(0xD2DBE5), theme::hex(0x436475))
    }
}

fn web_date_divider_pill_style(theme: &Theme) -> container::Style {
    let p = theme::palette_from_theme(theme);
    let (bg, border_color, fg) = web_date_divider_colors(&p);
    container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(fg),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 12.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

fn web_member_count_pill_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme::palette_from_theme(theme);
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => p.surface_hover,
        _ => p.surface_elevated,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: web_header_icon_color(&p, true),
        border: Border {
            color: p.border_strong,
            width: 1.0,
            radius: 4.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

fn web_readonly_badge_style(theme: &Theme) -> container::Style {
    let p = theme::palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.surface_subtle)),
        text_color: Some(p.text_secondary),
        border: Border {
            color: p.border_strong,
            width: 1.0,
            radius: 4.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

fn unread_divider_badge_style(theme: &Theme) -> container::Style {
    let p = theme::palette_from_theme(theme);
    let bg = p.unread_divider;
    container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(theme::contrast_text_for(bg)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Completely frameless icon-only button style (no box, background, border, or shadow in any state).
fn frameless_pin_button_style(theme: &Theme, _status: button::Status) -> button::Style {
    let p = theme::palette_from_theme(theme);
    button::Style {
        background: None,
        text_color: p.text_secondary,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Center top Room Header (48px in Chatwork Web 100% mode, 52px in other themes).
fn render_room_header<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    room: &'a RoomItem,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let room_id = room.room_id;
    let web_ui = theme::is_chatwork_web_ui_mode();
    let (header_height, room_avatar_size, member_avatar_size) = room_header_metrics(web_ui);
    let util_icon_color = web_header_icon_color(p, web_ui);

    // Room avatar (smooth circular FilterMethod::Linear via `render_avatar`, no hard SDF border_radius)
    let room_avatar: Element<'a, UiMessage> = if room.room_type == RoomType::My
        && room.icon_url.is_empty()
    {
        let my_icon_size = if web_ui { 16.0 } else { 18.0 };
        container(icons::icon(
            icons::my_chat(),
            my_icon_size,
            theme::contrast_text_for(p.accent_primary),
        ))
        .width(Length::Fixed(room_avatar_size))
        .height(Length::Fixed(room_avatar_size))
        .center_x(Length::Fixed(room_avatar_size))
        .center_y(Length::Fixed(room_avatar_size))
        .style(theme::avatar_circle(p.accent_primary))
        .into()
    } else {
        render_avatar(state, &room.icon_url, room_id, &room.name, room_avatar_size)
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

    // 1-Click frameless Pin / Unpin icon toggle (solid filled icon vs hollow outline — no button box)
    let header_bg = if web_ui {
        p.surface_elevated
    } else {
        p.timeline_bg
    };
    let pin_color = if room.sticky {
        theme::readable_accent_fg(p, header_bg)
    } else {
        util_icon_color
    };
    let pin_icon = if room.sticky {
        icons::icon(icons::pin_filled(), 15.5, pin_color)
    } else {
        icons::icon(icons::pin(), 15.5, pin_color)
    };
    let pin_btn = button(
        container(pin_icon)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(26.0))
    .height(Length::Fixed(26.0))
    .padding(0)
    .style(frameless_pin_button_style)
    .on_press(UiMessage::ToggleRoomPin(room_id));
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
        icons::icon(icons::bell_off(), 15.0, p.warning)
    } else {
        icons::icon(icons::bell(), 15.0, util_icon_color)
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
        let readonly_inner = row![
            icons::icon(icons::lock(), 12.0, p.text_secondary),
            text(s.role_readonly)
                .size(12.0)
                .font(theme::font_semibold())
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4.0)
        .align_y(alignment::Vertical::Center);
        let readonly_pill = if web_ui {
            container(readonly_inner)
                .padding([2, 8])
                .style(web_readonly_badge_style)
        } else {
            container(readonly_inner)
                .padding([2, 8])
                .style(theme::muted_badge)
        };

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
        let mut av_row = row![].spacing(4.0).align_y(alignment::Vertical::Center);
        if !members.is_empty() {
            for m in members.iter().take(max_member_avatars) {
                let av_url = if !m.avatar_url.trim().is_empty() {
                    m.avatar_url.clone()
                } else {
                    state.resolve_account_avatar_url(m.account_id)
                };
                let name = message_card::resolve_best_sender_name(state, m.account_id, &m.name);
                av_row = av_row.push(render_avatar(
                    state,
                    &av_url,
                    m.account_id,
                    &name,
                    member_avatar_size,
                ));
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
                av_row = av_row.push(render_avatar(
                    state,
                    &av_url,
                    aid,
                    &name,
                    member_avatar_size,
                ));
            }
        } else {
            av_row = av_row.push(icons::icon(icons::group(), 15.0, util_icon_color));
        }
        av_row = av_row.push(
            text(member_count.to_string())
                .size(12.0)
                .font(theme::font_semibold())
                .color(util_icon_color),
        );

        let members_btn = if web_ui {
            button(av_row)
                .padding([3, 8])
                .style(web_member_count_pill_button)
                .on_press(UiMessage::ToggleRightPanel)
        } else {
            button(av_row)
                .padding([4, 8])
                .style(theme::ghost_button)
                .on_press(UiMessage::ToggleRightPanel)
        };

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
        16.0,
        if tasks_highlighted {
            p.accent_primary
        } else {
            util_icon_color
        },
    )]
    .spacing(4.0)
    .align_y(alignment::Vertical::Center);

    if open_task_count > 0 {
        tasks_inner = tasks_inner.push(
            container(
                text(open_task_count.to_string())
                    .size(12.0)
                    .font(theme::font_bold())
                    .color(if tasks_highlighted {
                        p.tag_reply_fg
                    } else {
                        util_icon_color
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
    let files_btn = button(icons::icon(icons::files(), 16.0, util_icon_color))
        .padding([6, 7])
        .style(theme::toolbar_button(false))
        .on_press(UiMessage::OpenFileManager(room_id));
    right_cluster = right_cluster.push(styled_tooltip(
        files_btn,
        s.files_title,
        tooltip::Position::Bottom,
    ));

    // Chatwork Live video call button
    let live_btn = button(icons::icon(icons::video(), 16.0, util_icon_color))
        .padding([6, 7])
        .style(theme::toolbar_button(false))
        .on_press(UiMessage::OpenChatworkLive(room_id));
    right_cluster = right_cluster.push(styled_tooltip(
        live_btn,
        s.chatwork_live,
        tooltip::Position::Bottom,
    ));

    // Room Settings button
    let settings_btn = button(icons::icon(icons::settings(), 16.0, util_icon_color))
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
            util_icon_color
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
        .height(Length::Fixed(header_height))
        .padding([0, if center_w < 560.0 { 10 } else { 16 }])
        .center_y(Length::Fixed(header_height))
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
                    .size(12.0)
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
            .size(13.0)
            .font(theme::font_semibold())
            .color(p.accent_primary)
            .shaping(text::Shaping::Advanced),
        text(count_text)
            .size(12.0)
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
        .size(12.0)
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
                .size(12.0)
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
                .size(14.0)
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
                    .size(14.0)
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
    let web_ui = theme::is_chatwork_web_ui_mode();
    let top_slot: Element<'a, UiMessage> = if state.loading_older_messages {
        let loading_pill = if web_ui {
            let (_, _, fg) = web_date_divider_colors(p);
            container(
                text(s.loading)
                    .size(12.0)
                    .color(fg)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([4, 14])
            .style(web_date_divider_pill_style)
        } else {
            container(
                text(s.loading)
                    .size(12.0)
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([5, 14])
            .style(theme::date_divider_pill)
        };
        container(loading_pill)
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
            list_items.push(render_unread_divider(p, s.unread_divider));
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
                        .size(12.0)
                        .font(theme::font_bold())
                        .color(theme::contrast_text_for(p.badge_mention)),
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

    let web_ui = theme::is_chatwork_web_ui_mode();
    let pill = if web_ui {
        let (_, _, label_fg) = web_date_divider_colors(p);
        container(
            text(label)
                .size(12.0)
                .font(theme::font_semibold())
                .color(label_fg)
                .shaping(text::Shaping::Advanced),
        )
        .padding([3, 12])
        .style(web_date_divider_pill_style)
    } else {
        container(
            text(label)
                .size(12.0)
                .font(theme::font_semibold())
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .padding([3, 12])
        .style(theme::date_divider_pill)
    };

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
fn render_unread_divider<'a>(p: &ChatworkPalette, label: &str) -> Element<'a, UiMessage> {
    let web_ui = theme::is_chatwork_web_ui_mode();
    let badge_fg = theme::contrast_text_for(p.unread_divider);
    let line_thickness = if web_ui { 1 } else { 2 };

    let badge = container(
        text(label.to_string())
            .size(12.0)
            .font(theme::font_bold())
            .color(badge_fg)
            .shaping(text::Shaping::Advanced),
    )
    .padding([2, 12])
    .style(unread_divider_badge_style);

    let divider = row![
        container(rule::horizontal(line_thickness).style(theme::unread_rule)).width(Length::Fill),
        badge,
        container(rule::horizontal(line_thickness).style(theme::unread_rule)).width(Length::Fill),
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
                    .size(12.0)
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
                .size(13.0)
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
                .size(13.0)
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
                .size(15.0)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::themes::contrast_ratio;

    #[test]
    fn chatwork_web_ui_mode_header_and_divider_specs_match_maruni_and_wcag_aa() {
        // 1. Header metrics: 48px / 28px avatar in Web UI mode, 52px / 34px otherwise
        assert_eq!(room_header_metrics(true), (48.0, 28.0, 20.0));
        assert_eq!(room_header_metrics(false), (52.0, 34.0, 22.0));

        // 2. Light Maruni (chatwork-web-100)
        let (_, web_light) = theme::resolve_builtin_palette("chatwork-web-100")
            .expect("chatwork-web-100 built-in theme must exist");
        assert_eq!(web_header_icon_color(&web_light, true), theme::hex(0x2A477F));
        assert_eq!(
            web_header_icon_color(&web_light, false),
            web_light.text_secondary
        );
        let (l_bg, l_border, l_fg) = web_date_divider_colors(&web_light);
        assert_eq!(l_bg, theme::hex(0xFFFFFF));
        assert_eq!(l_border, theme::hex(0xD2DBE5));
        assert_eq!(l_fg, theme::hex(0x436475));
        assert!(
            contrast_ratio(theme::color_to_rgba(l_fg), theme::color_to_rgba(l_bg)) >= 4.5,
            "Web Light date divider label must pass WCAG AA"
        );
        assert!(
            contrast_ratio(
                theme::color_to_rgba(theme::contrast_text_for(web_light.unread_divider)),
                theme::color_to_rgba(web_light.unread_divider)
            ) >= 4.5,
            "Web Light unread divider label must pass WCAG AA"
        );

        // 3. Dark Maruni (chatwork-web-dark-100)
        let (_, web_dark) = theme::resolve_builtin_palette("chatwork-web-dark-100")
            .expect("chatwork-web-dark-100 built-in theme must exist");
        assert_eq!(web_header_icon_color(&web_dark, true), theme::hex(0x86A9BB));
        assert_eq!(
            web_header_icon_color(&web_dark, false),
            web_dark.text_secondary
        );
        let (d_bg, d_border, d_fg) = web_date_divider_colors(&web_dark);
        assert_eq!(d_bg, theme::hex(0x182D46));
        assert_eq!(d_border, theme::hex(0x36506E));
        assert_eq!(d_fg, theme::hex(0x86A9BB));
        assert!(
            contrast_ratio(theme::color_to_rgba(d_fg), theme::color_to_rgba(d_bg)) >= 4.5,
            "Web Dark date divider label must pass WCAG AA"
        );
        assert!(
            contrast_ratio(
                theme::color_to_rgba(theme::contrast_text_for(web_dark.unread_divider)),
                theme::color_to_rgba(web_dark.unread_divider)
            ) >= 4.5,
            "Web Dark unread divider label must pass WCAG AA"
        );
    }
}
