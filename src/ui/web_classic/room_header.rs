//! Full-Span 49px Room Header Bar for Chatwork Web Classic (`#FFFFFF` Light / `#182D46` Dark).
//!
//! Spans across BOTH the Center Timeline and the Right Panel (exact `www.chatwork.com` layout):
//! - Left (`padding-left: 20px`): `32px` smooth circular room avatar + `16px` BOLD Room Title + Pin & Mute icons
//! - Right: up to 6 clickable `28px` circular member avatars + `+{rem}` `#436475` overflow pill +
//!   crisp `Invite` button (`26px`, `#F8FAFC`, `1px #899FB8`, `2px` radius) + vertical divider +
//!   Search / Files / Settings / Right-Panel Toggle icons (`#2A477F` Light / `#86A9BB` Dark, blue pill when right panel open)

use iced::widget::{button, column, container, row, rule, space, text, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow};

use crate::domain::i18n::{self, Language};
use crate::ui::icons;
use crate::ui::state::{NativeAppState, RoomItem, RoomType, UiMessage};
use crate::ui::theme;

use super::{
    render_avatar, resolve_language, resolve_room_avatar_url, resolve_room_display_name,
    styled_tooltip, truncate_for_px, web_text,
};

const MAX_VISIBLE_MEMBER_AVATARS: usize = 6;

#[derive(Debug, Clone, Copy)]
struct RoomHeaderWebPalette {
    bg: Color,
    bottom_border: Color,
    title: Color,
    icon_navy: Color,
    overflow_bg: Color,
    invite_bg: Color,
    invite_hover_bg: Color,
    invite_border: Color,
    invite_fg: Color,
    v_divider: Color,
    panel_open_bg: Color,
    panel_open_hover_bg: Color,
}

fn room_header_palette(is_dark: bool) -> RoomHeaderWebPalette {
    if is_dark {
        RoomHeaderWebPalette {
            bg: theme::hex(0x182D46),
            bottom_border: theme::hex(0x153458),
            title: theme::hex(0xDCE0E5),
            icon_navy: theme::hex(0x86A9BB),
            overflow_bg: theme::hex(0x436475),
            invite_bg: theme::hex(0x182D46),
            invite_hover_bg: theme::hex(0x1F3552),
            invite_border: theme::hex(0x36506E),
            invite_fg: theme::hex(0xDCE0E5),
            v_divider: theme::hex_alpha(0x5980AC, 0.5),
            panel_open_bg: theme::hex(0x2E5190),
            panel_open_hover_bg: theme::hex(0x3961A8),
        }
    } else {
        RoomHeaderWebPalette {
            bg: Color::WHITE,
            bottom_border: theme::hex(0xA9BACE),
            title: theme::hex(0x242424),
            icon_navy: theme::hex(0x2A477F),
            overflow_bg: theme::hex(0x436475),
            invite_bg: theme::hex(0xF8FAFC),
            invite_hover_bg: Color::WHITE,
            invite_border: theme::hex(0x899FB8),
            invite_fg: theme::hex(0x242424),
            v_divider: theme::hex_alpha(0x5980AC, 0.5),
            panel_open_bg: theme::hex(0x1A51B7),
            panel_open_hover_bg: theme::hex(0x255FD0),
        }
    }
}

fn invite_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Mời",
        Language::En => "Invite",
        Language::Ja => "招待",
    }
}

fn right_panel_toggle_tooltip(lang: Language, is_open: bool) -> &'static str {
    match (lang, is_open) {
        (Language::Vi, true) => "Ẩn bảng thông tin phòng",
        (Language::Vi, false) => "Hiện bảng thông tin phòng",
        (Language::En, true) => "Hide room info panel",
        (Language::En, false) => "Show room info panel",
        (Language::Ja, true) => "概要・タスクパネルを隠す",
        (Language::Ja, false) => "概要・タスクパネルを表示",
    }
}

/// Compute `(visible_count, overflow_remaining)` for the header member avatar strip.
fn member_avatar_strip_counts(loaded_members: usize, room_member_ids: usize) -> (usize, usize) {
    let total = loaded_members.max(room_member_ids);
    let visible = loaded_members.min(MAX_VISIBLE_MEMBER_AVATARS);
    let remaining = total.saturating_sub(visible);
    (visible, remaining)
}

