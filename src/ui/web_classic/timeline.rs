//! 100% Original Chatwork Web (`www.chatwork.com` Maruni UI) Center Message Timeline.
//!
//! Completely separate from the default THK-Chat `src/ui/timeline.rs` + `src/ui/message_card.rs`
//! layout (reusing only `pub(crate)` BBCode / avatar / reaction / attachment / translation
//! helpers from `crate::ui::message_card` with zero logic duplication).
//!
//! Layout & visual parity with live Chatwork Web (`chatwork_web_ref_main.png` +
//! `chatwork_web_ref_hover.png`, Light Maruni + Dark Maruni):
//! - No room header here: `web_classic::room_header` renders the full-span 49px header above both
//!   the center timeline and right panel.
//! - Seamless `#F8FAFC` (Light) / `#13202F` (Dark) canvas with ZERO per-row bottom hairlines.
//! - Hovered rows highlight as `#FFFFFF` (`#18283B` dark) cards with `1px #CADAF7` (`#2E5190` dark)
//!   border and `4px` radius; mentioned rows (`[To:me]`/`[toall]`) use `#E4F6F3` (`#013738` dark)
//!   with a `4px #57CAB3` (`#00856A` dark) accent stripe on the RIGHT edge.
//! - Floating bottom-right `30px` hover action toolbar (`Reply`, `Reaction`, `Quote`, `Bookmark`,
//!   `Task`, `Link`, `Translate`, AI draft reply, plus `Edit` & `Delete` for own messages) mounted
//!   ONLY on the single active hovered/picker-open row with `mouse_area` wrapped OUTSIDE `stack!`.
//! - Fixed-depth widget tree around `scrollable` (`state.timeline_scroll_id`) + unconditional
//!   `stack![scroll, floating_overlay]` so Iced never resets scroll state.

use std::borrow::Cow;

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use iced::alignment;
use iced::border::Border;
use iced::widget::{
    button, column, container, mouse_area, opaque, row, rule, scrollable, space, stack, text,
    tooltip,
};
use iced::{Background, Color, Element, Length, Padding, Shadow, Theme, Vector};

use crate::domain::bbcode::{parse_bbcode, to_plain_text, BbNode};
use crate::domain::i18n::{format_translated_count, strings, Language};
use crate::ui::icons;
use crate::ui::message_card::{
    collect_code_nodes, collect_download_file_ids, flatten_parsed_nodes_plain,
    format_timestamp_full, format_timestamp_hm, is_file_image, parsed_nodes_mention_user,
    render_attachment_card, render_avatar, render_bbcode_nodes, render_extended_reaction_picker,
    render_inline_translation_card, render_media_card, render_reaction_bar,
    render_text_select_panel, resolve_best_sender_name, resolved_lang, should_show_reaction_bar,
    styled_tooltip,
};
use crate::ui::state::{
    ChatMessage, FileItem, FullPageTranslateState, NativeAppState, RoomItem, SyncStatus, UiMessage,
};
use crate::ui::theme::{self, ChatworkPalette};

// =============================================================================
// 100% Live Chatwork Web Maruni Light & Dark Timeline Palette
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq)]
struct WebTimelineColors {
    canvas_bg: Color,
    row_hover_bg: Color,
    row_hover_border: Color,
    mention_bg: Color,
    mention_hover_bg: Color,
    mention_stripe: Color,
    highlight_bg: Color,
    highlight_stripe: Color,
    sender_name: Color,
    timestamp: Color,
    date_rule: Color,
    unread_accent: Color,
    hover_bar_bg: Color,
    hover_bar_border: Color,
    hover_btn_fg: Color,
    hover_btn_hover_bg: Color,
    ai_tint: Color,
    ai_pill_bg: Color,
    scroll_btn_bg: Color,
    scroll_btn_hover_bg: Color,
    scroll_btn_border: Color,
    scroll_btn_icon: Color,
    system_pill_bg: Color,
    system_pill_border: Color,
}

impl WebTimelineColors {
    fn for_mode(is_dark: bool) -> Self {
        if is_dark {
            Self {
                canvas_bg: theme::hex(0x13202F),
                row_hover_bg: theme::hex(0x18283B),
                row_hover_border: theme::hex(0x2E5190),
                mention_bg: theme::hex(0x013738),
                mention_hover_bg: theme::hex(0x023B3C),
                mention_stripe: theme::hex(0x00856A),
                highlight_bg: theme::hex(0x1A3A5C),
                highlight_stripe: theme::hex(0x78A7FF),
                sender_name: theme::hex(0x86A9BB),
                timestamp: theme::hex(0x92A6B8),
                date_rule: theme::hex(0x203650),
                unread_accent: theme::hex(0xF25C69),
                hover_bar_bg: theme::hex(0x182D46),
                hover_bar_border: theme::hex(0x2E5190),
                hover_btn_fg: theme::hex(0x86A9BB),
                hover_btn_hover_bg: theme::hex(0x1F3552),
                ai_tint: theme::hex(0xC4B5FD),
                ai_pill_bg: theme::hex(0x2A2352),
                scroll_btn_bg: theme::hex(0x182D46),
                scroll_btn_hover_bg: theme::hex(0x1F3552),
                scroll_btn_border: theme::hex(0x36506E),
                scroll_btn_icon: theme::hex(0x78A7FF),
                system_pill_bg: theme::hex(0x182D46),
                system_pill_border: theme::hex(0x203650),
            }
        } else {
            Self {
                canvas_bg: theme::hex(0xF8FAFC),
                row_hover_bg: theme::hex(0xFFFFFF),
                row_hover_border: theme::hex(0xCADAF7),
                mention_bg: theme::hex(0xE4F6F3),
                mention_hover_bg: theme::hex(0xEFFBF8),
                mention_stripe: theme::hex(0x57CAB3),
                highlight_bg: theme::hex(0xDCF0FA),
                highlight_stripe: theme::hex(0x1A51B7),
                sender_name: theme::hex(0x436475),
                timestamp: theme::hex(0x6B6B6B),
                date_rule: theme::hex(0xEBEFF4),
                unread_accent: theme::hex(0xC42760),
                hover_bar_bg: theme::hex(0xFFFFFF),
                hover_bar_border: theme::hex(0xCADAF7),
                hover_btn_fg: theme::hex(0x2A477F),
                hover_btn_hover_bg: theme::hex_alpha(0xCCDFF5, 0.5),
                ai_tint: theme::hex(0x5B4BE8),
                ai_pill_bg: theme::hex(0xDFE4FA),
                scroll_btn_bg: theme::hex(0xF2F2F2),
                scroll_btn_hover_bg: theme::hex(0xE1E7F0),
                scroll_btn_border: theme::hex(0xD2DBE5),
                scroll_btn_icon: theme::hex(0x2A477F),
                system_pill_bg: theme::hex(0xFFFFFF),
                system_pill_border: theme::hex(0xD2DBE5),
            }
        }
    }
}

