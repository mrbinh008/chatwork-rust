//! Native Login & Session Recovery View (Light & Dark mode).
//!
//! Launches the ephemeral `--auth-login` WebView subprocess (supporting Chatwork
//! Email/Password, Google SSO, SAML, and 2FA) which exits immediately after
//! handing over encrypted cookies & access token.

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{button, column, container, row, rule, space, text, tooltip};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{APP_NAME, APP_VERSION, CHATWORK_URL, KDDI_URL};
use crate::domain::i18n::{self, Language, LanguageSetting};
use crate::ui::icons;
use crate::ui::state::{AuthState, NativeAppState, UiMessage};
use crate::ui::theme;

fn resolve_strings(state: &NativeAppState) -> &'static i18n::Strings {
    let setting = LanguageSetting::from_code(state.config.language.code());
    let lang = Language::resolve(setting, state.config.local_language.as_deref());
    i18n::strings(lang)
}

/// Renders the full-window Login / Session Checking / Re-login screen.
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let s = resolve_strings(state);
    let icon_variant = state.config.icon_variant();

    // Top utility bar with quick Light/Dark toggle
    let theme_icon = if state.is_dark() {
        icons::sun()
    } else {
        icons::moon()
    };
    let top_bar = row![
        space::horizontal(),
        tooltip(
            button(icons::icon(theme_icon, 16.0, p.text_secondary))
                .padding([6, 8])
                .style(theme::ghost_button)
                .on_press(UiMessage::QuickToggleTheme),
            container(text(s.toggle_theme).size(12))
                .padding([4, 8])
                .style(theme::tooltip_box),
            tooltip::Position::Bottom,
        ),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    // Brand header
    let brand_header = column![
        icons::brand_icon(icon_variant.as_str(), 60.0),
        row![
            text(APP_NAME)
                .size(24)
                .font(theme::font_bold())
                .color(p.text_primary),
            container(
                text(format!("v{APP_VERSION}"))
                    .size(11)
                    .font(theme::font_semibold())
                    .color(p.text_secondary)
            )
            .padding([2, 7])
            .style(theme::muted_badge),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(s.login_subtitle)
            .size(13)
            .color(p.text_secondary)
            .align_x(Horizontal::Center),
    ]
    .spacing(10)
    .align_x(Alignment::Center)
    .width(Length::Fill);

    // Host selector (Chatwork / KDDI)
    let is_kddi = state.host_url.trim_end_matches('/').eq_ignore_ascii_case(KDDI_URL);
    let is_cw = !is_kddi;
    let is_busy = matches!(
        state.auth,
        AuthState::CheckingSession | AuthState::LoggingIn { .. }
    );

    let cw_host_btn = {
        let b = button(
            column![
                text(s.login_host_chatwork)
                    .size(12)
                    .font(theme::font_semibold()),
                text("www.chatwork.com").size(10),
            ]
            .spacing(2)
            .align_x(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(theme::filter_pill_button(is_cw));
        if is_busy {
            b
        } else {
            b.on_press(UiMessage::SelectAuthHost(CHATWORK_URL.to_string()))
        }
    };

    let kddi_host_btn = {
        let b = button(
            column![
                text(s.login_host_kddi)
                    .size(12)
                    .font(theme::font_semibold()),
                text("kcw.kddi.ne.jp").size(10),
            ]
            .spacing(2)
            .align_x(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(theme::filter_pill_button(is_kddi));
        if is_busy {
            b
        } else {
            b.on_press(UiMessage::SelectAuthHost(KDDI_URL.to_string()))
        }
    };

    let host_section = column![
        text(s.login_host_label)
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_secondary),
        row![cw_host_btn, kddi_host_btn].spacing(8).width(Length::Fill),
    ]
    .spacing(6)
    .width(Length::Fill);

    // Auth state status / error banner & primary CTA
    let mut auth_body = column![].spacing(12).width(Length::Fill);

    match &state.auth {
        AuthState::CheckingSession => {
            auth_body = auth_body.push(
                container(
                    row![
                        icons::icon(icons::refresh(), 16.0, p.accent_primary),
                        text(s.connecting).size(13).color(p.text_primary),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([12, 14])
                .width(Length::Fill)
                .style(theme::subtle_card),
            );
        }
        AuthState::LoggingIn { host } => {
            auth_body = auth_body.push(
                container(
                    column![
                        row![
                            icons::icon(icons::refresh(), 16.0, p.accent_primary),
                            text(s.login_in_progress)
                                .size(13)
                                .font(theme::font_semibold())
                                .color(p.text_primary),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                        text(host.as_str()).size(12).color(p.text_secondary),
                    ]
                    .spacing(6),
                )
                .padding([12, 14])
                .width(Length::Fill)
                .style(theme::translation_box),
            );
        }
        AuthState::SessionExpired { message } => {
            auth_body = auth_body.push(
                container(
                    row![
                        icons::icon(icons::alert(), 16.0, p.danger),
                        column![
                            text(s.login_session_expired)
                                .size(13)
                                .font(theme::font_semibold())
                                .color(p.danger),
                            if !message.is_empty() {
                                Element::from(text(message.as_str()).size(12).color(p.text_secondary))
                            } else {
                                Element::from(space().height(0))
                            }
                        ]
                        .spacing(3),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Start),
                )
                .padding([10, 12])
                .width(Length::Fill)
                .style(theme::danger_banner),
            );

            auth_body = auth_body.push(
                button(
                    container(
                        row![
                            icons::icon(icons::external_link(), 16.0, p.text_on_accent),
                            text(s.login_relogin)
                                .size(14)
                                .font(theme::font_semibold()),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .center_x(Length::Fill),
                )
                .padding([11, 16])
                .width(Length::Fill)
                .style(theme::primary_button)
                .on_press(UiMessage::StartLogin),
            );
        }
        AuthState::LoggedOut { error } => {
            if let Some(err) = error.as_deref().filter(|e| !e.trim().is_empty()) {
                auth_body = auth_body.push(
                    container(
                        row![
                            icons::icon(icons::alert(), 16.0, p.danger),
                            text(err).size(12).color(p.danger),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Start),
                    )
                    .padding([10, 12])
                    .width(Length::Fill)
                    .style(theme::danger_banner),
                );
            }

            auth_body = auth_body.push(
                button(
                    container(
                        row![
                            icons::icon(icons::lock(), 15.0, p.text_on_accent),
                            text(s.login_button)
                                .size(14)
                                .font(theme::font_semibold()),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .center_x(Length::Fill),
                )
                .padding([11, 16])
                .width(Length::Fill)
                .style(theme::primary_button)
                .on_press(UiMessage::StartLogin),
            );
        }
        AuthState::Authenticated => {
            auth_body = auth_body.push(
                container(
                    row![
                        icons::icon(icons::check(), 16.0, p.success),
                        text(s.loading).size(13).color(p.text_primary),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([12, 14])
                .width(Length::Fill)
                .style(theme::subtle_card),
            );
        }
    }

    // Optional Offline / Cached Preview action when cached local data exists
    if state.has_cached_preview && !is_busy {
        auth_body = auth_body.push(
            button(
                container(
                    row![
                        icons::icon(icons::folder(), 14.0, p.text_secondary),
                        text(format!("{} (Cache)", s.offline))
                            .size(12)
                            .color(p.text_primary),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .center_x(Length::Fill),
            )
            .padding([8, 12])
            .width(Length::Fill)
            .style(theme::secondary_button)
            .on_press(UiMessage::OpenOfflinePreview),
        );
    }

    // Security & Native Architecture footnote
    let footnote = column![
        rule::horizontal(1).style(theme::subtle_rule),
        row![
            icons::icon(icons::lock(), 12.0, p.text_muted),
            text("Native Rust UI · Zero idle WebView · Encrypted OS Vault")
                .size(11)
                .color(p.text_muted),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(10)
    .align_x(Alignment::Center)
    .width(Length::Fill);

    let login_card = container(
        column![brand_header, host_section, auth_body, footnote]
            .spacing(20)
            .align_x(Alignment::Center)
            .width(Length::Fill),
    )
    .padding(Padding::from([28, 30]))
    .width(Length::Fixed(430.0))
    .style(theme::modal_card);

    let centered_card = container(login_card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center);

    container(
        column![top_bar, centered_card]
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::sidebar_panel)
    .into()
}