fn render_right_panel_toggle<'a>(
    is_open: bool,
    lang: Language,
    rp: RoomHeaderWebPalette,
) -> Element<'a, UiMessage> {
    let icon_color = if is_open { Color::WHITE } else { rp.icon_navy };
    let btn = button(
        container(icons::icon(icons::info_panel(), 16.0, icon_color))
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(28.0))
            .center_x(Length::Fixed(34.0))
            .center_y(Length::Fixed(28.0)),
    )
    .padding(0)
    .style(move |_: &iced::Theme, status: button::Status| {
        if is_open {
            let bg = match status {
                button::Status::Hovered | button::Status::Pressed => rp.panel_open_hover_bg,
                _ => rp.panel_open_bg,
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: Color::WHITE,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 14.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        } else {
            let bg = match status {
                button::Status::Hovered | button::Status::Pressed => {
                    Some(Background::Color(rp.invite_hover_bg))
                }
                _ => None,
            };
            button::Style {
                background: bg,
                text_color: rp.icon_navy,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 4.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        }
    })
    .on_press(UiMessage::ToggleRightPanel);

    styled_tooltip(
        btn,
        right_panel_toggle_tooltip(lang, is_open),
        tooltip::Position::Bottom,
    )
}

fn render_icon_btn<'a>(
    icon_handle: iced::widget::svg::Handle,
    tint: Color,
    tip: &'a str,
    msg: UiMessage,
) -> Element<'a, UiMessage> {
    styled_tooltip(
        button(
            container(icons::icon(icon_handle, 16.0, tint))
                .width(Length::Fixed(32.0))
                .height(Length::Fixed(32.0))
                .center_x(Length::Fixed(32.0))
                .center_y(Length::Fixed(32.0)),
        )
        .padding(0)
        .style(theme::ghost_button)
        .on_press(msg),
        tip,
        tooltip::Position::Bottom,
    )
}