fn web_canvas_style(is_dark: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme: &Theme| {
        let p = theme::palette_from_theme(theme);
        let c = WebTimelineColors::for_mode(is_dark);
        container::Style {
            background: Some(Background::Color(c.canvas_bg)),
            text_color: Some(p.text_primary),
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

fn web_message_row_style(
    is_dark: bool,
    is_mention: bool,
    is_highlighted: bool,
    is_hovered: bool,
) -> impl Fn(&Theme) -> container::Style {
    move |theme: &Theme| {
        let p = theme::palette_from_theme(theme);
        let c = WebTimelineColors::for_mode(is_dark);
        let (bg, border_color) = if is_highlighted {
            (
                Some(Background::Color(c.highlight_bg)),
                if is_hovered {
                    c.row_hover_border
                } else {
                    Color::TRANSPARENT
                },
            )
        } else if is_mention {
            if is_hovered {
                (Some(Background::Color(c.mention_hover_bg)), c.row_hover_border)
            } else {
                (Some(Background::Color(c.mention_bg)), Color::TRANSPARENT)
            }
        } else if is_hovered {
            (Some(Background::Color(c.row_hover_bg)), c.row_hover_border)
        } else {
            (None, Color::TRANSPARENT)
        };
        container::Style {
            background: bg,
            text_color: Some(p.text_primary),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 4.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

fn web_hover_bar_container_style(is_dark: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| {
        let c = WebTimelineColors::for_mode(is_dark);
        container::Style {
            background: Some(Background::Color(c.hover_bar_bg)),
            text_color: Some(c.hover_btn_fg),
            border: Border {
                color: c.hover_bar_border,
                width: 1.0,
                radius: 3.0.into(),
            },
            shadow: Shadow {
                color: theme::hex_alpha(0x000000, if is_dark { 0.36 } else { 0.18 }),
                offset: Vector::new(0.0, 1.0),
                blur_radius: 4.0,
            },
            snap: true,
        }
    }
}

fn web_hover_action_btn_style(
    is_dark: bool,
    fg_override: Option<Color>,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme: &Theme, status: button::Status| {
        let c = WebTimelineColors::for_mode(is_dark);
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => {
                Some(Background::Color(c.hover_btn_hover_bg))
            }
            _ => None,
        };
        button::Style {
            background: bg,
            text_color: fg_override.unwrap_or(c.hover_btn_fg),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 3.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

fn web_hover_ai_btn_style(is_dark: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme: &Theme, status: button::Status| {
        let c = WebTimelineColors::for_mode(is_dark);
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => c.hover_btn_hover_bg,
            _ => c.ai_pill_bg,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: c.ai_tint,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 999.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

fn web_scroll_to_bottom_btn_style(
    is_dark: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme: &Theme, status: button::Status| {
        let c = WebTimelineColors::for_mode(is_dark);
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => c.scroll_btn_hover_bg,
            _ => c.scroll_btn_bg,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: c.scroll_btn_icon,
            border: Border {
                color: c.scroll_btn_border,
                width: 1.0,
                radius: 16.0.into(),
            },
            shadow: Shadow {
                color: theme::hex_alpha(0x000000, if is_dark { 0.35 } else { 0.16 }),
                offset: Vector::new(0.0, 2.0),
                blur_radius: 6.0,
            },
            snap: true,
        }
    }
}

fn web_rule_color(color: Color) -> impl Fn(&Theme) -> rule::Style {
    move |_theme: &Theme| rule::Style {
        color,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

// =============================================================================
// Public Timeline View Entry Point (NO room header — rendered by `room_header`)
// =============================================================================

/// Render the 100% Chatwork Web center message timeline canvas (banners + scrollable message feed
/// + floating scroll-to-bottom button).
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let is_dark = state.is_dark();
    let p = theme::palette(is_dark);
    let c = WebTimelineColors::for_mode(is_dark);
    let lang = resolved_lang(state);
    let s = strings(lang);

    let Some(room) = state.active_room() else {
        return render_empty_workspace(state, &p, lang, is_dark);
    };

    // Optional banners slot (always occupies child index 0 so child index 1 `timeline_area`
    // NEVER shifts when connection / translation / error banners toggle — preserving Scrollable!).
    let mut banners = column![].width(Length::Fill);

    if let Some(conn_banner) = render_connection_strip(state, &p, lang) {
        banners = banners.push(conn_banner);
    }

    if state.full_page_translate.active {
        banners = banners.push(render_full_page_translate_banner(
            &p,
            lang,
            &state.full_page_translate,
        ));
    }

    if !state.active_messages().is_empty() {
        if let Some(err) = state.room_messages_error.get(&room.room_id) {
            banners = banners.push(render_room_error_banner(&p, lang, room.room_id, err));
        }
    }

    let timeline_area = render_timeline_area(state, &p, &c, lang, s, room);

    let content = column![banners, timeline_area]
        .width(Length::Fill)
        .height(Length::Fill);

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(web_canvas_style(is_dark))
        .into()
}

/// Empty workspace placeholder when no room is selected.
fn render_empty_workspace<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    is_dark: bool,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let variant = state.config.icon_variant().as_str();

    let center_box = column![
        icons::brand_icon(variant, 56.0),
        text("Chatwork")
            .size(18.0)
            .font(theme::font_bold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
        text(s.select_room_prompt)
            .size(14.0)
            .font(theme::active_ui_font())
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
        .style(web_canvas_style(is_dark))
        .into()
}

// =============================================================================
// Virtualized / Windowed Scrollable Feed
// =============================================================================

fn render_timeline_area<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    c: &WebTimelineColors,
    lang: Language,
    s: &'static crate::domain::i18n::Strings,
    room: &'a RoomItem,
) -> Element<'a, UiMessage> {
    let is_dark = p.is_dark;
    let messages = state.active_messages();

    if state.loading_room_messages && messages.is_empty() {
        return container(
            text(s.loading)
                .size(14.0)
                .font(theme::active_ui_font())
                .color(c.timestamp)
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
                icons::icon(icons::my_chat(), 28.0, c.timestamp),
                text(s.no_messages)
                    .size(14.0)
                    .font(theme::active_ui_font())
                    .color(c.timestamp)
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

    // Windowed slice: keep render tree bounded to `timeline_visible_window` (min 20)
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

    let mut list_items: Vec<Element<'a, UiMessage>> = Vec::with_capacity(visible_slice.len() + 8);

    // Top slot (ALWAYS 1 element at index 0 for widget-tree stability)
    let server_has_more = state
        .has_more_older
        .get(&room.room_id)
        .copied()
        .unwrap_or(true);
    let top_slot: Element<'a, UiMessage> = if state.loading_older_messages {
        let pill_bg = c.system_pill_bg;
        let pill_border = c.system_pill_border;
        let pill_fg = c.sender_name;
        container(
            container(
                text(s.loading)
                    .size(12.0)
                    .font(theme::active_ui_font())
                    .color(pill_fg)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([4, 14])
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(pill_bg)),
                text_color: Some(pill_fg),
                border: Border {
                    color: pill_border,
                    width: 1.0,
                    radius: 12.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }),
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
                icons::icon(icons::arrow_up(), 13.0, c.hover_btn_fg),
                text(label)
                    .size(12.0)
                    .font(theme::font_semibold())
                    .color(c.hover_btn_fg)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6.0)
            .align_y(alignment::Vertical::Center),
        )
        .padding([5, 14])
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
                list_items.push(render_web_date_divider(c, lang, d, today));
            }
        }

        // Unread Divider
        let is_unread_divider = state
            .unread_divider_message_id
            .as_deref()
            .is_some_and(|uid| uid == msg.message_id);
        if is_unread_divider {
            list_items.push(render_web_unread_divider(c, s.unread_divider));
        }

        // Consecutive sender grouping (same sender, same date, <= 5 min apart)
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

        list_items.push(render_web_message_row(state, p, c, lang, msg, grouped));

        prev_date = cur_date;
        prev_msg = Some(msg);
    }

    // Bottom breathing room above composer hairline
    list_items.push(space().height(Length::Fixed(14.0)).into());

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
    // ALWAYS return `stack![scroll, floating_overlay]` unconditionally so `scrollable` NEVER
    // loses scroll position when `timeline_scrolled_up` flips!
    let floating_overlay: Element<'a, UiMessage> = if state.timeline_scrolled_up {
        let chevron_btn = button(
            container(icons::icon(icons::chevron_down(), 16.0, c.scroll_btn_icon))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .width(Length::Fixed(32.0))
        .height(Length::Fixed(32.0))
        .padding(0)
        .style(web_scroll_to_bottom_btn_style(is_dark))
        .on_press(UiMessage::JumpToLatestMessages);

        let mut floating_cluster = row![]
            .spacing(6.0)
            .align_y(alignment::Vertical::Center);

        if room.unread_num > 0 {
            let unread_bg = c.unread_accent;
            let unread_fg = theme::contrast_text_for(unread_bg);
            floating_cluster = floating_cluster.push(
                container(
                    text(room.unread_num.to_string())
                        .size(11.0)
                        .font(theme::font_bold())
                        .color(unread_fg),
                )
                .padding([2, 7])
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(unread_bg)),
                    text_color: Some(unread_fg),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: 10.0.into(),
                    },
                    shadow: Shadow::default(),
                    snap: true,
                }),
            );
        }

        floating_cluster = floating_cluster.push(styled_tooltip(
            chevron_btn,
            s.jump_to_latest,
            tooltip::Position::Left,
        ));

        container(opaque(floating_cluster))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(alignment::Horizontal::Right)
            .align_y(alignment::Vertical::Bottom)
            .padding(Padding {
                top: 0.0,
                right: 16.0,
                bottom: 12.0,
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

// =============================================================================
// 100% Live Chatwork Web Message Row + Floating Bottom-Right Hover Toolbar
// =============================================================================

fn render_web_message_row<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    c: &WebTimelineColors,
    lang: Language,
    msg: &'a ChatMessage,
    grouped: bool,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let is_dark = p.is_dark;
    let compact = state.config.compact_mode;

    // Zero-parse fast path: borrow pre-parsed AST directly from `ChatMessage::parsed_nodes`.
    let parsed_nodes: Cow<'a, [BbNode]> = if msg.is_deleted {
        Cow::Borrowed(&[])
    } else if !msg.parsed_nodes.is_empty() || msg.body.trim().is_empty() {
        Cow::Borrowed(msg.parsed_nodes.as_slice())
    } else {
        Cow::Owned(parse_bbcode(&msg.body))
    };

    // Centered pure system notices
    if !msg.is_deleted && msg.is_pure_system && msg.file_attachments.is_empty() {
        return render_web_system_notice(state, c, msg, &parsed_nodes);
    }

    let my_id = state.my_account_id();
    let is_me = my_id != 0 && msg.account_id == my_id;
    let is_hovered = state.hovered_message_id.as_deref() == Some(msg.message_id.as_str());
    let is_highlighted = state.highlighted_message_id.as_deref() == Some(msg.message_id.as_str());
    let is_reaction_picker_open =
        state.reaction_picker_message_id.as_deref() == Some(msg.message_id.as_str());
    let is_text_selecting =
        !msg.is_deleted && state.text_select_message_id.as_deref() == Some(msg.message_id.as_str());
    let is_mention = !msg.is_deleted
        && !is_me
        && (msg.mentions_me || parsed_nodes_mention_user(&parsed_nodes, my_id));

    let sender_name = resolve_best_sender_name(state, msg.account_id, &msg.sender_name);
    let sender_org = resolve_sender_organization(state, msg.account_id, msg.room_id);
    let resolved_avatar = state.resolve_account_avatar_url(msg.account_id);
    let avatar_url = if !msg.sender_avatar_url.trim().is_empty() {
        msg.sender_avatar_url.as_str()
    } else {
        resolved_avatar.as_str()
    };

    let avatar_size = 32.0;
    let time_mmdd_hm = format_timestamp_mmdd_hm(msg.send_time);
    let time_hm = format_timestamp_hm(msg.send_time);

    // Left 32px avatar column (clickable to open Member Action modal; hidden on grouped rows)
    const GROUPED_GUTTER_MIN_HEIGHT: f32 = 20.0;
    let avatar_col: Element<'a, UiMessage> = if !grouped {
        let av = render_avatar(state, avatar_url, msg.account_id, &sender_name, avatar_size);
        if msg.account_id > 0 {
            button(av)
                .padding(0)
                .style(theme::ghost_button)
                .on_press(UiMessage::OpenMemberActionModal {
                    account_id: msg.account_id,
                    room_id: Some(msg.room_id),
                })
                .into()
        } else {
            av
        }
    } else if is_hovered && !time_hm.is_empty() {
        container(
            text(time_hm)
                .size(11.0)
                .font(theme::active_ui_font())
                .color(c.timestamp),
        )
            .width(Length::Fixed(avatar_size))
            .height(Length::Fixed(GROUPED_GUTTER_MIN_HEIGHT))
            .align_x(alignment::Horizontal::Right)
            .padding(Padding {
                top: 2.0,
                right: 2.0,
                bottom: 0.0,
                left: 0.0,
            })
            .into()
    } else {
        space()
            .width(Length::Fixed(avatar_size))
            .height(Length::Fixed(GROUPED_GUTTER_MIN_HEIGHT))
            .into()
    };

    // Content column (`12px` right of avatar)
    let mut content_col = column![]
        .spacing(if compact { 3.0 } else { 4.0 })
        .width(Length::Fill);

    // Header row (when `!grouped`):
    // 13px BOLD `#436475` (`#86A9BB` dark) clickable Sender Name + 11px Org Name + (edited) +
    // bookmark icon + right-aligned 11px `#6B6B6B` (`#92A6B8` dark) `MM/DD HH:MM` timestamp
    if !grouped {
        let sender_name_text = text(sender_name.clone())
            .size(13.0)
            .font(theme::font_bold())
            .color(c.sender_name)
            .shaping(text::Shaping::Advanced);

        let sender_el: Element<'a, UiMessage> = if msg.account_id > 0 {
            button(sender_name_text)
                .padding([0, 2])
                .style(theme::ghost_button)
                .on_press(UiMessage::OpenMemberActionModal {
                    account_id: msg.account_id,
                    room_id: Some(msg.room_id),
                })
                .into()
        } else {
            sender_name_text.into()
        };

        let mut meta_row = row![sender_el]
            .spacing(6.0)
            .align_y(alignment::Vertical::Center)
            .width(Length::Fill);

        if !sender_org.is_empty() {
            meta_row = meta_row.push(
                text(sender_org)
                    .size(11.0)
                    .font(theme::active_ui_font())
                    .color(c.sender_name)
                    .shaping(text::Shaping::Advanced),
            );
        }

        if msg.is_edited {
            meta_row = meta_row.push(
                text(format!("({})", s.edited_label))
                    .size(11.0)
                    .font(theme::active_ui_font())
                    .color(c.timestamp)
                    .shaping(text::Shaping::Advanced),
            );
        }

        if msg.is_bookmarked {
            meta_row = meta_row.push(
                button(icons::icon(icons::bookmark_filled(), 12.0, p.warning))
                    .padding([1, 3])
                    .style(theme::ghost_button)
                    .on_press(UiMessage::ToggleBookmark {
                        room_id: msg.room_id,
                        message_id: msg.message_id.clone(),
                    }),
            );
        }

        meta_row = meta_row.push(space::horizontal());

        if !time_mmdd_hm.is_empty() {
            let full_ts = format_timestamp_full(msg.send_time);
            let ts_label = text(time_mmdd_hm)
                .size(11.0)
                .font(theme::active_ui_font())
                .color(c.timestamp);
            if !full_ts.is_empty() {
                let posted_tip = match lang {
                    Language::Vi => format!("Đã gửi: {full_ts}"),
                    Language::Ja => format!("投稿日時: {full_ts}"),
                    Language::En => format!("Posted: {full_ts}"),
                };
                meta_row = meta_row.push(styled_tooltip(ts_label, posted_tip, tooltip::Position::Top));
            } else {
                meta_row = meta_row.push(ts_label);
            }
        }

        content_col = content_col.push(meta_row);
    }

    // Message Body (`14px` `#242424` / `#DCE0E5` via `render_bbcode_nodes` + drag-select + files)
    let translation = state.message_translations.get(&msg.message_id);
    if msg.is_deleted {
        content_col = content_col.push(
            text(s.deleted_message)
                .size(13.0)
                .font(theme::active_ui_font())
                .color(c.timestamp)
                .shaping(text::Shaping::Advanced),
        );
    } else if is_text_selecting {
        content_col = content_col.push(render_text_select_panel(state, p, lang));
    } else {
        let hide_original = state.full_page_translate.active
            && state.full_page_translate.hide_original
            && translation.is_some_and(|t| {
                !t.loading && t.error.is_none() && !t.translated_text.trim().is_empty()
            });

        let body_el: Option<Element<'a, UiMessage>> = if hide_original {
            let code_nodes: Vec<BbNode> = collect_code_nodes(&parsed_nodes);
            if code_nodes.is_empty() {
                None
            } else {
                Some(render_bbcode_nodes(state, &code_nodes, msg.room_id))
            }
        } else {
            Some(render_bbcode_nodes(state, &parsed_nodes, msg.room_id))
        };

        if let Some(el) = body_el {
            let selectable_plain =
                flatten_parsed_nodes_plain(state, &parsed_nodes, msg.room_id, lang);
            let select_text = if selectable_plain.trim().is_empty() {
                msg.body.clone()
            } else {
                selectable_plain
            };
            content_col = content_col.push(
                mouse_area(el)
                    .on_double_click(UiMessage::StartMessageTextSelect {
                        room_id: msg.room_id,
                        message_id: msg.message_id.clone(),
                        text: select_text.clone(),
                    })
                    .on_right_press(UiMessage::StartMessageTextSelect {
                        room_id: msg.room_id,
                        message_id: msg.message_id.clone(),
                        text: select_text,
                    }),
            );
        }

        // Structured file_attachments not already rendered via [download:id]/[preview]
        if !msg.file_attachments.is_empty() {
            let rendered_file_ids = collect_download_file_ids(&parsed_nodes);
            let extra_files: Vec<&FileItem> = msg
                .file_attachments
                .iter()
                .filter(|f| !rendered_file_ids.contains(&f.file_id))
                .collect();
            for file in extra_files {
                if is_file_image(&file.filename, Some(file))
                    || state.file_preview_handle(file.file_id, msg.room_id).is_some()
                {
                    content_col = content_col.push(render_media_card(
                        state,
                        p,
                        lang,
                        msg.room_id,
                        file.file_id,
                        Some(&file.filename),
                        None,
                        Some(file),
                    ));
                } else {
                    content_col = content_col.push(render_attachment_card(
                        state,
                        p,
                        msg.room_id,
                        file.file_id,
                        &file.filename,
                        Some(file),
                    ));
                }
            }
        }
    }

    // Inline Translation Card directly under message body
    if let Some(tr) = translation {
        content_col = content_col.push(render_inline_translation_card(p, lang, msg, tr));
    }

    // Reaction Pills Bar (24px tall 4px-radius pills with 16px animated GIFs + "+" button)
    if should_show_reaction_bar(msg) {
        content_col = content_col.push(render_reaction_bar(
            state,
            p,
            msg,
            alignment::Horizontal::Left,
        ));
    }

    // Extended 49-Reaction Animated GIF Picker Popover (when toggled open for this message)
    if is_reaction_picker_open && !msg.is_deleted {
        content_col = content_col.push(render_extended_reaction_picker(state, p, lang, msg));
    }

    let row_body = row![avatar_col, content_col]
        .spacing(12.0)
        .align_y(alignment::Vertical::Top)
        .width(Length::Fill);

    let (top_pad, bottom_pad) = web_row_vertical_padding(grouped, compact);

    // Outer row shell (`padding: [8, 16, 8, 22]`, `border-radius: 4px`, seamless open feed)
    let styled_row = container(row_body)
        .width(Length::Fill)
        .padding(Padding {
            top: top_pad,
            right: 16.0,
            bottom: bottom_pad,
            left: 22.0,
        })
        .style(web_message_row_style(
            is_dark,
            is_mention,
            is_highlighted,
            is_hovered,
        ));

    // Mention / Jump Highlight 4px RIGHT-edge accent stripe (1:1 live www.chatwork.com)
    let row_with_accent: Element<'a, UiMessage> = if is_mention || is_highlighted {
        let stripe_color = if is_highlighted {
            c.highlight_stripe
        } else {
            c.mention_stripe
        };
        let stripe = container(space().width(Length::Fixed(4.0)).height(Length::Fill))
            .width(Length::Fixed(4.0))
            .height(Length::Fill)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(stripe_color)),
                ..container::Style::default()
            });
        let right_stripe = container(stripe)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(alignment::Horizontal::Right);
        stack![styled_row, right_stripe].into()
    } else {
        styled_row.into()
    };

    // Floating bottom-right hover action toolbar (ONLY mounted on the single hovered/picker-open row).
    // `mouse_area` wraps OUTSIDE `stack![row_with_accent, positioned_bar]` so moving onto the
    // opaque toolbar never causes flicker!
    let show_hover_bar =
        !msg.is_deleted && !is_text_selecting && (is_hovered || is_reaction_picker_open);

    let inner: Element<'a, UiMessage> = if show_hover_bar {
        let floating_bar = render_web_hover_action_bar(
            state,
            p,
            c,
            lang,
            msg,
            &sender_name,
            is_me,
            is_reaction_picker_open,
        );

        let positioned_bar = container(opaque(floating_bar))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(alignment::Horizontal::Right)
            .align_y(alignment::Vertical::Bottom)
            .padding(Padding {
                top: 0.0,
                right: 12.0,
                bottom: 2.0,
                left: 0.0,
            });

        stack![row_with_accent, positioned_bar].into()
    } else {
        row_with_accent
    };

    let enter_msg = if msg.is_deleted {
        UiMessage::MessageHovered(None)
    } else {
        UiMessage::MessageHovered(Some(msg.message_id.clone()))
    };

    mouse_area(inner).on_enter(enter_msg).into()
}

