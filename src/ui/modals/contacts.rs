//! Contacts Directory, Incoming Requests & Add Contact modal (Iced 0.14).
//!
//! Renders `ActiveModal::Contacts` matching 100% Web Chatwork Contacts management:
//! - Directory with accent-insensitive search & direct-chat launcher
//! - Pending incoming contact requests with Approve / Reject
//! - User search with optional greeting message & Send Request

use std::collections::HashSet;

use iced::widget::{
    button, column, container, image, row, rule, scrollable, space, text, text_input, tooltip, Row,
};
use iced::{Alignment, ContentFit, Element, Length, Padding};

use crate::domain::i18n::{self, Language, LanguageSetting, Strings};
use crate::domain::mention;
use crate::ui::icons;
use crate::ui::state::{
    ContactItem, ContactRequestItem, ContactsModalState, ContactsTab, NativeAppState, UiMessage,
};
use crate::ui::theme::{self, ChatworkPalette};

/// Render `ActiveModal::Contacts`.
pub fn view<'a>(
    state: &'a NativeAppState,
    modal: &'a ContactsModalState,
) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let lang = resolve_language(state);
    let s = i18n::strings(lang);

    let contact_count = state.contacts.len();
    let pending_count = state.incoming_requests.len();

    // Header
    let mut header_row = row![
        icons::icon(icons::contacts(), 18.0, p.accent_primary),
        text(s.contacts_title)
            .size(16)
            .font(theme::font_semibold())
            .color(p.text_primary),
        container(text(contact_count.to_string()).size(11).color(p.text_secondary))
            .padding([2, 7])
            .style(theme::muted_badge),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if pending_count > 0 {
        header_row = header_row.push(
            container(
                text(format!("+{pending_count}"))
                    .size(11)
                    .font(theme::font_bold()),
            )
            .padding([2, 7])
            .style(theme::mention_badge),
        );
    }

    header_row = header_row
        .push(space::horizontal())
        .push(
            tooltip(
                button(icons::icon(icons::refresh(), 15.0, p.text_secondary))
                    .padding(6)
                    .style(theme::ghost_button)
                    .on_press(UiMessage::RefreshAllData),
                container(text(s.refresh).size(11))
                    .padding([4, 8])
                    .style(theme::tooltip_box),
                tooltip::Position::Bottom,
            ),
        )
        .push(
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
        );

    let header = container(header_row)
        .width(Length::Fill)
        .padding([12, 18]);

    // Wrapping tabs bar
    let tabs = Row::with_children(vec![
        tab_pill(
            s.contacts_list,
            Some(contact_count),
            false,
            modal.active_tab == ContactsTab::Directory,
            ContactsTab::Directory,
        ),
        tab_pill(
            s.contact_requests,
            if pending_count > 0 {
                Some(pending_count)
            } else {
                None
            },
            pending_count > 0,
            modal.active_tab == ContactsTab::IncomingRequests,
            ContactsTab::IncomingRequests,
        ),
        tab_pill(
            add_contact_tab_label(lang),
            None,
            false,
            modal.active_tab == ContactsTab::AddContact,
            ContactsTab::AddContact,
        ),
    ])
    .spacing(6)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let mut top_area = column![tabs].spacing(10).width(Length::Fill);

    if let Some(err) = &modal.error {
        top_area = top_area.push(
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

    let (tab_body, footer_summary) = match modal.active_tab {
        ContactsTab::Directory => directory_tab(state, modal, &p, s, lang),
        ContactsTab::IncomingRequests => requests_tab(state, &p, s),
        ContactsTab::AddContact => add_contact_tab(state, modal, &p, s, lang),
    };

    let body = container(
        column![top_area, tab_body]
            .spacing(12)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .padding([14, 18])
    .width(Length::Fill)
    .height(Length::Fill);

    // Footer
    let footer = container(
        row![
            text(footer_summary).size(12).color(p.text_secondary),
            space::horizontal(),
            button(text(s.close).size(13))
                .padding([7, 16])
                .style(theme::secondary_button)
                .on_press(UiMessage::CloseModal),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10, 18]);

    let (card_w, card_h) = clamp_modal_bounds(state, 680.0, 610.0);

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

fn directory_tab<'a>(
    state: &'a NativeAppState,
    modal: &'a ContactsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    _lang: Language,
) -> (Element<'a, UiMessage>, String) {
    let search_row = row![
        icons::icon(icons::search(), 14.0, p.text_muted),
        text_input(s.contact_search_placeholder, &modal.search_query)
            .on_input(UiMessage::ContactsSearchChanged)
            .padding([6, 10])
            .size(13)
            .width(Length::Fill)
            .style(theme::search_input),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let q = normalize_search(&modal.search_query);
    let mut filtered: Vec<&ContactItem> = state
        .contacts
        .iter()
        .filter(|c| {
            if q.is_empty() {
                true
            } else {
                normalize_search(&c.name).contains(&q)
                    || normalize_search(&c.chatwork_id).contains(&q)
                    || normalize_search(&c.organization_name).contains(&q)
                    || normalize_search(&c.department).contains(&q)
            }
        })
        .collect();
    filtered.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    let count = filtered.len();
    let list_el: Element<'a, UiMessage> = if filtered.is_empty() {
        empty_state(icons::contacts(), s.no_contacts, p)
    } else {
        let mut col = column![].spacing(6).width(Length::Fill);
        for contact in filtered {
            col = col.push(contact_row_card(state, contact, p, s));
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

    let content = column![search_row, list_el]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();

    (content, format!("{count} / {} {}", state.contacts.len(), s.folder_items))
}

fn requests_tab<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    s: &'static Strings,
) -> (Element<'a, UiMessage>, String) {
    let count = state.incoming_requests.len();
    let content: Element<'a, UiMessage> = if state.incoming_requests.is_empty() {
        empty_state(icons::bell(), s.no_contact_requests, p)
    } else {
        let mut col = column![].spacing(8).width(Length::Fill);
        for req in &state.incoming_requests {
            col = col.push(incoming_request_card(state, req, p, s));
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

    (content, format!("{count} {}", s.contact_requests))
}

fn add_contact_tab<'a>(
    state: &'a NativeAppState,
    modal: &'a ContactsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> (Element<'a, UiMessage>, String) {
    let can_search = !modal.loading && !modal.user_search_query.trim().is_empty();
    let mut search_btn = button(
        row![
            icons::icon(icons::search(), 13.0, p.text_on_accent),
            text(s.search).size(12).font(theme::font_semibold()),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([7, 14])
    .style(theme::primary_button);
    if can_search {
        search_btn = search_btn.on_press(UiMessage::ContactsUserSearchSubmit);
    }

    let search_bar = row![
        text_input(s.contact_search_placeholder, &modal.user_search_query)
            .on_input(UiMessage::ContactsUserSearchQueryChanged)
            .on_submit(UiMessage::ContactsUserSearchSubmit)
            .padding([6, 10])
            .size(13)
            .width(Length::Fill)
            .style(theme::search_input),
        search_btn,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let greeting_field = column![
        text(request_message_label(lang))
            .size(11)
            .font(theme::font_semibold())
            .color(p.text_secondary),
        text_input(request_message_placeholder(lang), &modal.request_message)
            .on_input(UiMessage::ContactsRequestMessageChanged)
            .padding([6, 10])
            .size(12)
            .width(Length::Fill)
            .style(theme::form_input),
    ]
    .spacing(4)
    .width(Length::Fill);

    let known_ids: HashSet<u64> = state.contacts.iter().map(|c| c.account_id).collect();
    let my_id = state.my_account_id();

    let results_count = modal.user_search_results.len();
    let results_view: Element<'a, UiMessage> = if modal.loading {
        container(
            row![
                icons::icon(icons::refresh(), 16.0, p.text_muted),
                text(s.loading).size(13).color(p.text_secondary),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .center_x(Length::Fill)
        .padding(32)
        .into()
    } else if modal.user_search_results.is_empty() {
        empty_state(icons::search(), add_contact_hint(lang), p)
    } else {
        let mut col = column![].spacing(6).width(Length::Fill);
        for user in &modal.user_search_results {
            let is_contact = known_ids.contains(&user.account_id);
            let is_me = my_id != 0 && user.account_id == my_id;
            col = col.push(user_search_result_card(
                state,
                user,
                is_contact,
                is_me,
                p,
                s,
                lang,
            ));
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

    let content = column![search_bar, greeting_field, results_view]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();

    (content, format!("{results_count} {}", s.folder_items))
}

fn contact_row_card<'a>(
    state: &'a NativeAppState,
    contact: &'a ContactItem,
    p: &ChatworkPalette,
    s: &'static Strings,
) -> Element<'a, UiMessage> {
    let mut name_line = row![
        text(&contact.name)
            .size(13)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if !contact.chatwork_id.is_empty() {
        name_line = name_line.push(
            text(format!("@{}", contact.chatwork_id))
                .size(11)
                .color(p.text_muted),
        );
    }

    let org_line = format_org_dept(&contact.organization_name, &contact.department);
    let mut info_col = column![name_line].spacing(2).width(Length::Fill);
    if !org_line.is_empty() {
        info_col = info_col.push(
            text(org_line)
                .size(11)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        );
    }

    let chat_btn = button(
        row![
            icons::icon(icons::my_chat(), 13.0, p.accent_primary),
            text(s.open_direct_chat)
                .size(12)
                .font(theme::font_semibold())
                .color(p.accent_primary),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .style(theme::secondary_button)
    .on_press(UiMessage::OpenDirectChatWith(contact.account_id));

    let av_url = if !contact.avatar_url.is_empty() {
        contact.avatar_url.clone()
    } else {
        state.resolve_account_avatar_url(contact.account_id)
    };

    container(
        row![
            avatar_widget(state, contact.account_id, &contact.name, &av_url, 34.0),
            info_col,
            chat_btn,
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding([9, 12])
    .width(Length::Fill)
    .style(theme::card)
    .into()
}

fn incoming_request_card<'a>(
    state: &'a NativeAppState,
    req: &'a ContactRequestItem,
    p: &ChatworkPalette,
    s: &'static Strings,
) -> Element<'a, UiMessage> {
    let mut name_line = row![
        text(&req.name)
            .size(13)
            .font(theme::font_semibold())
            .color(p.text_primary),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if !req.chatwork_id.is_empty() {
        name_line = name_line.push(
            text(format!("@{}", req.chatwork_id))
                .size(11)
                .color(p.text_muted),
        );
    }

    let mut info_col = column![name_line].spacing(2).width(Length::Fill);
    if !req.organization_name.is_empty() {
        info_col = info_col.push(
            text(&req.organization_name)
                .size(11)
                .color(p.text_secondary),
        );
    }

    let actions = row![
        button(
            row![
                icons::icon(icons::check(), 13.0, p.text_on_accent),
                text(s.approve).size(12).font(theme::font_semibold()),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(theme::primary_button)
        .on_press(UiMessage::ContactsApproveRequest(req.request_id)),
        button(text(s.reject).size(12))
            .padding([6, 12])
            .style(theme::secondary_button)
            .on_press(UiMessage::ContactsRejectRequest(req.request_id)),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut card_col = column![
        row![
            avatar_widget(state, req.account_id, &req.name, &req.avatar_url, 36.0),
            info_col,
            actions,
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    ]
    .spacing(8)
    .width(Length::Fill);

    if !req.message.trim().is_empty() {
        card_col = card_col.push(
            container(
                text(req.message.trim())
                    .size(12)
                    .color(p.text_secondary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([7, 10])
            .width(Length::Fill)
            .style(theme::subtle_card),
        );
    }

    container(card_col)
        .padding([10, 12])
        .width(Length::Fill)
        .style(theme::card)
        .into()
}

fn user_search_result_card<'a>(
    state: &'a NativeAppState,
    user: &'a ContactItem,
    is_contact: bool,
    is_me: bool,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let mut name_line = row![
        text(&user.name)
            .size(13)
            .font(theme::font_semibold())
            .color(p.text_primary),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if !user.chatwork_id.is_empty() {
        name_line = name_line.push(
            text(format!("@{}", user.chatwork_id))
                .size(11)
                .color(p.text_muted),
        );
    }

    let org_line = format_org_dept(&user.organization_name, &user.department);
    let mut info_col = column![name_line].spacing(2).width(Length::Fill);
    if !org_line.is_empty() {
        info_col = info_col.push(text(org_line).size(11).color(p.text_secondary));
    }

    let action_el: Element<'a, UiMessage> = if is_me {
        container(text(you_badge(lang)).size(11).color(p.text_muted))
            .padding([4, 9])
            .style(theme::muted_badge)
            .into()
    } else if is_contact {
        button(
            row![
                icons::icon(icons::my_chat(), 13.0, p.accent_primary),
                text(s.open_direct_chat)
                    .size(12)
                    .font(theme::font_semibold())
                    .color(p.accent_primary),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([5, 11])
        .style(theme::secondary_button)
        .on_press(UiMessage::OpenDirectChatWith(user.account_id))
        .into()
    } else {
        button(
            row![
                icons::icon(icons::plus(), 13.0, p.text_on_accent),
                text(s.send_request).size(12).font(theme::font_semibold()),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(theme::primary_button)
        .on_press(UiMessage::ContactsSendRequest(user.account_id))
        .into()
    };

    let av_url = if !user.avatar_url.is_empty() {
        user.avatar_url.clone()
    } else {
        state.resolve_account_avatar_url(user.account_id)
    };

    container(
        row![
            avatar_widget(state, user.account_id, &user.name, &av_url, 34.0),
            info_col,
            action_el,
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding([9, 12])
    .width(Length::Fill)
    .style(theme::card)
    .into()
}

fn tab_pill<'a>(
    label: &'static str,
    count: Option<usize>,
    highlight_alert: bool,
    active: bool,
    tab: ContactsTab,
) -> Element<'a, UiMessage> {
    let mut content = row![text(label).size(12).font(if active {
        theme::font_semibold()
    } else {
        theme::active_ui_font()
    })]
    .spacing(6)
    .align_y(Alignment::Center);

    if let Some(n) = count {
        if highlight_alert && !active {
            content = content.push(
                container(text(n.to_string()).size(10).font(theme::font_bold()))
                    .padding([1, 5])
                    .style(theme::mention_badge),
            );
        } else {
            content = content.push(text(format!("({n})")).size(11));
        }
    }

    button(content)
        .padding([6, 12])
        .style(theme::filter_pill_button(active))
        .on_press(UiMessage::ContactsTabChanged(tab))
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

fn empty_state<'a>(
    icon_handle: iced::widget::svg::Handle,
    label: &'static str,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    container(
        column![
            icons::icon(icon_handle, 28.0, p.text_muted),
            text(label).size(13).color(p.text_muted),
        ]
        .spacing(8)
        .align_x(Alignment::Center),
    )
    .center_x(Length::Fill)
    .padding(40)
    .into()
}

fn resolve_language(state: &NativeAppState) -> Language {
    let setting = LanguageSetting::from_code(state.config.language.code());
    Language::resolve(setting, state.config.local_language.as_deref())
}

fn format_org_dept(org: &str, dept: &str) -> String {
    match (org.trim(), dept.trim()) {
        ("", "") => String::new(),
        (o, "") => o.to_string(),
        ("", d) => d.to_string(),
        (o, d) => format!("{o} · {d}"),
    }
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

fn add_contact_tab_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "+ Thêm liên lạc",
        Language::Ja => "+ コンタクト追加",
        Language::En => "+ Add Contact",
    }
}

fn request_message_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Lời nhắn kết bạn (tuỳ chọn)",
        Language::Ja => "リクエストメッセージ（任意）",
        Language::En => "Invitation message (optional)",
    }
}

fn request_message_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Xin chào, kết nối Chatwork với mình nhé!",
        Language::Ja => "よろしくお願いします。",
        Language::En => "Hi, let's connect on Chatwork!",
    }
}

fn add_contact_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Nhập tên, email hoặc Chatwork ID rồi nhấn Tìm kiếm.",
        Language::Ja => "名前・メール・Chatwork IDを入力して検索してください。",
        Language::En => "Enter a name, email, or Chatwork ID and press Search.",
    }
}

fn you_badge(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Bạn",
        Language::Ja => "自分",
        Language::En => "You",
    }
}
