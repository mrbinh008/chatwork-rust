//! OTA Updater modal (Iced 0.14).
//!
//! 100% parity with `src/update-ui.js` & `src/updater.rs`, extended with
//! interactive release version selection & safe rollback to the 2 previous releases:
//! - `checking` / `idle`: animated checking GitHub Releases status indicator
//! - `available`: version selector (latest + 2 previous releases), rollback notice,
//!   scrollable release notes, validated GitHub link, rollback/upgrade Download button
//! - `downloading`: % progress bar + background work hint
//! - `ready`: verified package notice, save-work warning, rollback/upgrade Install & Restart button
//! - `installing`: animated restarting & applying indicator
//! - `current`: up-to-date confirmation, version selector for rollback, release notes + Check again button
//! - `error`: error details banner + Retry button

use iced::widget::{
    button, column, container, progress_bar, row, rule, scrollable, space, text, tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow, Theme};

use crate::domain::i18n::{self, Language, LanguageSetting};
use crate::ui::icons;
use crate::ui::state::{NativeAppState, UiMessage, UpdateModalState};
use crate::ui::theme::{self, ChatworkPalette};
use crate::updater::{ReleaseOption, Status as UpdaterStatus};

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

    let selected_ver = resolve_selected_version(status);
    let selected_opt = selected_release_option(status);
    let is_downgrade = selected_opt.is_some_and(|o| o.is_downgrade);
    let target_ver = status
        .version
        .as_deref()
        .filter(|v| !v.trim().is_empty())
        .or(selected_ver);

    let (card_w, card_h) = clamp_modal_bounds(state, 580.0, 660.0);
    let body_max_h = (card_h - 116.0).max(200.0);
    let notes_max_h = (body_max_h * 0.34).clamp(100.0, 190.0);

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
        "available" if is_downgrade => (
            icons::download(),
            p.warning,
            rollback_available_heading(lang),
        ),
        "available" => (icons::download(), p.accent_primary, s.update_available),
        "downloading" => (icons::download(), p.accent_primary, s.update_downloading),
        "ready" if is_downgrade => (icons::check(), p.success, rollback_ready_heading(lang)),
        "ready" => (icons::check(), p.success, s.update_ready),
        "installing" => (icons::refresh(), p.accent_primary, s.update_installing),
        "current" => (icons::check(), p.success, s.update_up_to_date),
        "error" => (icons::alert(), p.danger, s.update_error),
        _ => (icons::refresh(), p.text_secondary, s.update_checking),
    };

    let hero_icon = if matches!(effective_phase, "checking" | "idle" | "installing") {
        icons::icon_rotated(status_icon, 26.0, status_color, state.animation_spin_radians())
    } else {
        icons::icon(status_icon, 26.0, status_color)
    };

    let mut version_pills = row![
        container(
            row![
                text(format!("{}:", s.update_current_version))
                    .size(11)
                    .color(p.text_secondary),
                text(format!("v{}", status.current_version))
                    .size(12)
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

    if let Some(ver) = status.version.as_deref().filter(|v| !v.trim().is_empty()) {
        let pill_label = if is_downgrade || selected_opt.is_some_and(|o| !o.is_latest) {
            selected_version_pill_label(lang)
        } else {
            s.update_latest_version
        };
        let pill_color = if is_downgrade {
            p.warning
        } else {
            p.accent_primary
        };
        version_pills = version_pills.push(
            container(
                row![
                    text(format!("{pill_label}:"))
                        .size(11)
                        .color(p.text_secondary),
                    text(format!("v{ver}"))
                        .size(12)
                        .font(theme::font_bold())
                        .color(pill_color),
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
            hero_icon,
            text(status_text)
                .size(14)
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

    // Interactive Version Selector Card (latest + up to 2 previous releases)
    if !status.available_versions.is_empty()
        && !matches!(effective_phase, "downloading" | "installing")
    {
        body_col = body_col.push(version_selector_card(
            &status.available_versions,
            selected_ver,
            lang,
            &p,
        ));
    }

    // Rollback notice banner when switching to an older release
    if is_downgrade && effective_phase == "available" {
        if let Some(ver) = target_ver {
            body_col = body_col.push(
                container(
                    row![
                        icons::icon(icons::alert(), 15.0, p.warning),
                        text(rollback_notice_text(lang, ver))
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
    }

    if effective_phase == "downloading" {
        let pct = status.progress.min(100);
        let downloading_heading = match target_ver {
            Some(ver) => format!("{} (v{ver})", s.update_downloading),
            None => s.update_downloading.to_string(),
        };
        body_col = body_col.push(
            container(
                column![
                    row![
                        text(downloading_heading)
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
                        .size(12)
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

    // Release notes (available / downloading / ready / current)
    if !status.notes.trim().is_empty()
        && matches!(effective_phase, "available" | "downloading" | "ready" | "current")
    {
        let notes_heading = match selected_ver {
            Some(ver) => format!("{} — v{ver}", s.update_release_notes),
            None => s.update_release_notes.to_string(),
        };
        body_col = body_col.push(
            column![
                text(notes_heading)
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

    // Footer buttons: refresh on left when in available/ready, close/later + primary CTA on right
    let secondary_label = if matches!(effective_phase, "available" | "ready") {
        s.update_later
    } else {
        s.close
    };

    let mut footer_row = row![].spacing(8).align_y(Alignment::Center);

    if matches!(effective_phase, "available" | "ready") {
        footer_row = footer_row.push(
            button(
                row![
                    icons::icon(icons::refresh(), 13.0, p.text_secondary),
                    text(s.update_check_again).size(12).color(p.text_primary),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([7, 12])
            .style(theme::secondary_button)
            .on_press(UiMessage::UpdaterCheckNow),
        );
    }

    footer_row = footer_row.push(space::horizontal()).push(
        button(text(secondary_label).size(13))
            .padding([7, 14])
            .style(theme::secondary_button)
            .on_press(UiMessage::CloseModal),
    );

    if let Some(primary) = primary_action_button(
        effective_phase,
        target_ver,
        is_downgrade,
        lang,
        &p,
        s,
    ) {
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

fn version_selector_card<'a>(
    options: &'a [ReleaseOption],
    selected_ver: Option<&'a str>,
    lang: Language,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let mut list_col = column![].spacing(6).width(Length::Fill);

    for opt in options {
        let is_selected = selected_ver == Some(opt.version.as_str());
        let radio_indicator: Element<'a, UiMessage> = if is_selected {
            let fg = theme::contrast_text_for(p.accent_primary);
            let accent = p.accent_primary;
            container(icons::icon(icons::check(), 11.0, fg))
                .width(Length::Fixed(18.0))
                .height(Length::Fixed(18.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(accent)),
                    text_color: Some(fg),
                    border: Border {
                        color: accent,
                        width: 1.0,
                        radius: 999.0.into(),
                    },
                    shadow: Shadow::default(),
                    snap: true,
                })
                .into()
        } else {
            let border_color = p.border_strong;
            container(space().width(0).height(0))
                .width(Length::Fixed(18.0))
                .height(Length::Fixed(18.0))
                .style(move |_theme: &Theme| container::Style {
                    background: None,
                    text_color: None,
                    border: Border {
                        color: border_color,
                        width: 1.5,
                        radius: 999.0.into(),
                    },
                    shadow: Shadow::default(),
                    snap: true,
                })
                .into()
        };

        let mut badges = row![].spacing(6).align_y(Alignment::Center);
        if opt.is_latest {
            badges = badges.push(status_badge_pill(
                latest_badge_label(lang),
                p.accent_primary,
                theme::contrast_text_for(p.accent_primary),
                p.accent_primary,
            ));
        }
        if opt.is_current {
            badges = badges.push(status_badge_pill(
                current_badge_label(lang),
                p.surface_subtle,
                theme::contrast_text_for(p.surface_subtle),
                p.border_strong,
            ));
        }
        if opt.is_downgrade {
            badges = badges.push(status_badge_pill(
                previous_badge_label(lang),
                p.warning,
                theme::contrast_text_for(p.warning),
                p.warning,
            ));
        }

        let row_content = row![
            radio_indicator,
            text(format!("v{}", opt.version))
                .size(13)
                .font(theme::font_bold())
                .color(p.text_primary),
            space::horizontal(),
            badges,
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        list_col = list_col.push(
            button(row_content)
                .width(Length::Fill)
                .padding([9, 12])
                .style(version_option_button(is_selected))
                .on_press(UiMessage::UpdaterSelectVersion(opt.version.clone())),
        );
    }

    column![
        text(version_selector_heading(lang))
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_secondary),
        list_col,
    ]
    .spacing(8)
    .width(Length::Fill)
    .into()
}

fn status_badge_pill<'a>(
    label: &'static str,
    bg: Color,
    fg: Color,
    border: Color,
) -> Element<'a, UiMessage> {
    container(
        text(label)
            .size(11)
            .font(theme::font_semibold())
            .color(fg),
    )
    .padding([2, 8])
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(fg),
        border: Border {
            color: border,
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    })
    .into()
}

fn version_option_button(is_selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let p = theme::palette_from_theme(theme);
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (bg, border_color, border_width) = if is_selected {
            (p.accent_soft, p.accent_primary, 1.5)
        } else if hovered {
            (p.surface_hover, p.border_strong, 1.0)
        } else {
            (p.surface_elevated, p.border_subtle, 1.0)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: p.text_primary,
            border: Border {
                color: border_color,
                width: border_width,
                radius: 8.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

fn resolve_selected_version(status: &UpdaterStatus) -> Option<&str> {
    status
        .selected_version
        .as_deref()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| status.version.as_deref().filter(|v| !v.trim().is_empty()))
        .or_else(|| {
            status
                .available_versions
                .iter()
                .find(|o| o.is_current)
                .map(|o| o.version.as_str())
        })
}

fn selected_release_option(status: &UpdaterStatus) -> Option<&ReleaseOption> {
    let selected = resolve_selected_version(status)?;
    status
        .available_versions
        .iter()
        .find(|o| o.version == selected)
}

fn version_selector_heading(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chọn phiên bản muốn cài (gồm 2 bản gần nhất)",
        Language::En => "Select version to install (includes 2 previous releases)",
        Language::Ja => "インストールするバージョンを選択（直近2バージョン対応）",
    }
}

fn latest_badge_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Mới nhất",
        Language::En => "Latest",
        Language::Ja => "最新",
    }
}

fn current_badge_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đang dùng",
        Language::En => "Current",
        Language::Ja => "現在",
    }
}

fn previous_badge_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Phiên bản trước",
        Language::En => "Previous",
        Language::Ja => "旧バージョン",
    }
}

fn selected_version_pill_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Phiên bản chọn",
        Language::En => "Selected",
        Language::Ja => "選択中",
    }
}

fn rollback_available_heading(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Sẵn sàng chuyển về phiên bản trước",
        Language::En => "Ready to switch to previous version",
        Language::Ja => "旧バージョンへの切り替えが可能です",
    }
}

fn rollback_ready_heading(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đã sẵn sàng chuyển phiên bản",
        Language::En => "Ready to switch version",
        Language::Ja => "バージョン切替の準備が完了しました",
    }
}

fn rollback_notice_text(lang: Language, ver: &str) -> String {
    match lang {
        Language::Vi => format!(
            "Bạn đang chọn chuyển về phiên bản cũ hơn v{ver}. Gói sẽ được xác minh SHA-256 tự động trước khi cài đặt."
        ),
        Language::En => format!(
            "You selected an older version v{ver}. The package will be automatically SHA-256 verified before installation."
        ),
        Language::Ja => format!(
            "旧バージョン v{ver} への切り替えを選択しています。インストール前に SHA-256 ハッシュが自動検証されます。"
        ),
    }
}

fn primary_action_label(
    phase: &str,
    target_ver: Option<&str>,
    is_downgrade: bool,
    lang: Language,
    s: &'static i18n::Strings,
) -> Option<String> {
    match phase {
        "available" => {
            if is_downgrade {
                Some(match (lang, target_ver) {
                    (Language::Vi, Some(ver)) => format!("Tải & chuyển về v{ver}"),
                    (Language::Vi, None) => "Tải & chuyển phiên bản".to_string(),
                    (Language::En, Some(ver)) => format!("Download & switch to v{ver}"),
                    (Language::En, None) => "Download & switch version".to_string(),
                    (Language::Ja, Some(ver)) => format!("v{ver} をダウンロードして切替"),
                    (Language::Ja, None) => "旧バージョンをダウンロードして切替".to_string(),
                })
            } else {
                Some(match (lang, target_ver) {
                    (Language::Vi, Some(ver)) => format!("Tải bản cập nhật v{ver}"),
                    (Language::En, Some(ver)) => format!("Download update v{ver}"),
                    (Language::Ja, Some(ver)) => format!("アップデート v{ver} をダウンロード"),
                    (_, None) => s.update_download.to_string(),
                })
            }
        }
        "ready" => {
            if is_downgrade {
                Some(match (lang, target_ver) {
                    (Language::Vi, Some(ver)) => format!("Chuyển về v{ver} & khởi động lại"),
                    (Language::Vi, None) => "Chuyển phiên bản & khởi động lại".to_string(),
                    (Language::En, Some(ver)) => format!("Switch to v{ver} & restart"),
                    (Language::En, None) => "Switch version & restart".to_string(),
                    (Language::Ja, Some(ver)) => format!("v{ver} に切り替えて再起動"),
                    (Language::Ja, None) => "旧バージョンに切り替えて再起動".to_string(),
                })
            } else {
                Some(match (lang, target_ver) {
                    (Language::Vi, Some(ver)) => format!("Cập nhật v{ver} & khởi động lại"),
                    (Language::En, Some(ver)) => format!("Update to v{ver} & restart"),
                    (Language::Ja, Some(ver)) => format!("v{ver} に更新して再起動"),
                    (_, None) => s.update_install_restart.to_string(),
                })
            }
        }
        "current" | "error" => Some(s.update_check_again.to_string()),
        _ => None,
    }
}

fn primary_action_button<'a>(
    phase: &str,
    target_ver: Option<&str>,
    is_downgrade: bool,
    lang: Language,
    p: &ChatworkPalette,
    s: &'static i18n::Strings,
) -> Option<Element<'a, UiMessage>> {
    let label = primary_action_label(phase, target_ver, is_downgrade, lang, s)?;
    let (icon_handle, msg) = match phase {
        "available" => (icons::download(), UiMessage::UpdaterStartDownload),
        "ready" => (icons::refresh(), UiMessage::UpdaterInstallAndRestart),
        "current" | "error" => (icons::refresh(), UiMessage::UpdaterCheckNow),
        _ => return None,
    };
    Some(
        button(
            row![
                icons::icon(icon_handle, 14.0, p.text_on_accent),
                text(label)
                    .size(13)
                    .font(theme::font_semibold())
                    .color(p.text_on_accent),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 16])
        .style(theme::primary_button)
        .on_press(msg)
        .into(),
    )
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

    fn sample_option(
        ver: &str,
        is_current: bool,
        is_latest: bool,
        is_downgrade: bool,
    ) -> ReleaseOption {
        ReleaseOption {
            version: ver.to_string(),
            notes: format!("Notes for {ver}"),
            release_url: format!(
                "https://github.com/{}/releases/tag/v{ver}",
                crate::updater::REPOSITORY
            ),
            is_current,
            is_latest,
            is_downgrade,
        }
    }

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

    #[test]
    fn resolves_selected_release_and_detects_downgrade() {
        let mut status = UpdaterStatus {
            phase: "available",
            current_version: "2.26.25".into(),
            version: Some("2.26.24".into()),
            selected_version: Some("2.26.24".into()),
            available_versions: vec![
                sample_option("2.26.25", true, true, false),
                sample_option("2.26.24", false, false, true),
                sample_option("2.26.23", false, false, true),
            ],
            ..UpdaterStatus::default()
        };

        assert_eq!(resolve_selected_version(&status), Some("2.26.24"));
        assert!(selected_release_option(&status).is_some_and(|o| o.is_downgrade));

        // When no explicit selected_version or version is set (current phase), falls back to current option
        status.phase = "current";
        status.version = None;
        status.selected_version = None;
        assert_eq!(resolve_selected_version(&status), Some("2.26.25"));
        assert!(selected_release_option(&status).is_some_and(|o| o.is_current && !o.is_downgrade));
    }

    #[test]
    fn formats_upgrade_and_rollback_cta_labels_across_languages() {
        let s_vi = i18n::strings(Language::Vi);
        let s_en = i18n::strings(Language::En);
        let s_ja = i18n::strings(Language::Ja);

        // Upgrade available / ready
        assert_eq!(
            primary_action_label("available", Some("2.27.0"), false, Language::Vi, s_vi).as_deref(),
            Some("Tải bản cập nhật v2.27.0")
        );
        assert_eq!(
            primary_action_label("ready", Some("2.27.0"), false, Language::Vi, s_vi).as_deref(),
            Some("Cập nhật v2.27.0 & khởi động lại")
        );
        assert_eq!(
            primary_action_label("available", Some("2.27.0"), false, Language::En, s_en).as_deref(),
            Some("Download update v2.27.0")
        );
        assert_eq!(
            primary_action_label("ready", Some("2.27.0"), false, Language::Ja, s_ja).as_deref(),
            Some("v2.27.0 に更新して再起動")
        );

        // Downgrade / rollback available / ready
        assert_eq!(
            primary_action_label("available", Some("2.26.24"), true, Language::Vi, s_vi).as_deref(),
            Some("Tải & chuyển về v2.26.24")
        );
        assert_eq!(
            primary_action_label("ready", Some("2.26.24"), true, Language::Vi, s_vi).as_deref(),
            Some("Chuyển về v2.26.24 & khởi động lại")
        );
        assert_eq!(
            primary_action_label("available", Some("2.26.24"), true, Language::En, s_en).as_deref(),
            Some("Download & switch to v2.26.24")
        );
        assert_eq!(
            primary_action_label("ready", Some("2.26.24"), true, Language::En, s_en).as_deref(),
            Some("Switch to v2.26.24 & restart")
        );
        assert_eq!(
            primary_action_label("available", Some("2.26.24"), true, Language::Ja, s_ja).as_deref(),
            Some("v2.26.24 をダウンロードして切替")
        );
        assert_eq!(
            primary_action_label("ready", Some("2.26.24"), true, Language::Ja, s_ja).as_deref(),
            Some("v2.26.24 に切り替えて再起動")
        );

        // Busy phases suppress primary button
        assert_eq!(
            primary_action_label("checking", None, false, Language::Vi, s_vi),
            None
        );
        assert_eq!(
            primary_action_label("downloading", Some("2.26.24"), true, Language::Vi, s_vi),
            None
        );
        assert_eq!(
            primary_action_label("installing", Some("2.26.24"), true, Language::Vi, s_vi),
            None
        );
    }

    #[test]
    fn formats_rollback_notice_with_sha256_verification_across_languages() {
        let vi = rollback_notice_text(Language::Vi, "2.26.24");
        assert!(vi.contains("v2.26.24") && vi.contains("SHA-256"));
        let en = rollback_notice_text(Language::En, "2.26.24");
        assert!(en.contains("v2.26.24") && en.contains("SHA-256"));
        let ja = rollback_notice_text(Language::Ja, "2.26.24");
        assert!(ja.contains("v2.26.24") && ja.contains("SHA-256"));
    }
}