/// Floating bottom-right 30px Chatwork Web hover action toolbar (`chatwork_web_ref_hover.png`):
/// `#FFFFFF` (`#182D46` dark), `1px #CADAF7` (`#2E5190` dark) border, `3px` radius, `#2A477F`
/// (`#86A9BB` dark) icon + `12px` label buttons (`Reply`, `Reaction`, `Quote`, `Bookmark`,
/// `Task`, `Link`, `Translate`, AI draft reply, plus `Edit` & `Delete` for own messages).
#[allow(clippy::too_many_arguments)]
fn render_web_hover_action_bar<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    c: &WebTimelineColors,
    lang: Language,
    msg: &'a ChatMessage,
    sender_name: &str,
    is_me: bool,
    reaction_picker_open: bool,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let is_dark = p.is_dark;
    let center_w = state.effective_center_width();
    let show_labels = if is_me {
        center_w >= 760.0
    } else {
        center_w >= 640.0
    };

    let (
        lbl_reply,
        lbl_react,
        lbl_quote,
        lbl_bookmark,
        lbl_task,
        lbl_link,
        lbl_translate,
        lbl_edit,
        lbl_delete,
    ) = match lang {
        Language::Vi => (
            "Trả lời",
            "Biểu cảm",
            "Trích dẫn",
            "Đánh dấu",
            "Task",
            "Link",
            "Dịch",
            "Sửa",
            "Xóa",
        ),
        Language::Ja => (
            "返信",
            "リアクション",
            "引用",
            "ブックマーク",
            "タスク",
            "リンク",
            "翻訳",
            "編集",
            "削除",
        ),
        Language::En => (
            "Reply",
            "Reaction",
            "Quote",
            "Bookmark",
            "Task",
            "Link",
            "Translate",
            "Edit",
            "Delete",
        ),
    };

    let make_btn = |icon_handle: iced::widget::svg::Handle,
                    icon_color: Color,
                    short_label: &'static str,
                    tip: &'static str,
                    fg_override: Option<Color>,
                    on_press: UiMessage|
     -> Element<'a, UiMessage> {
        let fg = fg_override.unwrap_or(c.hover_btn_fg);
        let content: Element<'a, UiMessage> = if show_labels {
            row![
                icons::icon(icon_handle, 14.0, icon_color),
                text(short_label)
                    .size(12.0)
                    .font(theme::active_ui_font())
                    .color(fg)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(4.0)
            .align_y(alignment::Vertical::Center)
            .into()
        } else {
            icons::icon(icon_handle, 14.0, icon_color).into()
        };

        let btn = button(content)
            .height(Length::Fixed(24.0))
            .padding(if show_labels { [2, 7] } else { [2, 6] })
            .style(web_hover_action_btn_style(is_dark, fg_override))
            .on_press(on_press);

        if show_labels && short_label == tip {
            btn.into()
        } else {
            styled_tooltip(btn, tip, tooltip::Position::Top)
        }
    };

    let mut bar = row![].spacing(2.0).align_y(alignment::Vertical::Center);

    // 1. Reply
    bar = bar.push(make_btn(
        icons::reply(),
        c.hover_btn_fg,
        lbl_reply,
        s.reply,
        None,
        UiMessage::ReplyToMessage {
            room_id: msg.room_id,
            message_id: msg.message_id.clone(),
            account_id: msg.account_id,
            sender_name: sender_name.to_string(),
        },
    ));

    // 2. Reaction (opens/toggles 49-reaction animated GIF picker)
    let react_color = if reaction_picker_open {
        p.accent_primary
    } else {
        c.hover_btn_fg
    };
    bar = bar.push(make_btn(
        icons::smile(),
        react_color,
        lbl_react,
        s.react,
        if reaction_picker_open {
            Some(p.accent_primary)
        } else {
            None
        },
        UiMessage::ToggleReactionPicker(if reaction_picker_open {
            None
        } else {
            Some(msg.message_id.clone())
        }),
    ));

    // 3. Quote
    bar = bar.push(make_btn(
        icons::quote(),
        c.hover_btn_fg,
        lbl_quote,
        s.quote,
        None,
        UiMessage::QuoteMessage {
            room_id: msg.room_id,
            account_id: msg.account_id,
            send_time: msg.send_time,
            body: msg.body.clone(),
        },
    ));

    // 4. Bookmark
    let (bm_handle, bm_icon_color, bm_tip) = if msg.is_bookmarked {
        (icons::bookmark_filled(), p.warning, s.unbookmark)
    } else {
        (icons::bookmark(), c.hover_btn_fg, s.bookmark)
    };
    bar = bar.push(make_btn(
        bm_handle,
        bm_icon_color,
        lbl_bookmark,
        bm_tip,
        None,
        UiMessage::ToggleBookmark {
            room_id: msg.room_id,
            message_id: msg.message_id.clone(),
        },
    ));

    // 5. Task
    bar = bar.push(make_btn(
        icons::tasks(),
        c.hover_btn_fg,
        lbl_task,
        s.create_task,
        None,
        UiMessage::CreateTaskFromMessage {
            room_id: msg.room_id,
            message_id: msg.message_id.clone(),
            body: msg.body.clone(),
        },
    ));

    // 6. Link
    bar = bar.push(make_btn(
        icons::link(),
        c.hover_btn_fg,
        lbl_link,
        s.copy_link,
        None,
        UiMessage::CopyMessageLink {
            room_id: msg.room_id,
            message_id: msg.message_id.clone(),
        },
    ));

    // 7. Translate
    let plain_for_translate = to_plain_text(&msg.body);
    bar = bar.push(make_btn(
        icons::translate(),
        c.hover_btn_fg,
        lbl_translate,
        s.translate,
        None,
        UiMessage::TranslateMessageInline {
            message_id: msg.message_id.clone(),
            text: plain_for_translate,
        },
    ));

    // 8. AI Draft Reply pill (matches the soft lavender circular sparkle icon in chatwork_web_ref_hover.png)
    if state.config.ai.enabled {
        let ai_reply_tip = match lang {
            Language::Vi => "Soạn phản hồi bằng AI",
            Language::Ja => "AIで返信を作成",
            Language::En => "Draft reply with AI",
        };
        let ai_btn = button(
            container(icons::icon(icons::sparkles(), 13.0, c.ai_tint))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .width(Length::Fixed(24.0))
        .height(Length::Fixed(24.0))
        .padding(0)
        .style(web_hover_ai_btn_style(is_dark))
        .on_press(UiMessage::AiDraftReplyToMessage {
            room_id: msg.room_id,
            message_id: msg.message_id.clone(),
        });
        bar = bar.push(styled_tooltip(ai_btn, ai_reply_tip, tooltip::Position::Top));
    }

    // 9. Own-message Edit & Delete actions
    if is_me {
        bar = bar.push(make_btn(
            icons::edit(),
            c.hover_btn_fg,
            lbl_edit,
            s.edit,
            None,
            UiMessage::StartEditMessage {
                room_id: msg.room_id,
                message_id: msg.message_id.clone(),
                body: msg.body.clone(),
            },
        ));

        let snippet: String = to_plain_text(&msg.body).chars().take(120).collect();
        bar = bar.push(make_btn(
            icons::trash(),
            p.danger,
            lbl_delete,
            s.delete,
            Some(p.danger),
            UiMessage::RequestDeleteMessage {
                room_id: msg.room_id,
                message_id: msg.message_id.clone(),
                snippet,
            },
        ));
    }

    container(bar)
        .height(Length::Fixed(30.0))
        .padding([2, 6])
        .center_y(Length::Fixed(30.0))
        .style(web_hover_bar_container_style(is_dark))
        .into()
}

