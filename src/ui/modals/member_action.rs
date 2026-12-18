//! Member Action & Profile Dialog (`ActiveModal::MemberAction`) — opened when
//! clicking any member avatar, name, `@To` mention chip, or room member row.
//!
//! Offers two clear primary actions (**Open Direct Chat / My Chat** and **Go to Profile**),
//! secondary quick actions (**Mention `@To`**, **Open on Chatwork Web ↗**), and an
//! expandable full-profile details panel hydrated from Chatwork's account profile API.

use iced::widget::{button, column, container, image, row, rule, scrollable, space, text, Row};
use iced::{Alignment, ContentFit, Element, Length, Padding};

use crate::api::models::chatwork_profile_url;
use crate::domain::i18n::Language;
use crate::ui::icons;
use crate::ui::modals::{
    modal_card, modal_card_compact, resolve_language, resolve_strings,
};
use crate::ui::state::{MemberActionModalState, NativeAppState, UiMessage};
use crate::ui::theme::{self, ChatworkPalette};

/// Render `ActiveModal::MemberAction`.
pub fn view<'a>(
    state: &'a NativeAppState,
    modal: &'a MemberActionModalState,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let s = resolve_strings(state);
    let lang = resolve_language(state);
    let is_self = modal.account_id != 0 && modal.account_id == state.my_account_id();

    let display_name = if !modal.name.trim().is_empty() {
        modal.name.trim().to_string()
    } else {
        state.resolve_account_name(modal.account_id)
    };

    let clean_cwid = format_chatwork_id_handle(&modal.chatwork_id);
    let has_web_profile = chatwork_profile_url(&modal.chatwork_id).is_some();

    let modal_title = modal_header_title(lang, modal.show_full_profile);
    let title_row = row![
        icons::icon(icons::user(), 18.0, palette.accent_primary),
        text(modal_title)
            .size(16)
            .font(theme::font_semibold())
            .color(palette.text_primary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // Crisp 56x56 circular avatar (pre-masked smooth analytical 72x72 circle in media_cache)
    let resolved_avatar_url = if !modal.avatar_url.trim().is_empty() {
        modal.avatar_url.clone()
    } else {
        state.resolve_account_avatar_url(modal.account_id)
    };

    let avatar_el: Element<'a, UiMessage> = if let Some(handle) =
        state.media_handle(&resolved_avatar_url)
    {
        image(handle.clone())
            .width(Length::Fixed(56.0))
            .height(Length::Fixed(56.0))
            .content_fit(ContentFit::Cover)
            .filter_method(image::FilterMethod::Linear)
            .into()
    } else {
        let bg = theme::avatar_color(modal.account_id);
        container(
            text(theme::initials(&display_name))
                .size(22)
                .font(theme::font_bold())
                .color(theme::contrast_text_for(bg)),
        )
        .width(Length::Fixed(56.0))
        .height(Length::Fixed(56.0))
        .center_x(Length::Fixed(56.0))
        .center_y(Length::Fixed(56.0))
        .style(theme::avatar_circle(bg))
        .into()
    };

    // Identity summary next to avatar
    let mut name_row = row![
        text(display_name.clone())
            .size(16)
            .font(theme::font_bold())
            .color(palette.text_primary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if is_self {
        let self_badge = match lang {
            Language::Vi => "Bạn",
            Language::Ja => "自分",
            Language::En => "You",
        };
        name_row = name_row.push(
            container(
                text(self_badge)
                    .size(11)
                    .font(theme::font_semibold())
                    .color(palette.accent_primary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([2, 7])
            .style(theme::reply_pill),
        );
    }

    if let Some(role) = modal.role {
        name_row = name_row.push(
            container(
                text(role.label())
                    .size(11)
                    .font(theme::font_semibold())
                    .color(palette.text_secondary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([2, 7])
            .style(theme::muted_badge),
        );
    }

    let mut identity_col = column![name_row.wrap().vertical_spacing(4)]
        .spacing(4)
        .width(Length::Fill);

    if let Some(handle_str) = &clean_cwid {
        identity_col = identity_col.push(
            container(
                text(handle_str.clone())
                    .size(12)
                    .font(theme::font_mono())
                    .color(palette.accent_primary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([2, 7])
            .style(theme::reply_pill),
        );
    }

    let org_dept = join_org_dept(&modal.organization_name, &modal.department);
    if !org_dept.is_empty() {
        identity_col = identity_col.push(
            text(org_dept)
                .size(12)
                .color(palette.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        );
    }

    if !modal.show_full_profile && !modal.title.trim().is_empty() {
        identity_col = identity_col.push(
            text(modal.title.trim().to_string())
                .size(12)
                .color(palette.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        );
    }

    let identity_card = container(
        row![avatar_el, identity_col]
            .spacing(14)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    )
    .padding([12, 14])
    .width(Length::Fill)
    .style(theme::subtle_card);

    // Primary Actions Row: Open Direct Chat (or My Chat) + Go to Profile / Hide Profile
    let chat_btn_label = primary_chat_button_label(lang, is_self);
    let profile_btn_label = primary_profile_button_label(lang, modal.show_full_profile);

    let open_chat_btn = button(
        row![
            icons::icon(icons::my_chat(), 15.0, palette.text_on_accent),
            text(chat_btn_label)
                .size(13)
                .font(theme::font_semibold())
                .color(palette.text_on_accent)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .width(Length::FillPortion(1))
    .padding([9, 12])
    .style(theme::primary_button)
    .on_press(UiMessage::OpenDirectChatFromMember(modal.account_id));

    let toggle_profile_btn = button(
        row![
            icons::icon(icons::user(), 15.0, palette.text_primary),
            text(profile_btn_label)
                .size(13)
                .font(theme::font_semibold())
                .color(palette.text_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .width(Length::FillPortion(1))
    .padding([9, 12])
    .style(theme::secondary_button)
    .on_press(UiMessage::MemberActionToggleFullProfile(
        !modal.show_full_profile,
    ));

    let primary_actions = row![open_chat_btn, toggle_profile_btn]
        .spacing(8)
        .width(Length::Fill)
        .align_y(Alignment::Center);

    // Secondary Quick Actions Row: Mention (@To) + Open on Chatwork Web
    let can_mention = modal.account_id != 0
        && state
            .active_room()
            .is_some_and(|r| !r.is_readonly());

    let mut secondary_items: Vec<Element<'a, UiMessage>> = Vec::new();
    if can_mention {
        let mention_label = match lang {
            Language::Vi => "Nhắc tên (@To)",
            Language::Ja => "メンション (@To)",
            Language::En => "Mention (@To)",
        };
        secondary_items.push(
            button(
                row![
                    icons::icon(icons::at_sign(), 13.0, palette.accent_primary),
                    text(mention_label)
                        .size(12)
                        .font(theme::font_semibold())
                        .color(palette.text_primary)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([6, 10])
            .style(theme::secondary_button)
            .on_press(UiMessage::MentionMemberFromModal {
                account_id: modal.account_id,
                name: display_name,
            })
            .into(),
        );
    }

    if has_web_profile {
        let web_label = match lang {
            Language::Vi => "Mở trên Chatwork Web ↗",
            Language::Ja => "Webで開く ↗",
            Language::En => "Open on Web ↗",
        };
        secondary_items.push(
            button(
                row![
                    icons::icon(icons::external_link(), 13.0, palette.accent_primary),
                    text(web_label)
                        .size(12)
                        .font(theme::font_semibold())
                        .color(palette.accent_primary)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([6, 10])
            .style(theme::secondary_button)
            .on_press(UiMessage::OpenMemberWebProfile(modal.chatwork_id.clone()))
            .into(),
        );
    }

    let mut content_col = column![identity_card, primary_actions]
        .spacing(12)
        .width(Length::Fill);

    if !secondary_items.is_empty() {
        content_col = content_col.push(
            Row::with_children(secondary_items)
                .spacing(8)
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(6),
        );
    }

    // Expandable Full Profile Details Panel
    if modal.show_full_profile {
        content_col = content_col.push(render_full_profile_panel(
            state,
            modal,
            palette,
            lang,
            clean_cwid.as_deref(),
            has_web_profile,
        ));
    }

    let footer = row![
        space::horizontal(),
        button(
            text(s.close)
                .size(13)
                .shaping(text::Shaping::Advanced),
        )
        .padding([7, 16])
        .style(theme::secondary_button)
        .on_press(UiMessage::CloseModal),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if modal.show_full_profile {
        let scroll_body = scrollable(
            container(content_col)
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

        modal_card(
            state,
            palette,
            title_row.into(),
            scroll_body.into(),
            Some(footer.into()),
            480.0,
            550.0,
        )
    } else {
        modal_card_compact(
            state,
            palette,
            title_row.into(),
            content_col.into(),
            Some(footer.into()),
            460.0,
            350.0,
        )
    }
}

fn render_full_profile_panel<'a>(
    state: &'a NativeAppState,
    modal: &'a MemberActionModalState,
    palette: &ChatworkPalette,
    lang: Language,
    clean_cwid: Option<&str>,
    has_web_profile: bool,
) -> Element<'a, UiMessage> {
    let section_heading = match lang {
        Language::Vi => "Chi tiết hồ sơ",
        Language::Ja => "プロフィール詳細",
        Language::En => "Profile Details",
    };

    let mut panel = column![
        row![
            icons::icon(icons::info_box(), 14.0, palette.accent_primary),
            text(section_heading)
                .size(13)
                .font(theme::font_semibold())
                .color(palette.text_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        rule::horizontal(1).style(theme::subtle_rule),
    ]
    .spacing(8)
    .width(Length::Fill);

    if modal.loading_profile {
        let loading_label = match lang {
            Language::Vi => "Đang tải thông tin hồ sơ…",
            Language::Ja => "プロフィール情報を読み込み中…",
            Language::En => "Loading profile details…",
        };
        panel = panel.push(
            row![
                icons::icon_rotated(
                    icons::refresh(),
                    14.0,
                    palette.accent_primary,
                    state.animation_spin_radians(),
                ),
                text(loading_label)
                    .size(12)
                    .color(palette.text_secondary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        );
    }

    if let Some(err) = &modal.error {
        panel = panel.push(
            container(
                row![
                    icons::icon(icons::alert(), 14.0, palette.danger),
                    text(err.clone())
                        .size(12)
                        .color(palette.danger)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .padding([7, 10])
            .width(Length::Fill)
            .style(theme::danger_banner),
        );
    }

    let mut rows: Vec<Element<'a, UiMessage>> = Vec::new();

    if let Some(handle_str) = clean_cwid {
        let label = "Chatwork ID";
        let value_el: Element<'a, UiMessage> = if has_web_profile {
            button(
                row![
                    text(handle_str.to_string())
                        .size(13)
                        .font(theme::font_mono())
                        .color(palette.accent_primary)
                        .shaping(text::Shaping::Advanced),
                    icons::icon(icons::external_link(), 12.0, palette.accent_primary),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([2, 4])
            .style(theme::ghost_button)
            .on_press(UiMessage::OpenMemberWebProfile(modal.chatwork_id.clone()))
            .into()
        } else {
            text(handle_str.to_string())
                .size(13)
                .font(theme::font_mono())
                .color(palette.text_primary)
                .shaping(text::Shaping::Advanced)
                .into()
        };
        rows.push(profile_kv_row(label, value_el, palette));
    }

    if !modal.organization_name.trim().is_empty() {
        let label = match lang {
            Language::Vi => "Tổ chức",
            Language::Ja => "組織名",
            Language::En => "Organization",
        };
        rows.push(profile_text_row(label, modal.organization_name.trim(), palette));
    }

    if !modal.department.trim().is_empty() {
        let label = match lang {
            Language::Vi => "Phòng ban",
            Language::Ja => "所属",
            Language::En => "Department",
        };
        rows.push(profile_text_row(label, modal.department.trim(), palette));
    }

    if !modal.title.trim().is_empty() {
        let label = match lang {
            Language::Vi => "Chức danh",
            Language::Ja => "役職",
            Language::En => "Job Title",
        };
        rows.push(profile_text_row(label, modal.title.trim(), palette));
    }

    if !modal.mail.trim().is_empty() {
        let mail_val = modal.mail.trim().to_string();
        let mail_el: Element<'a, UiMessage> = row![
            container(
                text(mail_val.clone())
                    .size(13)
                    .color(palette.text_primary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            )
            .width(Length::Fill),
            button(icons::icon(icons::copy(), 12.0, palette.text_secondary))
                .padding([3, 5])
                .style(theme::ghost_button)
                .on_press(UiMessage::CopyPlainText(mail_val)),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into();
        let label = match lang {
            Language::Vi => "Email",
            Language::Ja => "メール",
            Language::En => "Email",
        };
        rows.push(profile_kv_row(label, mail_el, palette));
    }

    if !modal.url.trim().is_empty() {
        let url_val = modal.url.trim().to_string();
        let is_http = url_val.starts_with("https://") || url_val.starts_with("http://");
        let url_el: Element<'a, UiMessage> = if is_http {
            button(
                text(url_val.clone())
                    .size(13)
                    .color(palette.accent_primary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([2, 0])
            .style(theme::link_button)
            .on_press(UiMessage::OpenExternalUrl(url_val))
            .into()
        } else {
            text(url_val)
                .size(13)
                .color(palette.text_primary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced)
                .into()
        };
        let label = match lang {
            Language::Vi => "Website",
            Language::Ja => "URL",
            Language::En => "Website",
        };
        rows.push(profile_kv_row(label, url_el, palette));
    }

    if !modal.introduction.trim().is_empty() {
        let label = match lang {
            Language::Vi => "Giới thiệu",
            Language::Ja => "自己紹介",
            Language::En => "Bio",
        };
        rows.push(profile_text_row(label, modal.introduction.trim(), palette));
    }

    if rows.is_empty() && !modal.loading_profile {
        let empty_msg = match lang {
            Language::Vi => "Thành viên này chưa cập nhật thêm thông tin hồ sơ.",
            Language::Ja => "このメンバーは追加のプロフィール情報を設定していません。",
            Language::En => "This member has not added additional profile details yet.",
        };
        panel = panel.push(
            text(empty_msg)
                .size(12)
                .color(palette.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        );
    } else {
        let total = rows.len();
        for (idx, r) in rows.into_iter().enumerate() {
            panel = panel.push(r);
            if idx + 1 < total {
                panel = panel.push(rule::horizontal(1).style(theme::subtle_rule));
            }
        }
    }

    container(panel)
        .padding([12, 14])
        .width(Length::Fill)
        .style(theme::card)
        .into()
}

fn profile_text_row<'a>(
    label: &'static str,
    value: &str,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let val_el: Element<'a, UiMessage> = text(value.to_string())
        .size(13)
        .color(palette.text_primary)
        .wrapping(text::Wrapping::WordOrGlyph)
        .shaping(text::Shaping::Advanced)
        .into();
    profile_kv_row(label, val_el, palette)
}

fn profile_kv_row<'a>(
    label: &'static str,
    value_el: Element<'a, UiMessage>,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    row![
        container(
            text(label)
                .size(12)
                .font(theme::font_semibold())
                .color(palette.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fixed(108.0)),
        container(value_el).width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Start)
    .width(Length::Fill)
    .into()
}

fn join_org_dept(org: &str, dept: &str) -> String {
    match (org.trim(), dept.trim()) {
        ("", "") => String::new(),
        (o, "") => o.to_string(),
        ("", d) => d.to_string(),
        (o, d) => format!("{o} · {d}"),
    }
}

fn format_chatwork_id_handle(raw: &str) -> Option<String> {
    let clean = raw.trim().trim_start_matches('@').trim();
    if clean.is_empty() {
        None
    } else {
        Some(format!("@{clean}"))
    }
}

fn modal_header_title(lang: Language, expanded: bool) -> &'static str {
    if expanded {
        match lang {
            Language::Vi => "Hồ sơ thành viên",
            Language::Ja => "メンバープロフィール",
            Language::En => "Member Profile",
        }
    } else {
        match lang {
            Language::Vi => "Thông tin thành viên",
            Language::Ja => "メンバー操作",
            Language::En => "Member Actions",
        }
    }
}

fn primary_chat_button_label(lang: Language, is_self: bool) -> &'static str {
    if is_self {
        match lang {
            Language::Vi => "Mở My Chat",
            Language::Ja => "マイチャットを開く",
            Language::En => "Open My Chat",
        }
    } else {
        match lang {
            Language::Vi => "Mở đoạn chat",
            Language::Ja => "ダイレクトチャットを開く",
            Language::En => "Open Direct Chat",
        }
    }
}

fn primary_profile_button_label(lang: Language, expanded: bool) -> &'static str {
    if expanded {
        match lang {
            Language::Vi => "Ẩn Profile",
            Language::Ja => "プロフィールを閉じる",
            Language::En => "Hide Profile",
        }
    } else {
        match lang {
            Language::Vi => "Đi tới Profile",
            Language::Ja => "プロフィールを見る",
            Language::En => "Go to Profile",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_action_helpers_format_handles_org_and_localized_labels() {
        assert_eq!(format_chatwork_id_handle(""), None);
        assert_eq!(format_chatwork_id_handle("  @  "), None);
        assert_eq!(
            format_chatwork_id_handle("@alice_thk"),
            Some("@alice_thk".to_string())
        );
        assert_eq!(
            format_chatwork_id_handle("bob-dev"),
            Some("@bob-dev".to_string())
        );

        assert_eq!(join_org_dept("", ""), "");
        assert_eq!(join_org_dept("THK", ""), "THK");
        assert_eq!(join_org_dept("", "Engineering"), "Engineering");
        assert_eq!(join_org_dept("THK", "Engineering"), "THK · Engineering");

        for lang in [Language::Vi, Language::En, Language::Ja] {
            assert!(!modal_header_title(lang, false).is_empty());
            assert!(!modal_header_title(lang, true).is_empty());
            assert_ne!(
                primary_chat_button_label(lang, false),
                primary_chat_button_label(lang, true)
            );
            assert_ne!(
                primary_profile_button_label(lang, false),
                primary_profile_button_label(lang, true)
            );
        }
    }
}
