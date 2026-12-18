//! OTA Updater modal (Iced 0.14).
//!
//! 100% parity with `src/update-ui.js` & `src/updater.rs`:
//! - `checking` / `idle`: checking GitHub Releases status indicator
//! - `available`: latest version, scrollable release notes, GitHub link, Download button
//! - `downloading`: % progress bar + background work hint
//! - `ready`: verified package notice, save-work warning, "Cập nhật và khởi động lại"
//! - `installing`: restarting & applying indicator
//! - `current`: up-to-date confirmation + Check again button
//! - `error`: error details banner + Retry button

use iced::widget::{button, column, container, progress_bar, row, rule, scrollable, space, text, tooltip};
use iced::{Alignment, Element, Length, Padding};

use crate::domain::i18n::{self, Language, LanguageSetting};
use crate::ui::icons;
use crate::ui::state::{NativeAppState, UiMessage, UpdateModalState};
use crate::ui::theme::{self, ChatworkPalette};

/// Render `ActiveModal::Update`.
pub fn view<'a>(
    state: &'a NativeAppState,
    modal: &'a UpdateModalState,
) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let lang = resolve_language(state);
    let s = i18n::strings(lang);
    let status = &state.updater_status;

    let effective_phase = if status.phase == "idle" && modal.checking_requested {
        "checking"
    } else {
        status.phase
    };

    let (card_w, card_h) = clamp_modal_bounds(state, 560.0, 580.0);
    let body_max_h = (card_h - 112.0).max(160.0);
    let notes_max_h = (body_max_h * 0.46).clamp(110.0, 220.0);

    // Header
    let header = container(
        row![
            icons::brand_icon(state.config.icon_variant().as_str(), 22.0),
            text(s.update_title)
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

    // Centered status + version hero card
    let (status_icon, status_color, status_text) = match effective_phase {
        "checking" | "idle" => (icons::refresh(), p.accent_primary, s.update_checking),
        "available" => (icons::download(), p.accent_primary, s.update_available),
        "downloading" => (icons::download(), p.accent_primary, s.update_downloading),
        "ready" => (icons::check(), p.success, s.update_ready),
        "installing" => (icons::refresh(), p.accent_primary, s.update_installing),
        "current" => (icons::check(), p.success, s.update_up_to_date),
        "error" => (icons::alert(), p.danger, s.update_error),
        _ => (icons::refresh(), p.text_secondary, s.update_checking),
    };

    let mut version_pills = row![
        container(
            row![
                text(format!("{}:", s.update_current_version))
                    .size(11)
                    .color(p.text_secondary),
                text(format!("v{}", status.current_version))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([3, 9])
        .style(theme::muted_badge),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if let Some(latest) = &status.version {
        version_pills = version_pills.push(
            container(
                row![
                    text(format!("{}:", s.update_latest_version))
                        .size(11)
                        .color(p.text_secondary),
                    text(format!("v{latest}"))
                        .size(11.5)
                        .font(theme::font_bold())
                        .color(p.accent_primary),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([3, 9])
            .style(theme::card),
        );
    }

    let status_card = container(
        column![
            icons::icon(status_icon, 26.0, status_color),
            text(status_text)
                .size(14.5)
                .font(theme::font_semibold())
                .color(status_color)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
            version_pills,
        ]
        .spacing(8)
        .align_x(Alignment::Center)
        .width(Length::Fill),
    )
    .padding([16, 16])
    .width(Length::Fill)
    .style(theme::subtle_card);

    let mut body_col = column![status_card]
        .spacing(12)
        .width(Length::Fill);

    // Phase-specific details
    if effective_phase == "error" && !status.message.trim().is_empty() {
        body_col = body_col.push(
            container(
                text(status.message.trim())
                    .size(12)
                    .color(p.danger)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([10, 12])
            .width(Length::Fill)
            .style(theme::danger_banner),
        );
    }

    if effective_phase == "downloading" {
        let pct = status.progress.min(100);
        body_col = body_col.push(
            container(
                column![
                    row![
                        text(s.update_downloading)
                            .size(12)
                            .font(theme::font_semibold())
                            .color(p.text_primary),
                        space::horizontal(),
                        text(format!("{pct}%"))
                            .size(12)
                            .font(theme::font_bold())
                            .color(p.accent_primary),
                    ]
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                    progress_bar(0.0..=100.0, pct as f32)
                        .girth(10)
                        .length(Length::Fill)
                        .style(theme::chatwork_progress_bar),
                    text(s.update_bg_hint)
                        .size(11.5)
                        .color(p.text_secondary)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(8)
                .width(Length::Fill),
            )
            .padding([12, 14])
            .width(Length::Fill)
            .style(theme::card),
        );
    }

    if effective_phase == "installing" {
        body_col = body_col.push(
            progress_bar(0.0..=100.0, 100.0)
                .girth(10)
                .length(Length::Fill)
                .style(theme::chatwork_progress_bar),
        );
    }

    // Release notes (available / downloading / ready)
    if !status.notes.trim().is_empty()
        && matches!(effective_phase, "available" | "downloading" | "ready")
    {
        body_col = body_col.push(
            column![
                text(s.update_release_notes)
                    .size(12)
                    .font(theme::font_semibold())
                    .color(p.text_secondary),
                container(
                    scrollable(
                        container(
                            text(status.notes.trim())
                                .size(12)
                                .color(p.text_primary)
                                .wrapping(text::Wrapping::WordOrGlyph)
                                .shaping(text::Shaping::Advanced)
                        )
                        .width(Length::Fill)
                        .padding(Padding {
                            top: 2.0,
                            right: 8.0,
                            bottom: 2.0,
                            left: 0.0,
                        }),
                    )
                    .direction(theme::thin_scrollbar())
                    .style(theme::thin_scrollable)
                    .width(Length::Fill)
                    .height(Length::Shrink),
                )
                .max_height(notes_max_h)
                .padding([10, 12])
                .width(Length::Fill)
                .style(theme::subtle_card),
            ]
            .spacing(6)
            .width(Length::Fill),
        );
    }

    if effective_phase == "ready" {
        body_col = body_col.push(
            container(
                row![
                    icons::icon(icons::alert(), 14.0, p.warning),
                    text(s.update_save_warning)
                        .size(12)
                        .color(p.text_primary)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([9, 12])
            .width(Length::Fill)
            .style(theme::edit_banner),
        );
    }

    // Validated GitHub Releases link (strict whitelist matching update-ui.js line 63)
    if let Some(url) = status
        .release_url
        .as_deref()
        .filter(|u| is_valid_github_release_url(u))
    {
        body_col = body_col.push(
            button(
                row![
                    icons::icon(icons::external_link(), 13.0, p.accent_primary),
                    text(s.update_view_github)
                        .size(12)
                        .color(p.accent_primary),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([4, 2])
            .style(theme::link_button)
            .on_press(UiMessage::OpenExternalUrl(url.to_string())),
        );
    }

    let body = container(
        scrollable(
            container(body_col)
                .width(Length::Fill)
                .padding([14, 18]),
        )
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .width(Length::Fill)
        .height(Length::Shrink),
    )
    .max_height(body_max_h)
    .width(Length::Fill);

    // Footer buttons matching update-ui.js exactly
    let secondary_label = if matches!(effective_phase, "available" | "ready") {
        s.update_later
    } else {
        s.close
    };

    let mut footer_row = row![
        space::horizontal(),
        button(text(secondary_label).size(13))
            .padding([7, 14])
            .style(theme::secondary_button)
            .on_press(UiMessage::CloseModal),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if let Some(primary) = primary_action_button(effective_phase, &p, s) {
        footer_row = footer_row.push(primary);
    }

    let footer = container(footer_row)
        .width(Length::Fill)
        .padding([10, 18]);

    container(
        column![
            header,
            rule::horizontal(1).style(theme::subtle_rule),
            body,
            rule::horizontal(1).style(theme::subtle_rule),
            footer,
        ]
        .width(Length::Fill),
    )
    .width(Length::Fixed(card_w))
    .max_height(card_h)
    .clip(true)
    .style(theme::modal_card)
    .into()
}

fn primary_action_button<'a>(
    phase: &str,
    p: &ChatworkPalette,
    s: &'static i18n::Strings,
) -> Option<Element<'a, UiMessage>> {
    match phase {
        "available" => Some(
            button(
                row![
                    icons::icon(icons::download(), 14.0, p.text_on_accent),
                    text(s.update_download).size(13).font(theme::font_semibold()),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([7, 16])
            .style(theme::primary_button)
            .on_press(UiMessage::UpdaterStartDownload)
            .into(),
        ),
        "ready" => Some(
            button(
                row![
                    icons::icon(icons::refresh(), 14.0, p.text_on_accent),
                    text(s.update_install_restart)
                        .size(13)
                        .font(theme::font_semibold()),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([7, 16])
            .style(theme::primary_button)
            .on_press(UiMessage::UpdaterInstallAndRestart)
            .into(),
        ),
        "current" | "error" => Some(
            button(
                row![
                    icons::icon(icons::refresh(), 14.0, p.text_on_accent),
                    text(s.update_check_again)
                        .size(13)
                        .font(theme::font_semibold()),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([7, 16])
            .style(theme::primary_button)
            .on_press(UiMessage::UpdaterCheckNow)
            .into(),
        ),
        _ => None,
    }
}

fn is_valid_github_release_url(url: &str) -> bool {
    let prefix = format!(
        "https://github.com/{}/releases/tag/",
        crate::updater::REPOSITORY
    );
    let Some(tag) = url.strip_prefix(&prefix) else {
        return false;
    };
    let ver = tag.strip_prefix('v').unwrap_or(tag);
    let parts: Vec<&str> = ver.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn clamp_modal_bounds(state: &NativeAppState, target_w: f32, target_h: f32) -> (f32, f32) {
    let zoom = (state.config.zoom_factor as f32).clamp(0.5, 1.5);
    let avail_w = (state.window_size.width / zoom - 48.0).max(320.0);
    let avail_h = (state.window_size.height / zoom - 48.0).max(260.0);
    (target_w.min(avail_w), target_h.min(avail_h))
}

fn resolve_language(state: &NativeAppState) -> Language {
    let setting = LanguageSetting::from_code(state.config.language.code());
    Language::resolve(setting, state.config.local_language.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_github_release_urls_strictly() {
        assert!(is_valid_github_release_url(
            "https://github.com/mrbinh008/chatwork-rust/releases/tag/v2.27.0"
        ));
        assert!(is_valid_github_release_url(
            "https://github.com/mrbinh008/chatwork-rust/releases/tag/2.27.0"
        ));
        assert!(!is_valid_github_release_url(
            "https://github.com/evil/repo/releases/tag/v2.27.0"
        ));
        assert!(!is_valid_github_release_url(
            "https://github.com/mrbinh008/chatwork-rust/releases/tag/v2.27.0-beta"
        ));
        assert!(!is_valid_github_release_url("javascript:alert(1)"));
    }
}