// =============================================================================
// Dividers, System Notices & Banners
// =============================================================================

/// Centered 11px `#6B6B6B` (`#92A6B8` dark) date label flanked by 1px `#EBEFF4` (`#203650` dark) rules.
fn render_web_date_divider<'a>(
    c: &WebTimelineColors,
    lang: Language,
    date: NaiveDate,
    today: NaiveDate,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let label = if date == today {
        s.today.to_string()
    } else if today.pred_opt() == Some(date) {
        s.yesterday.to_string()
    } else {
        format!("{}/{:02}/{:02}", date.year(), date.month(), date.day())
    };

    let divider = row![
        container(rule::horizontal(1).style(web_rule_color(c.date_rule))).width(Length::Fill),
        text(label)
            .size(11.0)
            .font(theme::active_ui_font())
            .color(c.timestamp)
            .shaping(text::Shaping::Advanced),
        container(rule::horizontal(1).style(web_rule_color(c.date_rule))).width(Length::Fill),
    ]
    .spacing(12.0)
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

/// 1px `#C42760` (`#F25C69` dark) unread rule with centered 11px bold `#C42760` (`#F25C69` dark) label.
fn render_web_unread_divider<'a>(
    c: &WebTimelineColors,
    label: &str,
) -> Element<'a, UiMessage> {
    let accent = c.unread_accent;

    let divider = row![
        container(rule::horizontal(1).style(web_rule_color(accent))).width(Length::Fill),
        text(label.to_string())
            .size(11.0)
            .font(theme::font_bold())
            .color(accent)
            .shaping(text::Shaping::Advanced),
        container(rule::horizontal(1).style(web_rule_color(accent))).width(Length::Fill),
    ]
    .spacing(10.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    mouse_area(
        container(divider)
            .width(Length::Fill)
            .padding([8, 16]),
    )
    .on_enter(UiMessage::MessageHovered(None))
    .into()
}

