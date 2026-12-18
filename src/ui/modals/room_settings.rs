//! Create New Group Chat & Edit Room Settings modal (Iced 0.14).
//!
//! Renders `ActiveModal::RoomSettings` with 100% Web Chatwork & THK Toolkit parity:
//! - Room name & description editor with THK formatting toolbar (Info/Title/Code/HR/Preview)
//! - Members picker with search, add/remove checkboxes, and Admin/Member/Read-only role pickers
//! - Invite link toggle, approval option & copy button
//! - Leave / Delete room danger zone with explicit confirmation step

use std::collections::HashSet;

use iced::widget::{
    button, checkbox, column, container, image, pick_list, row, rule, scrollable, space, text,
    text_editor, text_input, toggler, tooltip, Row,
};
use iced::{Alignment, ContentFit, Element, Length, Padding};

use crate::config::ToolbarButtonKind;
use crate::domain::i18n::{self, Language, LanguageSetting, Strings};
use crate::domain::mention;
use crate::ui::icons;
use crate::ui::state::{
    NativeAppState, PreviewTarget, RoomRole, RoomSettingsModalState, RoomSettingsMode,
    RoomSettingsTab, UiMessage,
};
use crate::ui::theme::{self, ChatworkPalette};

/// Render `ActiveModal::RoomSettings`.
pub fn view<'a>(
    state: &'a NativeAppState,
    modal: &'a RoomSettingsModalState,
) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let lang = resolve_language(state);
    let s = i18n::strings(lang);

    let is_edit = matches!(modal.mode, RoomSettingsMode::EditRoom(_));
    let title = if is_edit {
        s.room_settings_title
    } else {
        s.create_group_title
    };

    // Header
    let header = container(
        row![
            icons::icon(icons::group(), 18.0, p.accent_primary),
            text(title)
                .size(16)
                .font(theme::font_semibold())
                .color(p.text_primary),
            space::horizontal(),
            tooltip(
                button(icons::icon(icons::close(), 16.0, p.text_secondary))
                    .padding(6)
                    .style(theme::ghost_button)
                    .on_press(UiMessage::CloseModal),
                container(text(s.close).size(11))
                    .padding([4, 8])
                    .style(theme::tooltip_box),
                tooltip::Position::Bottom,
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([12, 18]);

    // Wrapping tabs bar
    let mut tab_items: Vec<Element<'a, UiMessage>> = vec![
        tab_pill(
            s.settings_general,
            None,
            modal.active_tab == RoomSettingsTab::General,
            RoomSettingsTab::General,
        ),
        tab_pill(
            s.room_members,
            Some(modal.member_roles.len()),
            modal.active_tab == RoomSettingsTab::Members,
            RoomSettingsTab::Members,
        ),
    ];

    if is_edit {
        tab_items.push(tab_pill(
            s.invite_link,
            None,
            modal.active_tab == RoomSettingsTab::InviteLink,
            RoomSettingsTab::InviteLink,
        ));
        tab_items.push(tab_pill(
            danger_tab_label(lang),
            None,
            modal.active_tab == RoomSettingsTab::DangerZone,
            RoomSettingsTab::DangerZone,
        ));
    }

    let tabs = Row::with_children(tab_items)
        .spacing(6)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(6);

    let mut top_col = column![tabs].spacing(10).width(Length::Fill);

    if let Some(err) = &modal.error {
        top_col = top_col.push(
            container(
                row![
                    icons::icon(icons::alert(), 15.0, p.danger),
                    text(err).size(12).color(p.danger),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([8, 12])
            .width(Length::Fill)
            .style(theme::danger_banner),
        );
    }

    let tab_body: Element<'a, UiMessage> = match modal.active_tab {
        RoomSettingsTab::General => general_tab(state, modal, &p, s, lang),
        RoomSettingsTab::Members => members_tab(state, modal, &p, s, lang),
        RoomSettingsTab::InviteLink => invite_link_tab(modal, &p, s, lang),
        RoomSettingsTab::DangerZone => danger_zone_tab(state, modal, &p, s, lang),
    };

    let body = container(
        column![top_col, tab_body]
            .spacing(12)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .padding([14, 18])
    .width(Length::Fill)
    .height(Length::Fill);

    // Footer
    let can_save = !modal.saving && !modal.name.trim().is_empty();
    let save_label = if modal.saving {
        s.loading
    } else if is_edit {
        s.save
    } else {
        s.new_group_chat
    };

    let mut save_btn = button(
        row![
            icons::icon(icons::check(), 14.0, p.text_on_accent),
            text(save_label).size(13).font(theme::font_semibold()),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 16])
    .style(theme::primary_button);

    if can_save {
        save_btn = save_btn.on_press(UiMessage::RoomSettingsSave);
    }

    let mut footer_row = row![
        text(format!("{} {}", modal.member_roles.len(), s.room_members))
            .size(12)
            .color(p.text_secondary),
        space::horizontal(),
        button(text(s.cancel).size(13))
            .padding([7, 14])
            .style(theme::secondary_button)
            .on_press(UiMessage::CloseModal),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if modal.active_tab != RoomSettingsTab::DangerZone {
        footer_row = footer_row.push(save_btn);
    }

    let footer = container(footer_row)
        .width(Length::Fill)
        .padding([10, 18]);

    let (card_w, card_h) = clamp_modal_bounds(state, 700.0, 630.0);

    container(
        column![
            header,
            rule::horizontal(1).style(theme::subtle_rule),
            body,
            rule::horizontal(1).style(theme::subtle_rule),
            footer,
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fixed(card_w))
    .height(Length::Fixed(card_h))
    .clip(true)
    .style(theme::modal_card)
    .into()
}

fn general_tab<'a>(
    state: &'a NativeAppState,
    modal: &'a RoomSettingsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let existing_room = match modal.mode {
        RoomSettingsMode::EditRoom(rid) => state.rooms.iter().find(|r| r.room_id == rid),
        RoomSettingsMode::CreateGroup => None,
    };

    let room_avatar = if let Some(room) = existing_room {
        avatar_widget(state, room.room_id, &modal.name, &room.icon_url, 44.0)
    } else {
        container(icons::icon(
            icons::group(),
            22.0,
            theme::contrast_text_for(p.accent_primary),
        ))
        .width(Length::Fixed(44.0))
        .height(Length::Fixed(44.0))
        .center_x(Length::Fixed(44.0))
        .center_y(Length::Fixed(44.0))
        .style(theme::avatar_circle(p.accent_primary))
        .into()
    };

    let name_field = row![
        room_avatar,
        column![
            text(s.room_name)
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_secondary),
            text_input(room_name_placeholder(lang), &modal.name)
                .on_input(UiMessage::RoomSettingsNameChanged)
                .padding([7, 10])
                .size(13)
                .width(Length::Fill)
                .style(theme::form_input),
        ]
        .spacing(5)
        .width(Length::Fill),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    // THK Description Formatting Toolbar (1:1 parity with .thk-description-toolbar)
    let fmt_left = Row::with_children(vec![
        desc_tool_btn(
            icons::info_box(),
            s.tool_info,
            p,
            UiMessage::RoomSettingsDescFormat(ToolbarButtonKind::Info),
        ),
        desc_tool_btn(
            icons::title_tag(),
            s.tool_info_title,
            p,
            UiMessage::RoomSettingsDescFormat(ToolbarButtonKind::Title),
        ),
        desc_tool_btn(
            icons::code(),
            s.tool_code,
            p,
            UiMessage::RoomSettingsDescFormat(ToolbarButtonKind::Code),
        ),
        desc_tool_btn(
            icons::hr_line(),
            s.tool_hr,
            p,
            UiMessage::RoomSettingsDescFormat(ToolbarButtonKind::Hr),
        ),
    ])
    .spacing(4)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(4);

    let fmt_toolbar = container(
        row![
            container(fmt_left).width(Length::Fill),
            button(
                row![
                    icons::icon(icons::preview(), 14.0, p.accent_primary),
                    text(s.tool_preview)
                        .size(11)
                        .font(theme::font_semibold())
                        .color(p.accent_primary),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([4, 9])
            .style(theme::toolbar_button(false))
            .on_press(UiMessage::OpenMessagePreview(
                PreviewTarget::RoomSettingsDescription,
            )),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding([5, 8])
    .width(Length::Fill)
    .style(theme::subtle_card);

    let desc_section = column![
        text(s.room_description)
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_secondary),
        fmt_toolbar,
        text_editor(&modal.description_editor)
            .placeholder(s.no_description)
            .on_action(UiMessage::RoomSettingsDescAction)
            .height(Length::Fixed(190.0))
            .padding(10)
            .size(13)
            .style(theme::description_editor),
    ]
    .spacing(6)
    .width(Length::Fill);

    let mut content = column![].spacing(14).width(Length::Fill).padding(Padding {
        top: 2.0,
        right: 8.0,
        bottom: 4.0,
        left: 0.0,
    });

    if let Some(room) = existing_room {
        let rid = room.room_id;
        let is_pinned = room.sticky;
        let is_muted = room.is_muted;

        let pin_btn: Element<'a, UiMessage> = button(
            row![
                icons::icon(
                    if is_pinned {
                        icons::pin_filled()
                    } else {
                        icons::pin()
                    },
                    14.0,
                    if is_pinned {
                        p.accent_primary
                    } else {
                        p.text_secondary
                    },
                ),
                text(pin_action_label(lang, is_pinned))
                    .size(12)
                    .font(theme::font_semibold())
                    .color(if is_pinned {
                        p.accent_primary
                    } else {
                        p.text_primary
                    })
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(move |t: &iced::Theme, status: button::Status| {
            if is_pinned {
                theme::toolbar_button(true)(t, status)
            } else {
                theme::secondary_button(t, status)
            }
        })
        .on_press(UiMessage::ToggleRoomPin(rid))
        .into();

        let mute_btn: Element<'a, UiMessage> = button(
            row![
                icons::icon(
                    if is_muted {
                        icons::bell_off()
                    } else {
                        icons::bell()
                    },
                    14.0,
                    if is_muted {
                        p.accent_primary
                    } else {
                        p.text_secondary
                    },
                ),
                text(mute_action_label(s, is_muted))
                    .size(12)
                    .font(theme::font_semibold())
                    .color(if is_muted {
                        p.accent_primary
                    } else {
                        p.text_primary
                    })
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(move |t: &iced::Theme, status: button::Status| {
            if is_muted {
                theme::toolbar_button(true)(t, status)
            } else {
                theme::secondary_button(t, status)
            }
        })
        .on_press(UiMessage::ToggleRoomMute(rid))
        .into();

        let quick_actions = container(
            Row::with_children(vec![pin_btn, mute_btn])
                .spacing(8)
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(6),
        )
        .padding([9, 12])
        .width(Length::Fill)
        .style(theme::subtle_card);

        content = content.push(quick_actions);
    }

    content = content.push(name_field).push(desc_section);

    scrollable(content)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn members_tab<'a>(
    state: &'a NativeAppState,
    modal: &'a RoomSettingsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let mut admin_count = 0usize;
    let mut member_count = 0usize;
    let mut readonly_count = 0usize;
    for role in modal.member_roles.values() {
        match role {
            RoomRole::Admin => admin_count += 1,
            RoomRole::Member => member_count += 1,
            RoomRole::Readonly => readonly_count += 1,
        }
    }

    let role_summary = Row::with_children(vec![
        role_stat_badge(s.role_admin, admin_count, p),
        role_stat_badge(s.role_member, member_count, p),
        role_stat_badge(s.role_readonly, readonly_count, p),
    ])
    .spacing(8)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let search_bar = row![
        icons::icon(icons::search(), 14.0, p.text_muted),
        text_input(s.contact_search_placeholder, &modal.member_search)
            .on_input(UiMessage::RoomSettingsMemberSearchChanged)
            .padding([6, 10])
            .size(13)
            .width(Length::Fill)
            .style(theme::search_input),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let candidates = collect_member_candidates(state, modal);
    let q = normalize_search(&modal.member_search);
    let my_id = state.my_account_id();

    let filtered: Vec<MemberCandidate> = candidates
        .into_iter()
        .filter(|c| {
            if q.is_empty() {
                true
            } else {
                normalize_search(&c.name).contains(&q)
                    || normalize_search(&c.chatwork_id).contains(&q)
                    || normalize_search(&c.org).contains(&q)
            }
        })
        .collect();

    let list_el: Element<'a, UiMessage> = if filtered.is_empty() {
        container(
            column![
                icons::icon(icons::contacts(), 26.0, p.text_muted),
                text(s.no_contacts).size(13).color(p.text_muted),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .center_x(Length::Fill)
        .padding(32)
        .into()
    } else {
        let mut col = column![].spacing(5).width(Length::Fill);
        for cand in filtered {
            let aid = cand.account_id;
            let role_opt = modal.member_roles.get(&aid).copied();
            let is_selected = role_opt.is_some();
            let is_me = my_id != 0 && aid == my_id;

            let mut name_row = row![
                text(cand.name.clone())
                    .size(13)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center);

            if is_me {
                name_row = name_row.push(
                    container(text(you_label(lang)).size(10).color(p.accent_primary))
                        .padding([1, 6])
                        .style(theme::muted_badge),
                );
            }

            if !cand.chatwork_id.is_empty() {
                name_row = name_row.push(
                    text(format!("@{}", cand.chatwork_id))
                        .size(11)
                        .color(p.text_muted),
                );
            }

            let mut info_col = column![name_row].spacing(2).width(Length::Fill);
            if !cand.org.is_empty() {
                info_col = info_col.push(
                    text(cand.org)
                        .size(11)
                        .color(p.text_secondary)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                );
            }

            let av_url = if !cand.avatar_url.is_empty() {
                cand.avatar_url.clone()
            } else {
                state.resolve_account_avatar_url(aid)
            };

            let mut row_items = row![
                checkbox(is_selected)
                    .on_toggle(move |_| UiMessage::RoomSettingsToggleMember(aid))
                    .size(16)
                    .style(theme::chatwork_checkbox),
                avatar_widget(state, aid, &cand.name, &av_url, 30.0),
                info_col,
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .width(Length::Fill);

            if let Some(current_role) = role_opt {
                row_items = row_items.push(
                    pick_list(RoomRole::ALL, Some(current_role), move |r| {
                        UiMessage::RoomSettingsSetMemberRole(aid, r)
                    })
                    .padding([5, 9])
                    .text_size(12)
                    .width(Length::Fixed(122.0))
                    .style(theme::chatwork_pick_list)
                    .menu_style(theme::chatwork_menu),
                );
            }

            col = col.push(
                container(row_items)
                    .padding([7, 10])
                    .width(Length::Fill)
                    .style(if is_selected {
                        theme::card
                    } else {
                        theme::subtle_card
                    }),
            );
        }

        scrollable(
            container(col)
                .width(Length::Fill)
                .padding(Padding {
                    top: 2.0,
                    right: 8.0,
                    bottom: 4.0,
                    left: 0.0,
                }),
        )
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    column![role_summary, search_bar, list_el]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn invite_link_tab<'a>(
    modal: &'a RoomSettingsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let enable_row = row![
        column![
            text(s.enable_invite_link)
                .size(13)
                .font(theme::font_semibold())
                .color(p.text_primary),
            text(invite_link_hint(lang))
                .size(12)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4)
        .width(Length::Fill),
        toggler(modal.invite_enabled)
            .on_toggle(UiMessage::RoomSettingsToggleInviteEnabled)
            .size(18.0),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut content = column![
        container(enable_row)
            .padding([14, 16])
            .width(Length::Fill)
            .style(theme::card),
    ]
    .spacing(12)
    .width(Length::Fill);

    if modal.invite_enabled {
        let approval_check = checkbox(modal.invite_need_acceptance)
            .label(invite_approval_label(lang))
            .on_toggle(UiMessage::RoomSettingsToggleInviteNeedAcceptance)
            .size(16)
            .text_size(13)
            .style(theme::chatwork_checkbox);

        let url_display = if modal.invite_url.trim().is_empty() {
            invite_pending_url(lang)
        } else {
            modal.invite_url.as_str()
        };

        let mut copy_btn = button(
            row![
                icons::icon(icons::copy(), 14.0, p.text_on_accent),
                text(s.copy_invite_link).size(12).font(theme::font_semibold()),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 14])
        .style(theme::primary_button);

        if !modal.invite_url.trim().is_empty() {
            copy_btn = copy_btn.on_press(UiMessage::RoomSettingsCopyInviteLink);
        }

        content = content.push(
            container(
                column![
                    text(s.invite_link)
                        .size(12)
                        .font(theme::font_semibold())
                        .color(p.text_secondary),
                    row![
                        container(
                            text(url_display)
                                .size(12)
                                .font(theme::font_mono())
                                .color(p.text_primary)
                                .wrapping(text::Wrapping::WordOrGlyph)
                        )
                        .padding([8, 10])
                        .width(Length::Fill)
                        .style(theme::subtle_card),
                        copy_btn,
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                    approval_check,
                ]
                .spacing(10)
                .width(Length::Fill),
            )
            .padding(14)
            .width(Length::Fill)
            .style(theme::card),
        );
    }

    scrollable(content)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn danger_zone_tab<'a>(
    state: &'a NativeAppState,
    modal: &'a RoomSettingsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let my_id = state.my_account_id();
    let is_admin = match modal.mode {
        RoomSettingsMode::EditRoom(rid) => state
            .rooms
            .iter()
            .find(|r| r.room_id == rid)
            .map(|r| r.role == RoomRole::Admin)
            .unwrap_or_else(|| modal.member_roles.get(&my_id) == Some(&RoomRole::Admin)),
        RoomSettingsMode::CreateGroup => false,
    };

    let action_title = if is_admin {
        s.delete_room
    } else {
        s.leave_room
    };
    let confirm_text = if is_admin {
        s.delete_room_confirm
    } else {
        s.leave_room_confirm
    };

    let mut card_col = column![
        row![
            icons::icon(icons::alert(), 18.0, p.danger),
            text(action_title)
                .size(14)
                .font(theme::font_semibold())
                .color(p.danger),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(danger_zone_desc(lang, is_admin))
            .size(12)
            .color(p.text_secondary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(10)
    .width(Length::Fill);

    if modal.confirm_leave_or_delete {
        card_col = card_col.push(
            container(
                column![
                    text(confirm_text)
                        .size(13)
                        .font(theme::font_semibold())
                        .color(p.danger),
                    row![
                        button(
                            row![
                                icons::icon(
                                    icons::trash(),
                                    14.0,
                                    theme::contrast_text_for(p.danger),
                                ),
                                text(s.confirm).size(12).font(theme::font_semibold()),
                            ]
                            .spacing(6)
                            .align_y(Alignment::Center),
                        )
                        .padding([7, 14])
                        .style(theme::danger_button)
                        .on_press(UiMessage::RoomSettingsConfirmLeaveOrDelete),
                        button(text(s.cancel).size(12))
                            .padding([7, 14])
                            .style(theme::secondary_button)
                            .on_press(UiMessage::RoomSettingsTabChanged(RoomSettingsTab::General)),
                    ]
                    .spacing(8),
                ]
                .spacing(10),
            )
            .padding(12)
            .width(Length::Fill)
            .style(theme::danger_banner),
        );
    } else {
        card_col = card_col.push(
            button(
                row![
                    icons::icon(
                        icons::trash(),
                        14.0,
                        theme::contrast_text_for(p.danger),
                    ),
                    text(action_title).size(12).font(theme::font_semibold()),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([8, 16])
            .style(theme::danger_button)
            .on_press(UiMessage::RoomSettingsRequestLeaveOrDelete),
        );
    }

    container(card_col)
        .padding(16)
        .width(Length::Fill)
        .style(theme::card)
        .into()
}

// =============================================================================
// Internal Helpers
// =============================================================================

struct MemberCandidate {
    account_id: u64,
    name: String,
    chatwork_id: String,
    org: String,
    avatar_url: String,
}

fn collect_member_candidates(
    state: &NativeAppState,
    modal: &RoomSettingsModalState,
) -> Vec<MemberCandidate> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    if let RoomSettingsMode::EditRoom(rid) = modal.mode {
        for m in state.members_for_room(rid) {
            if seen.insert(m.account_id) {
                out.push(MemberCandidate {
                    account_id: m.account_id,
                    name: if m.name.is_empty() {
                        state.resolve_account_name(m.account_id)
                    } else {
                        m.name.clone()
                    },
                    chatwork_id: m.chatwork_id.clone(),
                    org: m.organization_name.clone(),
                    avatar_url: m.avatar_url.clone(),
                });
            }
        }
    }

    if let Some(me) = &state.my_profile {
        if seen.insert(me.account_id) {
            out.push(MemberCandidate {
                account_id: me.account_id,
                name: me.name.clone(),
                chatwork_id: me.chatwork_id.clone(),
                org: me.organization_name.clone(),
                avatar_url: me.avatar_url.clone(),
            });
        }
    }

    for c in &state.contacts {
        if seen.insert(c.account_id) {
            out.push(MemberCandidate {
                account_id: c.account_id,
                name: c.name.clone(),
                chatwork_id: c.chatwork_id.clone(),
                org: c.organization_name.clone(),
                avatar_url: c.avatar_url.clone(),
            });
        }
    }

    // Also include any account_id present in modal.member_roles not yet listed
    for &aid in modal.member_roles.keys() {
        if seen.insert(aid) {
            out.push(MemberCandidate {
                account_id: aid,
                name: state.resolve_account_name(aid),
                chatwork_id: String::new(),
                org: String::new(),
                avatar_url: String::new(),
            });
        }
    }

    // Selected members first, then alphabetical
    out.sort_by(|a, b| {
        let a_sel = modal.member_roles.contains_key(&a.account_id);
        let b_sel = modal.member_roles.contains_key(&b.account_id);
        b_sel
            .cmp(&a_sel)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    out
}

fn desc_tool_btn<'a>(
    handle: iced::widget::svg::Handle,
    label: &'static str,
    p: &ChatworkPalette,
    msg: UiMessage,
) -> Element<'a, UiMessage> {
    tooltip(
        button(
            row![
                icons::icon(handle, 14.0, p.text_secondary),
                text(label).size(11).color(p.text_secondary),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([4, 8])
        .style(theme::toolbar_button(false))
        .on_press(msg),
        container(text(label).size(11))
            .padding([4, 8])
            .style(theme::tooltip_box),
        tooltip::Position::Top,
    )
    .into()
}

fn tab_pill<'a>(
    label: &'static str,
    count: Option<usize>,
    active: bool,
    tab: RoomSettingsTab,
) -> Element<'a, UiMessage> {
    let text_label = match count {
        Some(n) => format!("{label} ({n})"),
        None => label.to_string(),
    };
    button(text(text_label).size(12).font(if active {
        theme::font_semibold()
    } else {
        theme::active_ui_font()
    }))
    .padding([6, 12])
    .style(theme::filter_pill_button(active))
    .on_press(UiMessage::RoomSettingsTabChanged(tab))
    .into()
}

fn role_stat_badge<'a>(
    label: &'static str,
    count: usize,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    container(
        text(format!("{label}: {count}"))
            .size(11)
            .color(p.text_secondary),
    )
    .padding([3, 8])
    .style(theme::muted_badge)
    .into()
}

fn avatar_widget<'a>(
    state: &'a NativeAppState,
    id: u64,
    name: &str,
    avatar_url: &str,
    size: f32,
) -> Element<'a, UiMessage> {
    if let Some(handle) = state.avatar_handle(avatar_url) {
        image(handle.clone())
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .content_fit(ContentFit::Cover)
            .filter_method(image::FilterMethod::Linear)
            .into()
    } else {
        let bg = theme::avatar_color(id);
        container(
            text(theme::initials(name))
                .size((size * 0.4).max(10.0))
                .font(theme::font_bold())
                .color(theme::contrast_text_for(bg)),
        )
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .style(theme::avatar_circle(bg))
        .into()
    }
}

fn resolve_language(state: &NativeAppState) -> Language {
    let setting = LanguageSetting::from_code(state.config.language.code());
    Language::resolve(setting, state.config.local_language.as_deref())
}

fn clamp_modal_bounds(state: &NativeAppState, target_w: f32, target_h: f32) -> (f32, f32) {
    let zoom = (state.config.zoom_factor as f32).clamp(0.5, 1.5);
    let avail_w = (state.window_size.width / zoom - 48.0).max(320.0);
    let avail_h = (state.window_size.height / zoom - 48.0).max(260.0);
    (target_w.min(avail_w), target_h.min(avail_h))
}

fn normalize_search(s: &str) -> String {
    mention::normalize_search(s).trim().to_string()
}

fn room_name_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Nhập tên nhóm chat…",
        Language::Ja => "グループチャット名を入力…",
        Language::En => "Enter group chat name…",
    }
}

fn pin_action_label(lang: Language, is_pinned: bool) -> &'static str {
    match (lang, is_pinned) {
        (Language::Vi, false) => "Ghim đoạn chat",
        (Language::Vi, true) => "Bỏ ghim đoạn chat",
        (Language::Ja, false) => "ピン留め",
        (Language::Ja, true) => "ピン留め解除",
        (Language::En, false) => "Pin chat",
        (Language::En, true) => "Unpin chat",
    }
}

fn mute_action_label(s: &'static Strings, is_muted: bool) -> &'static str {
    if is_muted {
        s.unmute_room
    } else {
        s.mute_room
    }
}

fn danger_tab_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Rời / Xóa nhóm",
        Language::Ja => "退席 / 削除",
        Language::En => "Leave / Delete",
    }
}

fn you_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Bạn",
        Language::Ja => "自分",
        Language::En => "You",
    }
}

fn invite_link_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Cho phép người dùng tham gia nhóm thông qua đường dẫn mời.",
        Language::Ja => "招待リンクを使って他のユーザーがこのグループに参加できるようにします。",
        Language::En => "Allow people to join this group chat using an invitation URL.",
    }
}

fn invite_approval_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Yêu cầu Quản trị viên phê duyệt trước khi tham gia",
        Language::Ja => "参加前に管理者の承認を必要とする",
        Language::En => "Require administrator approval before joining",
    }
}

fn invite_pending_url(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "(Lưu thay đổi để tạo liên kết mời)",
        Language::Ja => "（変更を保存すると招待リンクが生成されます）",
        Language::En => "(Save changes to generate the invitation link)",
    }
}

fn danger_zone_desc(lang: Language, is_admin: bool) -> &'static str {
    match (lang, is_admin) {
        (Language::Vi, true) => {
            "Xóa nhóm sẽ xóa vĩnh viễn toàn bộ tin nhắn, tệp tin và task của nhóm này đối với mọi thành viên."
        }
        (Language::Vi, false) => {
            "Bạn sẽ rời khỏi nhóm chat này và không còn nhận được tin nhắn mới từ nhóm."
        }
        (Language::Ja, true) => {
            "グループを削除すると、全メンバーのメッセージ・ファイル・タスクが完全に削除されます。"
        }
        (Language::Ja, false) => {
            "このグループチャットから退席し、新しいメッセージを受信しなくなります。"
        }
        (Language::En, true) => {
            "Deleting this group permanently removes all messages, files, and tasks for every member."
        }
        (Language::En, false) => {
            "You will leave this group chat and stop receiving messages from it."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_action_labels_reflect_live_pin_and_mute_state() {
        assert_eq!(pin_action_label(Language::Vi, false), "Ghim đoạn chat");
        assert_eq!(pin_action_label(Language::Vi, true), "Bỏ ghim đoạn chat");
        assert_eq!(pin_action_label(Language::En, false), "Pin chat");
        assert_eq!(pin_action_label(Language::En, true), "Unpin chat");
        assert_eq!(pin_action_label(Language::Ja, false), "ピン留め");
        assert_eq!(pin_action_label(Language::Ja, true), "ピン留め解除");

        let vi = i18n::strings(Language::Vi);
        assert_eq!(mute_action_label(vi, false), "Tắt thông báo");
        assert_eq!(mute_action_label(vi, true), "Bật thông báo");
    }
}