fn render_active_room_header<'a>(
    state: &'a NativeAppState,
    room: &'a RoomItem,
    lang: Language,
    s: &'static i18n::Strings,
    rp: RoomHeaderWebPalette,
) -> Element<'a, UiMessage> {
    let display_name = resolve_room_display_name(state, room, s);
    let avatar_url = resolve_room_avatar_url(state, room);

    let room_avatar: Element<'a, UiMessage> =
        if let Some(handle) = state.media_handle(avatar_url.as_ref()) {
            iced::widget::image(handle.clone())
                .width(Length::Fixed(32.0))
                .height(Length::Fixed(32.0))
                .content_fit(iced::ContentFit::Cover)
                .filter_method(iced::widget::image::FilterMethod::Linear)
                .into()
        } else if room.room_type == RoomType::My {
            container(icons::icon(icons::my_chat(), 17.0, Color::WHITE))
                .width(Length::Fixed(32.0))
                .height(Length::Fixed(32.0))
                .center_x(Length::Fixed(32.0))
                .center_y(Length::Fixed(32.0))
                .style(theme::avatar_circle(theme::hex(0x1A51B7)))
                .into()
        } else {
            render_avatar(state, "", &display_name, room.room_id, 32.0)
        };

    // Estimate available width for room title cleanly so right cluster never wraps/clips
    let zoom = (state.config.zoom_factor as f32).clamp(0.5, 2.0);
    let logical_w = (state.window_size.width / zoom).max(720.0);
    let sb_w = if state.web_sidebar_collapsed {
        0.0
    } else {
        state.effective_sidebar_width() + 4.0
    };
    let header_span_w = (logical_w - sb_w).max(380.0);
    let show_member_strip = header_span_w >= 680.0;
    let right_reserved = if show_member_strip { 440.0 } else { 240.0 };
    let title_avail = (header_span_w - right_reserved - 110.0).max(100.0);
    let (short_title, title_trunc) = truncate_for_px(&display_name, title_avail, 16.0);

    let title_text = text(short_title)
        .size(16)
        .font(theme::font_bold())
        .color(rp.title)
        .wrapping(text::Wrapping::None)
        .shaping(text::Shaping::Advanced);

    let title_el: Element<'a, UiMessage> = if title_trunc {
        styled_tooltip(title_text, display_name.clone(), tooltip::Position::Bottom)
    } else {
        title_text.into()
    };

    let pin_icon = if room.sticky {
        icons::pin_filled()
    } else {
        icons::pin()
    };
    let pin_color = if room.sticky {
        rp.icon_navy
    } else {
        Color {
            a: 0.55,
            ..rp.icon_navy
        }
    };
    let pin_btn = styled_tooltip(
        button(
            container(icons::icon(pin_icon, 16.0, pin_color))
                .width(Length::Fixed(26.0))
                .height(Length::Fixed(26.0))
                .center_x(Length::Fixed(26.0))
                .center_y(Length::Fixed(26.0)),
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
        tooltip::Position::Bottom,
    );

    let mute_btn = render_icon_btn(
        if room.is_muted {
            icons::bell_off()
        } else {
            icons::bell()
        },
        rp.icon_navy,
        if room.is_muted { s.unmute_room } else { s.mute_room },
        UiMessage::ToggleRoomMute(room.room_id),
    );

    let left_cluster = row![
        room_avatar,
        container(title_el).width(Length::Shrink).clip(true),
        pin_btn,
        mute_btn,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // Right cluster: up to 6 member avatars + `+{rem}` pill + `Invite` + divider + Search/Files/Settings/RightPanel
    let mut right_cluster = row![].spacing(6).align_y(Alignment::Center);

    if show_member_strip {
        let members = state.members_for_room(room.room_id);
        let (visible_count, remaining) =
            member_avatar_strip_counts(members.len(), room.member_ids.len());

        if visible_count > 0 || remaining > 0 {
            let mut avatars_row = row![].spacing(3).align_y(Alignment::Center);
            for member in members.iter().take(visible_count) {
                let m_name = if member.name.trim().is_empty() {
                    state.resolve_account_name(member.account_id)
                } else {
                    member.name.trim().to_string()
                };
                let m_url = if member.avatar_url.trim().is_empty() {
                    state.resolve_account_avatar_url(member.account_id)
                } else {
                    member.avatar_url.clone()
                };
                let avatar_btn = styled_tooltip(
                    button(render_avatar(state, &m_url, &m_name, member.account_id, 28.0))
                        .padding(0)
                        .style(theme::ghost_button)
                        .on_press(UiMessage::OpenMemberActionModal {
                            account_id: member.account_id,
                            room_id: Some(room.room_id),
                        }),
                    m_name,
                    tooltip::Position::Bottom,
                );
                avatars_row = avatars_row.push(avatar_btn);
            }

            if remaining > 0 {
                let overflow_label = format!("+{remaining}");
                let overflow_btn = styled_tooltip(
                    button(
                        container(
                            text(overflow_label)
                                .size(11)
                                .font(theme::font_bold())
                                .color(Color::WHITE)
                                .wrapping(text::Wrapping::None),
                        )
                        .width(Length::Fixed(28.0))
                        .height(Length::Fixed(28.0))
                        .center_x(Length::Fixed(28.0))
                        .center_y(Length::Fixed(28.0))
                        .style(move |_: &iced::Theme| container::Style {
                            background: Some(Background::Color(rp.overflow_bg)),
                            text_color: Some(Color::WHITE),
                            border: Border {
                                color: Color::TRANSPARENT,
                                width: 0.0,
                                radius: 999.0.into(),
                            },
                            snap: true,
                            ..Default::default()
                        }),
                    )
                    .padding(0)
                    .style(theme::ghost_button)
                    .on_press(UiMessage::OpenRoomSettingsModal(room.room_id)),
                    s.room_members,
                    tooltip::Position::Bottom,
                );
                avatars_row = avatars_row.push(overflow_btn);
            }

            right_cluster = right_cluster.push(avatars_row);
        }
    }

    if room.room_type == RoomType::Group {
        let invite_btn = button(
            web_text(invite_label(lang))
                .size(13)
                .color(rp.invite_fg)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        )
        .height(Length::Fixed(26.0))
        .padding([3, 10])
        .style(move |_: &iced::Theme, status: button::Status| {
            let bg = match status {
                button::Status::Hovered | button::Status::Pressed => rp.invite_hover_bg,
                _ => rp.invite_bg,
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: rp.invite_fg,
                border: Border {
                    color: rp.invite_border,
                    width: 1.0,
                    radius: 2.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        })
        .on_press(UiMessage::OpenRoomSettingsModal(room.room_id));

        right_cluster = right_cluster.push(invite_btn);
    }

    let v_divider = container(space().width(1).height(22))
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(22.0))
        .style(move |_: &iced::Theme| container::Style {
            background: Some(Background::Color(rp.v_divider)),
            snap: true,
            ..Default::default()
        });

    right_cluster = right_cluster
        .push(container(v_divider).padding([0, 4]))
        .push(render_icon_btn(
            icons::search(),
            rp.icon_navy,
            s.global_search_placeholder.trim_end_matches(&['.', '…'][..]),
            UiMessage::OpenGlobalSearch,
        ))
        .push(render_icon_btn(
            icons::folder(),
            rp.icon_navy,
            s.room_files,
            UiMessage::OpenFileManager(room.room_id),
        ))
        .push(render_icon_btn(
            icons::settings(),
            rp.icon_navy,
            s.room_settings_title,
            UiMessage::OpenRoomSettingsModal(room.room_id),
        ))
        .push(render_right_panel_toggle(
            state.config.show_right_panel,
            lang,
            rp,
        ));

    row![left_cluster, space::horizontal(), right_cluster]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fixed(48.0))
        .into()
}

/// Renders the FULL-SPAN `49px` Room Header spanning BOTH Center Timeline and Right Panel.
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let rp = room_header_palette(state.is_dark());
    let lang = resolve_language(state);
    let s = i18n::strings(lang);

    let bar_inner: Element<'a, UiMessage> = if let Some(room) = state.active_room() {
        render_active_room_header(state, room, lang, s, rp)
    } else {
        row![
            space::horizontal(),
            render_right_panel_toggle(state.config.show_right_panel, lang, rp),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fixed(48.0))
        .into()
    };

    let content_bar = container(bar_inner)
        .padding(Padding {
            top: 0.0,
            right: 12.0,
            bottom: 0.0,
            left: 20.0,
        })
        .width(Length::Fill)
        .height(Length::Fixed(48.0))
        .style(move |_: &iced::Theme| container::Style {
            background: Some(Background::Color(rp.bg)),
            text_color: Some(rp.title),
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        });

    let bottom_rule = rule::horizontal(1).style(move |_: &iced::Theme| rule::Style {
        color: rp.bottom_border,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    });

    column![content_bar, bottom_rule]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fixed(49.0))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_strip_caps_at_six_avatars_and_computes_exact_overflow() {
        assert_eq!(member_avatar_strip_counts(94, 94), (6, 88));
        assert_eq!(member_avatar_strip_counts(6, 6), (6, 0));
        assert_eq!(member_avatar_strip_counts(4, 4), (4, 0));
        assert_eq!(member_avatar_strip_counts(0, 12), (0, 12));
        assert_eq!(member_avatar_strip_counts(0, 0), (0, 0));
    }

    #[test]
    fn room_header_palettes_and_labels_match_maruni_spec() {
        let light = room_header_palette(false);
        let dark = room_header_palette(true);

        assert_eq!(light.bg, Color::WHITE);
        assert_eq!(light.bottom_border, theme::hex(0xA9BACE));
        assert_eq!(light.icon_navy, theme::hex(0x2A477F));
        assert_eq!(light.overflow_bg, theme::hex(0x436475));
        assert_eq!(light.invite_border, theme::hex(0x899FB8));

        assert_eq!(dark.bg, theme::hex(0x182D46));
        assert_eq!(dark.bottom_border, theme::hex(0x153458));
        assert_eq!(dark.icon_navy, theme::hex(0x86A9BB));

        for lang in [Language::Vi, Language::En, Language::Ja] {
            assert!(!invite_label(lang).is_empty());
            assert!(!right_panel_toggle_tooltip(lang, true).is_empty());
            assert!(!right_panel_toggle_tooltip(lang, false).is_empty());
        }
    }
}