/// Centered system notice pill for pure `[dtext:...]` Chatwork events.
fn render_web_system_notice<'a>(
    state: &'a NativeAppState,
    c: &WebTimelineColors,
    msg: &'a ChatMessage,
    nodes: &[BbNode],
) -> Element<'a, UiMessage> {
    let body = render_bbcode_nodes(state, nodes, msg.room_id);
    let ts = format_timestamp_mmdd_hm(msg.send_time);

    let mut inner = row![body]
        .spacing(6.0)
        .align_y(alignment::Vertical::Center);
    if !ts.is_empty() {
        inner = inner.push(
            text(ts)
                .size(11.0)
                .font(theme::active_ui_font())
                .color(c.timestamp),
        );
    }

    let bg = c.system_pill_bg;
    let border_color = c.system_pill_border;
    let fg = c.sender_name;
    let pill = container(inner)
        .padding([4, 14])
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(bg)),
            text_color: Some(fg),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 12.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        });

    let centered = container(pill)
        .width(Length::Fill)
        .center_x(Length::Fill)
        .padding([6, 16]);

    mouse_area(centered)
        .on_enter(UiMessage::MessageHovered(None))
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
            .font(theme::active_ui_font())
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

/// Full-Page Translation Status Banner.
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
            .font(theme::active_ui_font())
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

/// Non-intrusive error banner when refreshing or loading older messages fails.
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
            .font(theme::active_ui_font())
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

/// Centered error state when loading messages fails and no cached messages exist yet.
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

// =============================================================================
// Formatting & Metadata Helpers
// =============================================================================

fn web_row_vertical_padding(grouped: bool, compact: bool) -> (f32, f32) {
    if compact {
        if grouped {
            (3.0, 6.0)
        } else {
            (6.0, 6.0)
        }
    } else if grouped {
        (4.0, 8.0)
    } else {
        (8.0, 8.0)
    }
}

fn message_local_date(ts: i64) -> Option<NaiveDate> {
    if ts <= 0 {
        return None;
    }
    Local.timestamp_opt(ts, 0).single().map(|dt| dt.date_naive())
}

/// Format a Unix timestamp (seconds) as live Chatwork Web `MM/DD HH:MM` (e.g. `12/18 10:24`).
fn format_timestamp_mmdd_hm(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.format("%m/%d %H:%M").to_string())
        .unwrap_or_default()
}

/// Resolve sender's non-empty `organization_name` from `my_profile`, `known_accounts`,
/// active `room_members`, all `room_members`, or `contacts`.
fn resolve_sender_organization(
    state: &NativeAppState,
    account_id: u64,
    room_id: u64,
) -> String {
    if account_id == 0 {
        return String::new();
    }
    if let Some(me) = &state.my_profile {
        if me.account_id == account_id && !me.organization_name.trim().is_empty() {
            return me.organization_name.trim().to_string();
        }
    }
    if let Some(acc) = state.known_accounts.get(&account_id) {
        if !acc.organization_name.trim().is_empty() {
            return acc.organization_name.trim().to_string();
        }
    }
    if let Some(m) = state
        .members_for_room(room_id)
        .iter()
        .find(|m| m.account_id == account_id)
    {
        if !m.organization_name.trim().is_empty() {
            return m.organization_name.trim().to_string();
        }
    }
    for members in state.room_members.values() {
        if let Some(m) = members.iter().find(|m| m.account_id == account_id) {
            if !m.organization_name.trim().is_empty() {
                return m.organization_name.trim().to_string();
            }
        }
    }
    if let Some(c) = state.contacts.iter().find(|c| c.account_id == account_id) {
        if !c.organization_name.trim().is_empty() {
            return c.organization_name.trim().to_string();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::themes::contrast_ratio;

    #[test]
    fn web_classic_timeline_palette_matches_maruni_and_wcag_aa() {
        let light = WebTimelineColors::for_mode(false);
        assert_eq!(light.canvas_bg, theme::hex(0xF8FAFC));
        assert_eq!(light.row_hover_bg, theme::hex(0xFFFFFF));
        assert_eq!(light.row_hover_border, theme::hex(0xCADAF7));
        assert_eq!(light.mention_bg, theme::hex(0xE4F6F3));
        assert_eq!(light.mention_hover_bg, theme::hex(0xEFFBF8));
        assert_eq!(light.mention_stripe, theme::hex(0x57CAB3));
        assert_eq!(light.sender_name, theme::hex(0x436475));
        assert_eq!(light.timestamp, theme::hex(0x6B6B6B));
        assert_eq!(light.date_rule, theme::hex(0xEBEFF4));
        assert_eq!(light.unread_accent, theme::hex(0xC42760));
        assert_eq!(light.hover_btn_fg, theme::hex(0x2A477F));
        assert_eq!(light.scroll_btn_bg, theme::hex(0xF2F2F2));

        let dark = WebTimelineColors::for_mode(true);
        assert_eq!(dark.canvas_bg, theme::hex(0x13202F));
        assert_eq!(dark.row_hover_bg, theme::hex(0x18283B));
        assert_eq!(dark.row_hover_border, theme::hex(0x2E5190));
        assert_eq!(dark.mention_bg, theme::hex(0x013738));
        assert_eq!(dark.mention_hover_bg, theme::hex(0x023B3C));
        assert_eq!(dark.mention_stripe, theme::hex(0x00856A));
        assert_eq!(dark.sender_name, theme::hex(0x86A9BB));
        assert_eq!(dark.timestamp, theme::hex(0x92A6B8));
        assert_eq!(dark.date_rule, theme::hex(0x203650));
        assert_eq!(dark.unread_accent, theme::hex(0xF25C69));
        assert_eq!(dark.hover_btn_fg, theme::hex(0x86A9BB));
        assert_eq!(dark.scroll_btn_bg, theme::hex(0x182D46));

        for (label, c) in [("light", light), ("dark", dark)] {
            let pairs = [
                ("sender on canvas", c.sender_name, c.canvas_bg),
                ("sender on hover", c.sender_name, c.row_hover_bg),
                ("sender on mention", c.sender_name, c.mention_bg),
                ("timestamp on canvas", c.timestamp, c.canvas_bg),
                ("timestamp on hover", c.timestamp, c.row_hover_bg),
                ("timestamp on mention", c.timestamp, c.mention_bg),
                ("unread label on canvas", c.unread_accent, c.canvas_bg),
                ("hover btn on hover bar", c.hover_btn_fg, c.hover_bar_bg),
            ];
            for (name, fg, bg) in pairs {
                let ratio = contrast_ratio(theme::color_to_rgba(fg), theme::color_to_rgba(bg));
                assert!(
                    ratio >= 4.5,
                    "web_classic timeline {label} failed WCAG AA ({ratio:.2} < 4.5) for {name}"
                );
            }
        }
    }

    #[test]
    fn web_classic_row_padding_and_timestamp_formatting_are_valid() {
        assert_eq!(web_row_vertical_padding(false, false), (8.0, 8.0));
        assert_eq!(web_row_vertical_padding(true, false), (4.0, 8.0));
        assert_eq!(web_row_vertical_padding(false, true), (6.0, 6.0));
        assert_eq!(format_timestamp_mmdd_hm(0), "");
        let formatted = format_timestamp_mmdd_hm(1_734_517_440);
        assert_eq!(formatted.len(), 11); // "MM/DD HH:MM"
        assert_eq!(&formatted[2..3], "/");
        assert_eq!(&formatted[5..6], " ");
        assert_eq!(&formatted[8..9], ":");
    }
}
