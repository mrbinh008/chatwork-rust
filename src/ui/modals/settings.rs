//! Complete THK-Chat Settings modal (Iced 0.14).
//!
//! 100% parity with `src/toolkit.js`, `src/room-folders.js`, and Native UI controls:
//! - General: Language (Auto/Vi/En/Ja), Theme (Light/Dark/System), Zoom (50%-150%),
//!   Compact mode, Send-on-Enter, Default PR Project name
//! - Appearance: Theme cards + 3-variant App Icon visual picker (Original / THK Signature / Dog)
//! - Toolbar: Scope (Current Room / All Rooms), per-button toggles, Reset to Global
//! - Shortcuts: Interactive keyboard shortcut recorder (click to record, Esc cancel, Backspace reset)
//! - Room Folders: Merge uncategorized toggle, Export JSON, Import JSON with diff preview + Apply
//! - Account & Updates: Host selector, Profile info, Re-login, Logout, App Version & Check for Updates

use iced::widget::{
    button, checkbox, column, container, image, pick_list, row, rule, scrollable, slider, space,
    text, text_editor, text_input, toggler, tooltip, Row,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length};

use crate::api::profile::{
    ProfilePrivacyScope, MAX_CHATWORK_ID_CHARS, MAX_ORGANIZATION_NAME_CHARS,
    MAX_PROFILE_FIELD_CHARS, MAX_PROFILE_INTRODUCTION_CHARS, MAX_PROFILE_NAME_CHARS,
};
use crate::app::{APP_NAME, APP_VERSION, CHATWORK_URL, KDDI_URL, ZOOM_MAX, ZOOM_MIN};
use crate::config::{
    normalize_font_preset, AiProviderKind, AiResponseLanguage, AppIconVariant, AppLanguage,
    ThemeMode, ToolbarButtonKind,
};
use crate::domain::i18n::{self, Language, LanguageSetting, Strings};
use crate::domain::plugins::{plugins_dir, LoadedPlugin};
use crate::domain::shortcuts::{KeyCombo, ShortcutAction, ShortcutMap};
use crate::domain::themes::{
    builtin_themes, themes_dir, BuiltinThemeSpec, LoadedThemePlugin, ThemePreviewSwatches,
    SYSTEM_THEME_ID,
};
use crate::ui::icons;
use crate::ui::state::{
    AuthState, MyProfileFormState, NativeAppState, ProfileField, ProfilePrivacyField,
    SettingsModalState, SettingsTab, SyncStatus, ToolbarScope, UiMessage,
};
use crate::ui::theme::{self, ChatworkPalette};

/// Render `ActiveModal::Settings`.
pub fn view<'a>(
    state: &'a NativeAppState,
    modal: &'a SettingsModalState,
) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let lang = resolve_language(state);
    let s = i18n::strings(lang);

    let (card_w, card_h) = clamp_modal_bounds(state, 780.0, 640.0);
    let nav_w = if card_w < 580.0 { 150.0 } else { 176.0 };
    let content_w = (card_w - nav_w - 38.0).max(240.0);

    // Header
    let header = container(
        row![
            icons::brand_icon(state.config.icon_variant().as_str(), 22.0),
            text(s.settings_title)
                .size(16)
                .font(theme::font_semibold())
                .color(p.text_primary),
            container(
                text(format!("v{APP_VERSION}"))
                    .size(11)
                    .color(p.text_secondary)
            )
            .padding([2, 7])
            .style(theme::muted_badge),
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

    // Left Navigation Rail
    let nav_items = column![
        nav_tab_btn(
            icons::settings(),
            s.settings_general,
            modal.active_tab == SettingsTab::General,
            SettingsTab::General,
            &p,
        ),
        nav_tab_btn(
            icons::sun(),
            s.settings_appearance,
            modal.active_tab == SettingsTab::Appearance,
            SettingsTab::Appearance,
            &p,
        ),
        nav_tab_btn(
            icons::info_box(),
            toolbar_tab_label(lang),
            modal.active_tab == SettingsTab::Toolbar,
            SettingsTab::Toolbar,
            &p,
        ),
        nav_tab_btn(
            icons::keyboard(),
            s.shortcut_key_label,
            modal.active_tab == SettingsTab::Shortcuts,
            SettingsTab::Shortcuts,
            &p,
        ),
        nav_tab_btn(
            icons::folder(),
            s.settings_folders,
            modal.active_tab == SettingsTab::Folders,
            SettingsTab::Folders,
            &p,
        ),
        nav_tab_btn(
            icons::sparkles(),
            ai_tab_label(lang),
            modal.active_tab == SettingsTab::Ai,
            SettingsTab::Ai,
            &p,
        ),
        nav_tab_btn(
            icons::plug(),
            plugins_tab_label(lang),
            modal.active_tab == SettingsTab::Plugins,
            SettingsTab::Plugins,
            &p,
        ),
        nav_tab_btn(
            icons::code(),
            "API",
            modal.active_tab == SettingsTab::ApiUsage,
            SettingsTab::ApiUsage,
            &p,
        ),
        nav_tab_btn(
            icons::user(),
            s.settings_account,
            modal.active_tab == SettingsTab::Account,
            SettingsTab::Account,
            &p,
        ),
    ]
    .spacing(4)
    .width(Length::Fixed(nav_w))
    .padding([12, 10]);

    let nav_pane = container(
        scrollable(nav_items)
            .width(Length::Fixed(nav_w))
            .height(Length::Fill)
            .direction(theme::thin_scrollbar())
            .style(theme::thin_scrollable),
    )
    .style(theme::sidebar_panel);

    // Active tab content
    let pane_content: Element<'a, UiMessage> = match modal.active_tab {
        SettingsTab::General => general_section(state, modal, &p, s, lang),
        SettingsTab::Appearance => appearance_section(state, modal, &p, s, lang, content_w),
        SettingsTab::Toolbar => toolbar_section(state, modal, &p, s, lang, content_w),
        SettingsTab::Shortcuts => shortcuts_section(state, modal, &p, s, lang),
        SettingsTab::Folders => folders_section(state, modal, &p, s, lang),
        SettingsTab::Ai => view_ai_tab(state, modal, &p, s, lang, content_w),
        SettingsTab::Plugins => plugins_section(state, modal, &p, s, lang),
        SettingsTab::ApiUsage => super::api_usage::view(state, modal, &p, lang),
        SettingsTab::Account => account_and_updates_section(state, modal, &p, s, lang),
    };

    let content_pane = scrollable(
        container(pane_content)
            .width(Length::Fill)
            .padding([14, 18]),
    )
    .direction(theme::thin_scrollbar())
    .style(theme::thin_scrollable)
    .width(Length::Fill)
    .height(Length::Fill);

    let split_body = row![
        nav_pane,
        rule::vertical(1).style(theme::subtle_rule),
        content_pane,
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    // Footer
    let mut footer_row = row![].spacing(8).align_y(Alignment::Center);
    if let Some(notice) = &modal.status_notice {
        footer_row = footer_row.push(
            row![
                icons::icon(icons::check(), 13.0, p.success),
                text(notice)
                    .size(12)
                    .color(p.success)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        );
    }
    footer_row = footer_row.push(space::horizontal()).push(
        button(text(s.close).size(13))
            .padding([7, 16])
            .style(theme::secondary_button)
            .on_press(UiMessage::CloseModal),
    );

    let footer = container(footer_row)
        .width(Length::Fill)
        .padding([10, 18]);

    container(
        column![
            header,
            rule::horizontal(1).style(theme::subtle_rule),
            split_body,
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

// =============================================================================
// Tab 1: General
// =============================================================================

fn general_section<'a>(
    state: &'a NativeAppState,
    modal: &'a SettingsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let display_card = container(
        column![
            setting_row(
                s.language_label,
                None,
                pick_list(
                    AppLanguage::ALL,
                    Some(state.config.language),
                    UiMessage::SetLanguage,
                )
                .padding([6, 10])
                .text_size(12.5)
                .width(Length::Fixed(190.0))
                .style(theme::chatwork_pick_list)
                .menu_style(theme::chatwork_menu),
                p,
            ),
            rule::horizontal(1).style(theme::subtle_rule),
            setting_row(s.theme_label, None, theme_mode_selector(state, s), p),
            rule::horizontal(1).style(theme::subtle_rule),
            column![
                text(s.zoom_label)
                    .size(12.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary),
                zoom_controls(state, p, s),
            ]
            .spacing(8)
            .width(Length::Fill),
        ]
        .spacing(12)
        .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card);

    let behavior_card = container(
        column![
            setting_row(
                s.compact_mode,
                None,
                toggler(state.config.compact_mode)
                    .on_toggle(UiMessage::SetCompactMode)
                    .size(18.0),
                p,
            ),
            rule::horizontal(1).style(theme::subtle_rule),
            setting_row(
                s.send_on_enter,
                Some(if state.config.send_on_enter {
                    send_enter_hint_on(lang)
                } else {
                    send_enter_hint_off(lang)
                }),
                toggler(state.config.send_on_enter)
                    .on_toggle(UiMessage::ToggleSendOnEnter)
                    .size(18.0),
                p,
            ),
        ]
        .spacing(12)
        .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card);

    let pr_card = setting_group(
        s.pr_project,
        column![
            text_input("e.g. THK-Chat", &modal.pr_project_input)
                .on_input(UiMessage::SettingsPrProjectChanged)
                .padding([7, 10])
                .size(13)
                .width(Length::Fill)
                .style(theme::form_input),
            text(pr_project_hint(lang))
                .size(11.5)
                .color(p.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6),
        p,
    );

    column![
        section_heading(s.settings_general, p),
        display_card,
        behavior_card,
        pr_card,
    ]
    .spacing(12)
    .width(Length::Fill)
    .into()
}

// =============================================================================
// Tab 2: Appearance (Multiple Built-in Themes + External Theme Plugins + Fonts + App Icon)
// =============================================================================

fn appearance_section<'a>(
    state: &'a NativeAppState,
    modal: &'a SettingsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
    content_w: f32,
) -> Element<'a, UiMessage> {
    let effective_id = state.effective_theme_id();
    let is_system_active = effective_id == SYSTEM_THEME_ID;
    let active_theme_label = resolve_active_theme_display_name(&effective_id, state, lang);

    // -------------------------------------------------------------------------
    // Card 1: Built-in Themes Gallery (12 curated themes + System Auto)
    // -------------------------------------------------------------------------
    let system_auto_btn = button(
        row![
            icons::icon(
                icons::sun(),
                12.5,
                if is_system_active {
                    p.text_on_accent
                } else {
                    p.text_secondary
                },
            ),
            text(theme_system_auto_label(lang))
                .size(11.5)
                .font(if is_system_active {
                    theme::font_semibold()
                } else {
                    theme::active_ui_font()
                })
                .color(if is_system_active {
                    p.text_on_accent
                } else {
                    p.text_secondary
                })
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([5, 11])
    .style(theme::filter_pill_button(is_system_active))
    .on_press(UiMessage::SelectThemePreset(SYSTEM_THEME_ID.to_string()));

    let gallery_header = row![
        row![
            text(themes_gallery_title(lang))
                .size(13)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            container(
                text(active_theme_label)
                    .size(10.5)
                    .font(theme::font_semibold())
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([2, 8])
            .style(theme::muted_badge),
        ]
        .spacing(7)
        .align_y(Alignment::Center)
        .width(Length::Fill),
        system_auto_btn,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let cols = if content_w < 380.0 { 1 } else { 2 };
    let mut gallery_grid = column![].spacing(8).width(Length::Fill);
    for chunk in builtin_themes().chunks(cols) {
        let mut r = row![].spacing(8).width(Length::Fill);
        for spec in chunk {
            let active = effective_id == spec.id;
            r = r.push(builtin_theme_card(spec, active, p, lang));
        }
        if cols == 2 && chunk.len() == 1 {
            r = r.push(space::Space::new().width(Length::FillPortion(1)));
        }
        gallery_grid = gallery_grid.push(r);
    }

    let themes_gallery_card = container(
        column![
            gallery_header,
            text(themes_gallery_hint(lang))
                .size(11.5)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
            gallery_grid,
        ]
        .spacing(10)
        .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card);

    // -------------------------------------------------------------------------
    // Card 2: External Custom Theme Plugins (%APPDATA%\Chatwork\themes\*.json)
    // -------------------------------------------------------------------------
    let themes_path_display = format!("{}/*.json", themes_dir().display());
    let plugin_actions = Row::with_children(vec![
        button(
            row![
                icons::icon(icons::upload(), 13.0, p.text_on_accent),
                text(theme_import_btn_label(lang))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(p.text_on_accent)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 11])
        .style(theme::primary_button)
        .on_press(UiMessage::ImportThemePluginFile)
        .into(),
        button(
            row![
                icons::icon(icons::download(), 13.0, p.text_secondary),
                text(theme_export_btn_label(lang))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .style(theme::secondary_button)
        .on_press(UiMessage::ExportActiveThemeTemplate)
        .into(),
        button(
            row![
                icons::icon(icons::refresh(), 13.0, p.text_secondary),
                text(theme_reload_btn_label(lang))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .style(theme::secondary_button)
        .on_press(UiMessage::ReloadThemePlugins)
        .into(),
        button(
            row![
                icons::icon(icons::folder_open(), 13.0, p.text_secondary),
                text(theme_open_folder_btn_label(lang))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .style(theme::secondary_button)
        .on_press(UiMessage::OpenThemesFolder)
        .into(),
    ])
    .spacing(6)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let all_custom_themes = state.all_available_custom_themes();
    let plugins_root = plugins_dir();

    let mut plugins_col = column![
        row![
            icons::icon(icons::sparkles(), 14.5, p.accent_primary),
            text(theme_plugins_title(lang))
                .size(13)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            container(
                text(format!("{}", all_custom_themes.len()))
                    .size(10.5)
                    .font(theme::font_semibold())
                    .color(p.text_secondary),
            )
            .padding([2, 7])
            .style(theme::muted_badge),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
        text(themes_path_display)
            .size(10.5)
            .font(theme::font_mono())
            .color(p.text_muted)
            .wrapping(text::Wrapping::WordOrGlyph),
        plugin_actions,
    ]
    .spacing(9)
    .width(Length::Fill);

    if let Some(status) = &modal.theme_import_status {
        let banner: Element<'a, UiMessage> = match status {
            Ok(msg) => {
                let ok_color = p.success;
                let ok_bg = Color { a: 0.12, ..ok_color };
                let ok_border = Color { a: 0.55, ..ok_color };
                container(
                    row![
                        icons::icon(icons::check(), 14.0, ok_color),
                        text(msg)
                            .size(11.5)
                            .color(ok_color)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center),
                )
                .padding([8, 11])
                .width(Length::Fill)
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(ok_bg)),
                    border: Border {
                        color: ok_border,
                        width: 1.0,
                        radius: 5.0.into(),
                    },
                    ..Default::default()
                })
                .into()
            }
            Err(err) => container(
                row![
                    icons::icon(icons::alert(), 14.0, p.danger),
                    text(err)
                        .size(11.5)
                        .color(p.danger)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .padding([8, 11])
            .width(Length::Fill)
            .style(theme::danger_banner)
            .into(),
        };
        plugins_col = plugins_col.push(banner);
    }

    if !state.theme_plugin_errors.is_empty() {
        let warn = p.warning;
        let warn_bg = Color { a: 0.12, ..warn };
        let warn_border = Color { a: 0.55, ..warn };
        let mut err_col = column![
            row![
                icons::icon(icons::alert(), 13.5, warn),
                text(theme_plugin_errors_heading(
                    lang,
                    state.theme_plugin_errors.len(),
                ))
                .size(11.5)
                .font(theme::font_semibold())
                .color(warn)
                .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .spacing(3)
        .width(Length::Fill);

        for err_line in state.theme_plugin_errors.iter().take(5) {
            err_col = err_col.push(
                text(format!("• {err_line}"))
                    .size(10.5)
                    .color(p.text_secondary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            );
        }
        if state.theme_plugin_errors.len() > 5 {
            err_col = err_col.push(
                text(format!("… +{}", state.theme_plugin_errors.len() - 5))
                    .size(10.5)
                    .color(p.text_muted),
            );
        }

        plugins_col = plugins_col.push(
            container(err_col)
                .padding([8, 11])
                .width(Length::Fill)
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(warn_bg)),
                    border: Border {
                        color: warn_border,
                        width: 1.0,
                        radius: 6.0.into(),
                    },
                    ..Default::default()
                }),
        );
    }

    if all_custom_themes.is_empty() {
        let sample_json = "{\n  \"schema_version\": 1,\n  \"name\": \"My Ocean Theme\",\n  \"base\": \"tokyo-night\",\n  \"colors\": {\n    \"header_bg\": \"#0F172A\",\n    \"accent_primary\": \"#38BDF8\"\n  }\n}";
        let guide_card = container(
            column![
                text(theme_plugins_empty_hint(lang))
                    .size(11.5)
                    .color(p.text_secondary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
                container(
                    text(sample_json)
                        .size(10.5)
                        .font(theme::font_mono())
                        .color(p.text_secondary)
                        .wrapping(text::Wrapping::WordOrGlyph),
                )
                .padding([7, 10])
                .width(Length::Fill)
                .style(theme::card),
            ]
            .spacing(7)
            .width(Length::Fill),
        )
        .padding([10, 12])
        .width(Length::Fill)
        .style(theme::subtle_card);

        plugins_col = plugins_col.push(guide_card);
    } else {
        let mut plugin_list = column![].spacing(7).width(Length::Fill);
        for plugin in &all_custom_themes {
            let active = effective_id == plugin.id;
            let is_bundled = is_plugin_bundled_theme(plugin, &state.custom_themes, &plugins_root);
            plugin_list =
                plugin_list.push(custom_theme_plugin_card(plugin, active, is_bundled, p, lang));
        }
        plugins_col = plugins_col.push(plugin_list);
    }

    let theme_plugins_card = container(plugins_col)
        .padding([14, 16])
        .width(Length::Fill)
        .style(theme::card);

    // -------------------------------------------------------------------------
    // Card 3: App Icon Picker (3 variants)
    // -------------------------------------------------------------------------
    let active_variant = state.config.icon_variant();

    let icon_cards = row![
        app_icon_card(
            AppIconVariant::Original,
            s.icon_original,
            s.icon_original_desc,
            active_variant == AppIconVariant::Original,
            p,
        ),
        app_icon_card(
            AppIconVariant::Signature,
            s.icon_signature,
            s.icon_signature_desc,
            active_variant == AppIconVariant::Signature,
            p,
        ),
        app_icon_card(
            AppIconVariant::Dog,
            s.icon_dog,
            s.icon_dog_desc,
            active_variant == AppIconVariant::Dog,
            p,
        ),
    ]
    .spacing(10)
    .width(Length::Fill);

    let icon_section = container(
        column![
            text(s.app_icon_label)
                .size(13)
                .font(theme::font_semibold())
                .color(p.text_primary),
            text(s.app_icon_hint)
                .size(12)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
            icon_cards,
        ]
        .spacing(10)
        .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card);

    // -------------------------------------------------------------------------
    // Card 4: Font Picker (Chatwork Web + Coding / UI)
    // -------------------------------------------------------------------------
    let active_font = normalize_font_preset(&state.config.font_preset);
    let font_presets: [(&'static str, &'static str, &'static str); 5] = [
        (
            "chatwork-web",
            "Chatwork Web",
            font_chatwork_web_desc(lang),
        ),
        (
            "cascadia-mono",
            "Cascadia Mono",
            font_cascadia_mono_desc(lang),
        ),
        (
            "cascadia-code",
            "Cascadia Code",
            font_cascadia_code_desc(lang),
        ),
        ("consolas", "Consolas", font_consolas_desc(lang)),
        (
            "system",
            font_system_label(lang),
            font_system_desc(lang),
        ),
    ];

    let font_grid = column![
        font_preset_card(
            font_presets[0].0,
            font_presets[0].1,
            font_presets[0].2,
            active_font == font_presets[0].0,
            p,
        ),
        row![
            font_preset_card(
                font_presets[1].0,
                font_presets[1].1,
                font_presets[1].2,
                active_font == font_presets[1].0,
                p,
            ),
            font_preset_card(
                font_presets[2].0,
                font_presets[2].1,
                font_presets[2].2,
                active_font == font_presets[2].0,
                p,
            ),
        ]
        .spacing(8)
        .width(Length::Fill),
        row![
            font_preset_card(
                font_presets[3].0,
                font_presets[3].1,
                font_presets[3].2,
                active_font == font_presets[3].0,
                p,
            ),
            font_preset_card(
                font_presets[4].0,
                font_presets[4].1,
                font_presets[4].2,
                active_font == font_presets[4].0,
                p,
            ),
        ]
        .spacing(8)
        .width(Length::Fill),
    ]
    .spacing(8)
    .width(Length::Fill);

    let preview_font = theme::ui_font_for_preset(active_font);
    let font_preview = container(
        column![
            text("Xin chào THK-Chat! Tiếng Việt: ă â đ ê ô ơ ư")
                .size(12.5)
                .font(preview_font)
                .color(p.text_primary),
            text("let ok = count != 0 && rate >= 1.0; // 0O 1lI => [] {}")
                .size(12)
                .font(preview_font)
                .color(p.text_secondary),
        ]
        .spacing(4)
        .width(Length::Fill),
    )
    .padding([9, 12])
    .width(Length::Fill)
    .style(theme::subtle_card);

    let font_section = container(
        column![
            text(font_section_title(lang))
                .size(13)
                .font(theme::font_semibold())
                .color(p.text_primary),
            text(font_section_hint(lang))
                .size(12)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
            font_grid,
            font_preview,
        ]
        .spacing(10)
        .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card);

    // -------------------------------------------------------------------------
    // Card 5: Quick Display Controls (Zoom + Compact mode)
    // -------------------------------------------------------------------------
    let appearance_controls = container(
        column![
            column![
                text(s.zoom_label)
                    .size(12.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary),
                zoom_controls(state, p, s),
            ]
            .spacing(8)
            .width(Length::Fill),
            rule::horizontal(1).style(theme::subtle_rule),
            setting_row(
                s.compact_mode,
                None,
                toggler(state.config.compact_mode)
                    .on_toggle(UiMessage::SetCompactMode)
                    .size(18.0),
                p,
            ),
        ]
        .spacing(12)
        .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card);

    column![
        section_heading(s.settings_appearance, p),
        themes_gallery_card,
        theme_plugins_card,
        font_section,
        icon_section,
        appearance_controls,
    ]
    .spacing(12)
    .width(Length::Fill)
    .into()
}

fn rgba_to_color(c: [f32; 4]) -> Color {
    Color::from_rgba(c[0], c[1], c[2], c[3])
}

fn theme_swatch_strip<'a>(
    swatches: &ThemePreviewSwatches,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let dot_border = p.border_subtle;
    let colors = [
        swatches.header_bg,
        swatches.sidebar_bg,
        swatches.timeline_bg,
        swatches.accent_primary,
        swatches.text_primary,
    ];

    let mut dots = row![].spacing(4).align_y(Alignment::Center);
    for rgba in colors {
        let fill = rgba_to_color(rgba);
        dots = dots.push(
            container(space::Space::new().width(12.0).height(12.0))
                .width(Length::Fixed(12.0))
                .height(Length::Fixed(12.0))
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(fill)),
                    border: Border {
                        color: dot_border,
                        width: 0.75,
                        radius: 6.0.into(),
                    },
                    ..Default::default()
                }),
        );
    }

    let strip_bg = p.surface_subtle;
    let strip_border = p.border_subtle;
    container(dots)
        .padding([3, 6])
        .style(move |_t: &iced::Theme| container::Style {
            background: Some(Background::Color(strip_bg)),
            border: Border {
                color: strip_border,
                width: 1.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn builtin_theme_card<'a>(
    spec: &BuiltinThemeSpec,
    active: bool,
    p: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let card_bg = if active {
        p.accent_soft
    } else {
        p.surface_elevated
    };
    let card_border = if active {
        p.accent_primary
    } else {
        p.border_subtle
    };
    let border_hover = if active {
        p.accent_primary
    } else {
        p.border_strong
    };
    let text_primary = p.text_primary;

    let mut top_row = row![
        theme_swatch_strip(&spec.preview, p),
        space::horizontal(),
        container(
            text(theme_dark_light_badge(lang, spec.is_dark))
                .size(9.5)
                .font(theme::font_semibold())
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .padding([2, 6])
        .style(theme::muted_badge),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if active {
        top_row = top_row.push(icons::icon(icons::check(), 13.0, p.accent_primary));
    }

    let desc = if lang == Language::Vi {
        spec.description_vi
    } else {
        spec.description_en
    };

    button(
        column![
            top_row,
            text(spec.name)
                .size(12.5)
                .font(theme::font_semibold())
                .color(if active {
                    p.accent_primary
                } else {
                    p.text_primary
                })
                .shaping(text::Shaping::Advanced),
            text(desc)
                .size(10.5)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .width(Length::Fill),
    )
    .width(Length::FillPortion(1))
    .padding([9, 11])
    .style(move |_t: &iced::Theme, status: button::Status| {
        let border_color = match status {
            button::Status::Hovered | button::Status::Pressed => border_hover,
            _ => card_border,
        };
        button::Style {
            background: Some(Background::Color(card_bg)),
            text_color: text_primary,
            border: Border {
                color: border_color,
                width: if active { 2.0 } else { 1.0 },
                radius: 8.0.into(),
            },
            ..Default::default()
        }
    })
    .on_press(UiMessage::SelectThemePreset(spec.id.to_string()))
    .into()
}

fn is_plugin_bundled_theme(
    theme: &LoadedThemePlugin,
    standalone_themes: &[LoadedThemePlugin],
    plugins_root: &std::path::Path,
) -> bool {
    if theme.file_path.starts_with(plugins_root) {
        return true;
    }
    let has_plugins_component = theme
        .file_path
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case("plugins"));
    if has_plugins_component {
        return true;
    }
    !standalone_themes
        .iter()
        .any(|t| t.id == theme.id && t.file_path == theme.file_path)
}

fn custom_theme_plugin_card<'a>(
    plugin: &LoadedThemePlugin,
    active: bool,
    is_bundled_in_plugin: bool,
    p: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let card_bg = if active {
        p.accent_soft
    } else {
        p.surface_elevated
    };
    let card_border = if active {
        p.accent_primary
    } else {
        p.border_subtle
    };

    let mut title_row = row![
        theme_swatch_strip(&plugin.preview, p),
        text(plugin.name.clone())
            .size(12.5)
            .font(theme::font_semibold())
            .color(if active {
                p.accent_primary
            } else {
                p.text_primary
            })
            .shaping(text::Shaping::Advanced),
        container(
            text(theme_dark_light_badge(lang, plugin.is_dark))
                .size(9.5)
                .font(theme::font_semibold())
                .color(p.text_secondary),
        )
        .padding([2, 6])
        .style(theme::muted_badge),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    if is_bundled_in_plugin {
        title_row = title_row.push(
            container(
                text(plugins_tab_label(lang))
                    .size(9.5)
                    .font(theme::font_semibold())
                    .shaping(text::Shaping::Advanced),
            )
            .padding([2, 6])
            .style(theme::ai_badge),
        );
    }

    if active {
        title_row = title_row.push(icons::icon(icons::check(), 13.0, p.accent_primary));
    }

    let mut info_col = column![
        title_row,
        text(format_plugin_meta(plugin, lang))
            .size(10.5)
            .color(p.text_muted)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(3)
    .width(Length::Fill);

    if !plugin.description.trim().is_empty() {
        info_col = info_col.push(
            text(plugin.description.clone())
                .size(11)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        );
    }

    let apply_el: Element<'a, UiMessage> = if active {
        let ok_color = p.success;
        let ok_bg = Color { a: 0.14, ..ok_color };
        container(
            row![
                icons::icon(icons::check(), 11.5, ok_color),
                text(theme_active_pill_label(lang))
                    .size(11)
                    .font(theme::font_semibold())
                    .color(ok_color),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([5, 9])
        .style(move |_t: &iced::Theme| container::Style {
            background: Some(Background::Color(ok_bg)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 5.0.into(),
            },
            ..Default::default()
        })
        .into()
    } else {
        button(
            text(theme_apply_btn_label(lang))
                .size(11.5)
                .font(theme::font_semibold())
                .color(p.text_on_accent),
        )
        .padding([5, 11])
        .style(theme::primary_button)
        .on_press(UiMessage::SelectThemePreset(plugin.id.clone()))
        .into()
    };

    let secondary_btn: Element<'a, UiMessage> = if is_bundled_in_plugin {
        button(
            row![
                icons::icon(icons::plug(), 12.0, p.text_secondary),
                text(theme_manage_in_plugins_label(lang))
                    .size(11)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([5, 9])
        .style(theme::secondary_button)
        .on_press(UiMessage::SettingsTabChanged(SettingsTab::Plugins))
        .into()
    } else {
        button(
            row![
                icons::icon(icons::trash(), 12.0, p.danger),
                text(theme_delete_btn_label(lang))
                    .size(11)
                    .font(theme::font_semibold())
                    .color(p.danger),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([5, 9])
        .style(theme::secondary_button)
        .on_press(UiMessage::DeleteThemePlugin(plugin.id.clone()))
        .into()
    };

    container(
        row![
            info_col,
            row![apply_el, secondary_btn]
                .spacing(6)
                .align_y(Alignment::Center),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding([10, 12])
    .width(Length::Fill)
    .style(move |_t: &iced::Theme| container::Style {
        background: Some(Background::Color(card_bg)),
        border: Border {
            color: card_border,
            width: if active { 2.0 } else { 1.0 },
            radius: 7.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn resolve_active_theme_display_name(
    effective_id: &str,
    state: &NativeAppState,
    lang: Language,
) -> String {
    if effective_id == SYSTEM_THEME_ID {
        return theme_system_auto_label(lang).to_string();
    }
    if let Some(spec) = builtin_themes().iter().find(|t| t.id == effective_id) {
        return spec.name.to_string();
    }
    if let Some(plugin) = state
        .all_available_custom_themes()
        .into_iter()
        .find(|p| p.id == effective_id)
    {
        return plugin.name;
    }
    effective_id.to_string()
}

fn format_plugin_meta(plugin: &LoadedThemePlugin, lang: Language) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !plugin.author.trim().is_empty() {
        parts.push(plugin.author.trim().to_string());
    }
    if !plugin.version.trim().is_empty() {
        let ver = plugin.version.trim();
        if ver.starts_with('v') || ver.starts_with('V') {
            parts.push(ver.to_string());
        } else {
            parts.push(format!("v{ver}"));
        }
    }
    let base_prefix = match lang {
        Language::Vi => "Nền",
        Language::Ja => "ベース",
        Language::En => "Base",
    };
    parts.push(format!("{base_prefix}: {}", plugin.base));
    parts.join(" · ")
}

fn font_preset_card<'a>(
    preset_id: &'static str,
    title: &'static str,
    desc: &'static str,
    active: bool,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let card_bg = if active {
        p.accent_soft
    } else {
        p.surface_elevated
    };
    let card_border = if active {
        p.accent_primary
    } else {
        p.border_subtle
    };
    let border_hover = if active {
        p.accent_primary
    } else {
        p.border_strong
    };
    let text_primary = p.text_primary;
    let sample_font = theme::ui_font_for_preset(preset_id);

    let mut title_row = row![
        text(title)
            .size(12.5)
            .font(sample_font)
            .color(if active {
                p.accent_primary
            } else {
                p.text_primary
            })
            .width(Length::Fill),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if active {
        title_row = title_row.push(icons::icon(icons::check(), 13.0, p.accent_primary));
    }

    button(
        column![
            title_row,
            text(desc)
                .size(11)
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
            text("Aa Ăă Đđ · 0123")
                .size(11)
                .font(sample_font)
                .color(p.text_muted)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(3)
        .width(Length::Fill),
    )
    .width(Length::FillPortion(1))
    .padding([9, 11])
    .style(move |_theme: &iced::Theme, status: button::Status| {
        let border_color = match status {
            button::Status::Hovered | button::Status::Pressed => border_hover,
            _ => card_border,
        };
        button::Style {
            background: Some(Background::Color(card_bg)),
            text_color: text_primary,
            border: Border {
                color: border_color,
                width: if active { 1.5 } else { 1.0 },
                radius: 7.0.into(),
            },
            ..Default::default()
        }
    })
    .on_press(UiMessage::SelectFontPreset(preset_id.to_string()))
    .into()
}

fn app_icon_card<'a>(
    variant: AppIconVariant,
    title: &'static str,
    desc: &'static str,
    active: bool,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let thk_red = theme::hex(0xD5101B);
    let card_bg = if active {
        p.accent_soft
    } else {
        p.surface_elevated
    };
    let card_border = if active { thk_red } else { p.border_subtle };
    let border_hover = if active { thk_red } else { p.border_strong };
    let text_primary = p.text_primary;

    let mut content = column![
        container(icons::brand_icon(variant.as_str(), 44.0))
            .width(Length::Fixed(48.0))
            .height(Length::Fixed(48.0))
            .center_x(Length::Fixed(48.0))
            .center_y(Length::Fixed(48.0)),
        text(title)
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_primary),
        text(desc).size(11).color(p.text_secondary),
    ]
    .spacing(6)
    .align_x(Alignment::Center)
    .width(Length::Fill);

    if active {
        let on_red = theme::contrast_text_for(thk_red);
        content = content.push(
            container(
                row![
                    icons::icon(icons::check(), 11.0, on_red),
                    text("Active")
                        .size(10)
                        .font(theme::font_bold())
                        .color(on_red),
                ]
                .spacing(3)
                .align_y(Alignment::Center),
            )
            .padding([2, 7])
            .style(move |_theme: &iced::Theme| container::Style {
                background: Some(Background::Color(thk_red)),
                text_color: Some(on_red),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 10.0.into(),
                },
                ..Default::default()
            }),
        );
    }

    button(content)
        .width(Length::FillPortion(1))
        .padding([12, 10])
        .style(move |_theme: &iced::Theme, status: button::Status| {
            let border_color = match status {
                button::Status::Hovered | button::Status::Pressed => border_hover,
                _ => card_border,
            };
            button::Style {
                background: Some(Background::Color(card_bg)),
                text_color: text_primary,
                border: Border {
                    color: border_color,
                    width: if active { 2.0 } else { 1.0 },
                    radius: 8.0.into(),
                },
                ..Default::default()
            }
        })
        .on_press(UiMessage::SetAppIcon(variant))
        .into()
}

// =============================================================================
// Tab 3: Toolbar Customization (Current Room / All Rooms + Reset)
// =============================================================================

fn toolbar_section<'a>(
    state: &'a NativeAppState,
    modal: &'a SettingsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
    content_w: f32,
) -> Element<'a, UiMessage> {
    let active_room = state.active_room();
    let has_active_room = active_room.is_some();
    let effective_scope = if modal.toolbar_scope == ToolbarScope::CurrentRoom && has_active_room {
        ToolbarScope::CurrentRoom
    } else {
        ToolbarScope::Global
    };

    let this_room_label = match active_room {
        Some(room) if !room.name.is_empty() => format!("{} ({})", s.scope_this_room, room.name),
        _ => s.scope_this_room.to_string(),
    };

    let mut current_room_btn = button(text(this_room_label).size(12).font(
        if effective_scope == ToolbarScope::CurrentRoom {
            theme::font_semibold()
        } else {
            theme::active_ui_font()
        },
    ))
    .padding([6, 12])
    .style(theme::filter_pill_button(
        effective_scope == ToolbarScope::CurrentRoom,
    ));
    if has_active_room {
        current_room_btn = current_room_btn.on_press(UiMessage::SettingsToolbarScopeChanged(
            ToolbarScope::CurrentRoom,
        ));
    }

    let all_rooms_btn = button(text(s.scope_all_rooms).size(12).font(
        if effective_scope == ToolbarScope::Global {
            theme::font_semibold()
        } else {
            theme::active_ui_font()
        },
    ))
    .padding([6, 12])
    .style(theme::filter_pill_button(
        effective_scope == ToolbarScope::Global,
    ))
    .on_press(UiMessage::SettingsToolbarScopeChanged(ToolbarScope::Global));

    let scope_pills = Row::with_children(vec![current_room_btn.into(), all_rooms_btn.into()])
        .spacing(8)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(6);

    let scope_card = container(
        column![
            text(s.scope_label)
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_secondary),
            scope_pills,
        ]
        .spacing(8)
        .width(Length::Fill),
    )
    .padding([12, 14])
    .width(Length::Fill)
    .style(theme::subtle_card);

    let visibility = match (effective_scope, active_room) {
        (ToolbarScope::CurrentRoom, Some(room)) => state.config.effective_toolbar(Some(room.room_id)),
        _ => &state.config.toolbar_global,
    };

    let shortcut_map = ShortcutMap::from_legacy_map(&state.config.custom_shortcuts);
    let is_mac = cfg!(target_os = "macos");
    let cols = if content_w >= 460.0 { 2 } else { 1 };

    let mut grid_col = column![].spacing(8).width(Length::Fill);
    for pair in ToolbarButtonKind::ALL.chunks(cols) {
        let mut r = row![].spacing(8).width(Length::Fill);
        for &kind in pair {
            let checked = visibility.is_visible(kind);
            let label = toolbar_kind_label(kind, s);
            let combo_str = shortcut_map.get_display(toolbar_to_shortcut(kind), is_mac);

            let cell = container(
                row![
                    checkbox(checked)
                        .on_toggle(move |_| UiMessage::SettingsToggleToolbarButton(kind))
                        .size(16)
                        .style(theme::chatwork_checkbox),
                    icons::icon(toolbar_kind_icon(kind), 15.0, p.text_secondary),
                    text(label)
                        .size(12)
                        .color(p.text_primary)
                        .width(Length::Fill)
                        .shaping(text::Shaping::Advanced),
                    container(
                        text(combo_str)
                            .size(10)
                            .font(theme::font_mono())
                            .color(p.text_secondary)
                    )
                    .padding([2, 6])
                    .style(theme::muted_badge),
                ]
                .spacing(7)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .padding([8, 10])
            .width(Length::FillPortion(1))
            .style(if checked {
                theme::card
            } else {
                theme::subtle_card
            });

            r = r.push(cell);
        }
        if cols == 2 && pair.len() == 1 {
            r = r.push(space::Space::new().width(Length::FillPortion(1)));
        }
        grid_col = grid_col.push(r);
    }

    let mut section = column![
        section_heading(s.toolbar_shortcuts_title, p),
        text(s.toolbar_shortcuts_hint)
            .size(12)
            .color(p.text_secondary),
        scope_card,
        grid_col,
    ]
    .spacing(12)
    .width(Length::Fill);

    if effective_scope == ToolbarScope::CurrentRoom {
        if let Some(room) = active_room {
            let has_override = state.config.has_room_toolbar_override(room.room_id);
            let mut reset_row = row![
                text(if has_override {
                    s.room_override_hint
                } else {
                    inheriting_global_hint(lang)
                })
                .size(11)
                .color(p.text_muted)
                .width(Length::Fill),
            ]
            .spacing(10)
            .align_y(Alignment::Center);

            if has_override {
                reset_row = reset_row.push(
                    button(text(s.use_global_settings).size(12))
                        .padding([6, 12])
                        .style(theme::secondary_button)
                        .on_press(UiMessage::SettingsResetRoomToolbarToGlobal),
                );
            }

            section = section.push(
                container(reset_row)
                    .padding([10, 12])
                    .width(Length::Fill)
                    .style(theme::subtle_card),
            );
        }
    }

    section.into()
}

// =============================================================================
// Tab 4: Keyboard Shortcuts Recorder (Click to Record, Esc Cancel, Backspace Reset)
// =============================================================================

fn shortcuts_section<'a>(
    state: &'a NativeAppState,
    modal: &'a SettingsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let shortcut_map = ShortcutMap::from_legacy_map(&state.config.custom_shortcuts);
    let is_mac = cfg!(target_os = "macos");

    let mut list = column![].spacing(6).width(Length::Fill);

    for action in ShortcutAction::ALL {
        let key_id = action.key_id();
        let is_recording = modal.recording_shortcut.as_deref() == Some(key_id);
        let is_custom = shortcut_map.is_customized(action);
        let combo = shortcut_map.get(action);
        let combo_display = combo.format_display(is_mac);
        let default_display = action.default_combo().format_display(is_mac);
        let conflict_action = shortcut_map.find_conflict(action, &combo);
        let builtin_conflict = reserved_builtin_conflict(&combo, lang);
        let has_conflict = conflict_action.is_some() || builtin_conflict.is_some();

        let badge_text = if is_recording {
            s.shortcut_press_key.to_string()
        } else if combo_display.is_empty() {
            s.shortcut_none.to_string()
        } else {
            combo_display
        };

        let danger = p.danger;
        let danger_soft = p.danger_soft;
        let warning = p.warning;
        let warning_soft = Color { a: 0.14, ..warning };
        let surface_subtle = p.surface_subtle;
        let surface_hover = p.surface_hover;
        let border_subtle = p.border_subtle;
        let accent = p.accent_primary;
        let text_primary = p.text_primary;

        let record_btn = button(
            container(
                text(badge_text)
                    .size(11.5)
                    .font(theme::font_mono()),
            )
            .center_x(Length::Fill),
        )
        .width(Length::Fixed(122.0))
        .padding([5, 10])
        .style(move |_theme: &iced::Theme, status: button::Status| {
            if is_recording {
                button::Style {
                    background: Some(Background::Color(danger_soft)),
                    text_color: danger,
                    border: Border {
                        color: danger,
                        width: 1.5,
                        radius: 5.0.into(),
                    },
                    ..Default::default()
                }
            } else if has_conflict {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(if hovered {
                        surface_hover
                    } else {
                        warning_soft
                    })),
                    text_color: warning,
                    border: Border {
                        color: warning,
                        width: 1.25,
                        radius: 5.0.into(),
                    },
                    ..Default::default()
                }
            } else {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(if hovered {
                        surface_hover
                    } else {
                        surface_subtle
                    })),
                    text_color: if hovered { accent } else { text_primary },
                    border: Border {
                        color: if hovered { accent } else { border_subtle },
                        width: 1.0,
                        radius: 5.0.into(),
                    },
                    ..Default::default()
                }
            }
        })
        .on_press(if is_recording {
            UiMessage::SettingsCancelRecordShortcut
        } else {
            UiMessage::SettingsStartRecordShortcut(key_id.to_string())
        });

        let mut label_col = column![
            text(action.label(lang))
                .size(13)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(3)
        .width(Length::Fill);

        if is_custom {
            label_col = label_col.push(
                text(format!("{}: {default_display}", default_label(lang)))
                    .size(10)
                    .color(p.text_muted),
            );
        }

        if let Some(other) = conflict_action {
            let warn_msg = shortcut_conflict_label(lang, other.label(lang));
            label_col = label_col.push(shortcut_warning_badge(warn_msg, p));
        } else if let Some(builtin_name) = builtin_conflict {
            let warn_msg = shortcut_builtin_conflict_label(lang, builtin_name);
            label_col = label_col.push(shortcut_warning_badge(warn_msg, p));
        }

        let mut row_items = row![
            icons::icon(shortcut_action_icon(action), 16.0, p.text_secondary),
            label_col,
            record_btn,
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if is_recording {
            row_items = row_items.push(
                button(text(s.cancel).size(11))
                    .padding([5, 9])
                    .style(theme::ghost_button)
                    .on_press(UiMessage::SettingsCancelRecordShortcut),
            );
        } else if is_custom {
            row_items = row_items.push(
                button(text(s.reset).size(11))
                    .padding([5, 9])
                    .style(theme::secondary_button)
                    .on_press(UiMessage::SettingsResetShortcut(key_id.to_string())),
            );
        }

        list = list.push(
            container(row_items.width(Length::Fill))
                .padding([9, 14])
                .width(Length::Fill)
                .style(theme::card),
        );
    }

    let guide_btn = button(
        row![
            icons::icon(icons::keyboard(), 14.0, p.accent_primary),
            text(view_all_shortcuts_label(lang, is_mac))
                .size(11.5)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([5, 11])
    .style(theme::secondary_button)
    .on_press(UiMessage::OpenShortcutsGuideModal);

    let header_bar = row![
        container(section_heading(s.shortcut_key_label, p)).width(Length::Fill),
        guide_btn,
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let reserved_note = container(
        column![
            row![
                icons::icon(icons::info_box(), 14.0, p.accent_primary),
                text(reserved_shortcuts_title(lang))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            text(reserved_shortcuts_list(is_mac))
                .size(11)
                .font(theme::font_mono())
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4)
        .width(Length::Fill),
    )
    .padding([9, 12])
    .width(Length::Fill)
    .style(theme::subtle_card);

    let mut out = column![
        header_bar,
        text(s.shortcut_reset_hint)
            .size(12)
            .color(p.text_secondary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
        reserved_note,
    ]
    .spacing(10)
    .width(Length::Fill);

    if modal.recording_shortcut.is_some() {
        out = out.push(
            container(
                row![
                    icons::icon(icons::keyboard(), 15.0, p.danger),
                    text(recording_banner_hint(lang))
                        .size(12)
                        .font(theme::font_semibold())
                        .color(p.danger),
                    space::horizontal(),
                    button(text(s.cancel).size(11))
                        .padding([3, 9])
                        .style(theme::secondary_button)
                        .on_press(UiMessage::SettingsCancelRecordShortcut),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([8, 12])
            .width(Length::Fill)
            .style(theme::danger_banner),
        );
    }

    out.push(list).into()
}

// =============================================================================
// Tab 5: Room Folders (Merge Uncategorized + Export/Import JSON with Preview)
// =============================================================================

fn folders_section<'a>(
    state: &'a NativeAppState,
    modal: &'a SettingsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let merge_card = container(
        column![
            text(s.chat_list)
                .size(13)
                .font(theme::font_semibold())
                .color(p.text_primary),
            setting_row(
                s.merge_uncategorized,
                Some(s.merge_uncategorized_hint),
                toggler(state.config.folder_prefs.merge_uncategorized)
                    .on_toggle(UiMessage::SettingsToggleMergeUncategorized)
                    .size(18.0),
                p,
            ),
        ]
        .spacing(10)
        .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card);

    let mut transfer_btns: Vec<Element<'a, UiMessage>> = vec![
        button(
            row![
                icons::icon(icons::download(), 14.0, p.text_primary),
                text(s.folder_export).size(12).font(theme::font_semibold()),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::secondary_button)
        .on_press(UiMessage::SettingsExportFoldersJson)
        .into(),
        button(
            row![
                icons::icon(icons::upload(), 14.0, p.text_primary),
                text(s.folder_import).size(12).font(theme::font_semibold()),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::secondary_button)
        .on_press(UiMessage::SettingsImportFoldersPickFile)
        .into(),
    ];

    if !modal.import_json_text.trim().is_empty()
        || modal.import_preview.is_some()
        || modal.import_error.is_some()
    {
        transfer_btns.push(
            button(text(s.clear).size(12))
                .padding([7, 10])
                .style(theme::ghost_button)
                .on_press(UiMessage::SettingsImportFoldersClear)
                .into(),
        );
    }

    let transfer_actions = Row::with_children(transfer_btns)
        .spacing(8)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(6);

    let mut sync_col = column![
        text(s.folder_sync)
            .size(13)
            .font(theme::font_semibold())
            .color(p.text_primary),
        text(s.folder_sync_hint).size(12).color(p.text_secondary),
        transfer_actions,
        text_input(import_json_placeholder(lang), &modal.import_json_text)
            .on_input(UiMessage::SettingsImportFoldersJsonChanged)
            .padding([7, 10])
            .size(12)
            .font(theme::font_mono())
            .width(Length::Fill)
            .style(theme::form_input),
    ]
    .spacing(10)
    .width(Length::Fill);

    if let Some(err) = &modal.import_error {
        sync_col = sync_col.push(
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

    if let Some(preview) = &modal.import_preview {
        let summary_text = i18n::format_folder_import_preview(
            lang,
            preview.count,
            preview.changes,
            preview.skipped,
        );

        let stats_row = Row::with_children(vec![
            stat_pill(preview_count_label(lang), preview.count, p.accent_primary, p),
            stat_pill(
                preview_changes_label(lang),
                preview.changes,
                if preview.changes > 0 {
                    p.success
                } else {
                    p.text_secondary
                },
                p,
            ),
            stat_pill(
                preview_skipped_label(lang),
                preview.skipped,
                if preview.skipped > 0 {
                    p.warning
                } else {
                    p.text_secondary
                },
                p,
            ),
        ])
        .spacing(8)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(6);

        let mut preview_box = column![
            stats_row,
            text(if preview.changes == 0 {
                format!("{} {}", s.folder_unchanged, summary_text)
            } else {
                summary_text
            })
            .size(12)
            .color(p.text_primary),
        ]
        .spacing(10)
        .width(Length::Fill);

        if preview.changes > 0 {
            preview_box = preview_box.push(
                button(
                    row![
                        icons::icon(icons::check(), 14.0, p.text_on_accent),
                        text(s.folder_apply).size(12).font(theme::font_semibold()),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([7, 14])
                .style(theme::primary_button)
                .on_press(UiMessage::SettingsImportFoldersApply),
            );
        }

        sync_col = sync_col.push(
            container(preview_box)
                .padding(12)
                .width(Length::Fill)
                .style(theme::subtle_card),
        );
    }

    let sync_card = container(sync_col)
        .padding([14, 16])
        .width(Length::Fill)
        .style(theme::card);

    column![
        section_heading(s.settings_folders, p),
        merge_card,
        sync_card,
    ]
    .spacing(14)
    .width(Length::Fill)
    .into()
}

// =============================================================================
// Tab 6: AI Assistant (Multi-Provider + DPAPI Encrypted Keys + Test Connection)
// =============================================================================

fn view_ai_tab<'a>(
    state: &'a NativeAppState,
    modal: &'a SettingsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
    content_w: f32,
) -> Element<'a, UiMessage> {
    let ai = &state.config.ai;
    let provider = ai.provider;
    let effective_model = ai.effective_model();
    let effective_base_url = ai.effective_base_url();
    let saved_key = state
        .ai
        .api_keys
        .get(provider.id())
        .map(|k| k.trim())
        .filter(|k| !k.is_empty());

    // Section heading + active provider pill
    let heading_row = row![
        icons::icon(icons::sparkles(), 17.0, p.accent_primary),
        section_heading(ai_tab_label(lang), p),
        space::horizontal(),
        container(
            text(provider.display_name())
                .size(11)
                .font(theme::font_semibold())
                .shaping(text::Shaping::Advanced),
        )
        .padding([3, 9])
        .style(theme::ai_badge),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    // 1. Enable / Disable AI Assistant Card
    let enable_card = container(setting_row(
        ai_enable_label(lang),
        Some(ai_enable_hint(lang)),
        toggler(ai.enabled)
            .on_toggle(UiMessage::SettingsAiEnabledToggled)
            .size(18.0),
        p,
    ))
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::ai_card);

    // 2. Provider Selector Card (3 labeled rows: CLI, MCP, HTTP API)
    let cli_buttons: Vec<Element<'a, UiMessage>> = AiProviderKind::CLI_PROVIDERS
        .iter()
        .copied()
        .map(|kind| {
            let active = kind == provider;
            let detected = modal.detected_ai_clis.contains_key(kind.id());
            provider_selector_btn(
                kind,
                active,
                if detected {
                    ProviderBtnBadge::Ready
                } else {
                    ProviderBtnBadge::None
                },
                p,
                lang,
            )
        })
        .collect();

    let web_buttons: Vec<Element<'a, UiMessage>> = AiProviderKind::WEB_PROVIDERS
        .iter()
        .copied()
        .map(|kind| {
            let active = kind == provider;
            let configured = if kind.is_gemini_web() {
                state
                    .ai
                    .api_keys
                    .get(kind.id())
                    .is_some_and(|raw| !raw.trim().is_empty())
            } else {
                !ai.effective_base_url().trim().is_empty() && !ai.mcp_tool_name.trim().is_empty()
            };
            provider_selector_btn(
                kind,
                active,
                if configured {
                    ProviderBtnBadge::HasKey
                } else {
                    ProviderBtnBadge::Optional
                },
                p,
                lang,
            )
        })
        .collect();

    let http_buttons: Vec<Element<'a, UiMessage>> = AiProviderKind::HTTP_PROVIDERS
        .iter()
        .copied()
        .map(|kind| {
            let active = kind == provider;
            let has_key = state
                .ai
                .api_keys
                .get(kind.id())
                .is_some_and(|k| !k.trim().is_empty())
                && (kind != AiProviderKind::Cloudflare || ai.cloudflare_endpoint_ready());
            provider_selector_btn(
                kind,
                active,
                if has_key {
                    ProviderBtnBadge::HasKey
                } else if !kind.requires_api_key() {
                    ProviderBtnBadge::Optional
                } else {
                    ProviderBtnBadge::None
                },
                p,
                lang,
            )
        })
        .collect();

    let rescan_cli_btn = button(
        row![
            icons::icon(icons::refresh(), 12.0, p.text_primary),
            text(ai_rescan_cli_label(lang))
                .size(11)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([4, 9])
    .style(theme::secondary_button)
    .on_press(UiMessage::SettingsAiRefreshDetectedClis);

    let provider_card = container(
        column![
            text(ai_provider_section_title(lang))
                .size(13)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            text(ai_provider_section_hint(lang))
                .size(11.5)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
            // Group 1: Local AI CLI
            column![
                row![
                    icons::icon(icons::terminal(), 13.5, p.accent_primary),
                    text(ai_cli_group_title(lang))
                        .size(11.5)
                        .font(theme::font_semibold())
                        .color(p.text_secondary)
                        .shaping(text::Shaping::Advanced),
                    space::horizontal(),
                    rescan_cli_btn,
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(Length::Fill),
                Row::with_children(cli_buttons)
                    .spacing(7)
                    .align_y(Alignment::Center)
                    .wrap()
                    .vertical_spacing(7),
            ]
            .spacing(7)
            .width(Length::Fill),
            rule::horizontal(1).style(theme::subtle_rule),
            // Group 2: Gemini Web (Cookie) & MCP (HTTP / Web)
            column![
                row![
                    icons::icon(icons::translate(), 13.5, p.accent_primary),
                    text(ai_web_group_title(lang))
                        .size(11.5)
                        .font(theme::font_semibold())
                        .color(p.text_secondary)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                Row::with_children(web_buttons)
                    .spacing(7)
                    .align_y(Alignment::Center)
                    .wrap()
                    .vertical_spacing(7),
            ]
            .spacing(7)
            .width(Length::Fill),
            rule::horizontal(1).style(theme::subtle_rule),
            // Group 3: Cloud & Local HTTP API
            column![
                row![
                    icons::icon(icons::sparkles(), 13.5, p.accent_primary),
                    text(ai_http_group_title(lang))
                        .size(11.5)
                        .font(theme::font_semibold())
                        .color(p.text_secondary)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                Row::with_children(http_buttons)
                    .spacing(7)
                    .align_y(Alignment::Center)
                    .wrap()
                    .vertical_spacing(7),
            ]
            .spacing(7)
            .width(Length::Fill),
        ]
        .spacing(10)
        .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card);

    // 3 & 4. Dynamic Provider Configuration Cards (CLI vs MCP vs HTTP)
    let mut provider_config_cards: Vec<Element<'a, UiMessage>> = Vec::new();

    if provider.is_cli() {
        let effective_cmd = ai.effective_cli_command();
        let effective_args = ai.effective_cli_extra_args();

        let cli_status_banner: Element<'a, UiMessage> =
            if let Some(path) = modal.detected_ai_clis.get(provider.id()) {
                let ok_color = p.success;
                let ok_bg = Color { a: 0.13, ..ok_color };
                let ok_border = Color { a: 0.55, ..ok_color };
                container(
                    row![
                        icons::icon(icons::check(), 13.0, ok_color),
                        text(ai_cli_detected_label(lang, path))
                            .size(11.5)
                            .font(theme::font_semibold())
                            .color(ok_color)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([5, 10])
                .width(Length::Fill)
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(ok_bg)),
                    border: Border {
                        color: ok_border,
                        width: 1.0,
                        radius: 5.0.into(),
                    },
                    ..Default::default()
                })
                .into()
            } else if provider != AiProviderKind::CustomCli {
                shortcut_warning_badge(
                    ai_cli_not_found_label(lang, provider.default_cli_command()),
                    p,
                )
            } else {
                container(
                    row![
                        icons::icon(icons::info_box(), 13.0, p.text_secondary),
                        text(ai_custom_cli_hint(lang))
                            .size(11.5)
                            .color(p.text_secondary)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([5, 10])
                .width(Length::Fill)
                .style(theme::muted_badge)
                .into()
            };

        let cmd_placeholder = if provider.default_cli_command().is_empty() {
            ai_custom_cli_cmd_placeholder(lang)
        } else {
            provider.default_cli_command()
        };

        let args_placeholder = if provider == AiProviderKind::CustomCli {
            ai_custom_cli_args_placeholder(lang)
        } else {
            ai_cli_args_placeholder(lang)
        };

        let model_col = build_dynamic_model_picker(
            modal,
            provider,
            &effective_model,
            ai_cli_model_label(lang),
            ai_cli_default_model_placeholder(lang),
            true,
            p,
            lang,
        );

        let cli_card = container(
            column![
                row![
                    icons::icon(icons::terminal(), 15.0, p.accent_primary),
                    text(provider.display_name())
                        .size(13)
                        .font(theme::font_semibold())
                        .color(p.text_primary)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
                cli_status_banner,
                column![
                    text(ai_cli_command_label(lang))
                        .size(12.5)
                        .font(theme::font_semibold())
                        .color(p.text_primary)
                        .shaping(text::Shaping::Advanced),
                    text_input(cmd_placeholder, &effective_cmd)
                        .on_input(UiMessage::SettingsAiCliCommandChanged)
                        .padding([7, 10])
                        .size(12.5)
                        .width(Length::Fill)
                        .style(theme::form_input),
                ]
                .spacing(6)
                .width(Length::Fill),
                column![
                    text(ai_cli_extra_args_label(lang))
                        .size(12.5)
                        .font(theme::font_semibold())
                        .color(p.text_primary)
                        .shaping(text::Shaping::Advanced),
                    text_input(args_placeholder, &effective_args)
                        .on_input(UiMessage::SettingsAiCliExtraArgsChanged)
                        .padding([7, 10])
                        .size(12.5)
                        .width(Length::Fill)
                        .style(theme::form_input),
                ]
                .spacing(6)
                .width(Length::Fill),
                rule::horizontal(1).style(theme::subtle_rule),
                model_col,
                text(ai_cli_no_key_note(lang))
                    .size(11)
                    .color(p.text_muted)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(10)
            .width(Length::Fill),
        )
        .padding([14, 16])
        .width(Length::Fill)
        .style(theme::card);

        provider_config_cards.push(cli_card.into());
    } else if provider.is_gemini_web() {
        // Gemini Web (Cookie) — Encrypted Cookie Card + Model & Workspace Options Card
        let cookie_summary = state
            .ai
            .api_keys
            .get(provider.id())
            .and_then(|raw| crate::api::ai::summarize_saved_gemini_cookie(raw));

        let cookie_status_row: Element<'a, UiMessage> =
            if let Some((count, has_sapisid, has_psid)) = cookie_summary {
                let ok_color = p.success;
                let ok_bg = Color { a: 0.13, ..ok_color };
                let ok_border = Color { a: 0.55, ..ok_color };

                let saved_pill = container(
                    row![
                        icons::icon(icons::check(), 12.5, ok_color),
                        text(ai_gemini_cookie_saved_label(
                            lang,
                            count,
                            has_sapisid,
                            has_psid,
                        ))
                        .size(11.5)
                        .font(theme::font_semibold())
                        .color(ok_color)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([4, 9])
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(ok_bg)),
                    border: Border {
                        color: ok_border,
                        width: 1.0,
                        radius: 5.0.into(),
                    },
                    ..Default::default()
                });

                let clear_btn = button(
                    row![
                        icons::icon(icons::trash(), 12.5, p.danger),
                        text(ai_gemini_clear_cookie_label(lang))
                            .size(11.5)
                            .font(theme::font_semibold())
                            .color(p.danger),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding([5, 10])
                .style(theme::secondary_button)
                .on_press(UiMessage::SettingsAiGeminiWebClearCookie);

                Row::with_children(vec![saved_pill.into(), clear_btn.into()])
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .wrap()
                    .vertical_spacing(6)
                    .into()
            } else {
                container(
                    row![
                        icons::icon(icons::info_box(), 12.5, p.text_secondary),
                        text(ai_gemini_cookie_empty_label(lang))
                            .size(11.5)
                            .color(p.text_secondary)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([5, 10])
                .width(Length::Fill)
                .style(theme::muted_badge)
                .into()
            };

        let import_btn = button(
            row![
                icons::icon(icons::upload(), 13.5, p.text_on_accent),
                text(ai_gemini_import_json_label(lang))
                    .size(12)
                    .font(theme::font_semibold())
                    .color(p.text_on_accent)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 13])
        .style(theme::primary_button)
        .on_press(UiMessage::SettingsAiGeminiWebImportCookieJson);

        let has_pasted_cookie = !modal.gemini_web_cookie_input.trim().is_empty();
        let mut save_cookie_btn = button(
            row![
                icons::icon(icons::check(), 13.0, p.text_on_accent),
                text(ai_gemini_save_cookie_label(lang))
                    .size(12)
                    .font(theme::font_semibold())
                    .color(p.text_on_accent)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(theme::primary_button);

        if has_pasted_cookie {
            save_cookie_btn =
                save_cookie_btn.on_press(UiMessage::SettingsAiGeminiWebSavePastedCookie);
        }

        let paste_row = row![
            text_input(
                ai_gemini_cookie_placeholder(lang),
                &modal.gemini_web_cookie_input,
            )
            .on_input(UiMessage::SettingsAiGeminiWebCookieInputChanged)
            .on_submit(UiMessage::SettingsAiGeminiWebSavePastedCookie)
            .padding([7, 10])
            .size(12.5)
            .width(Length::Fill)
            .style(theme::form_input),
            save_cookie_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        let mut cookie_card_col = column![
            row![
                icons::icon(icons::key(), 15.0, p.accent_primary),
                text(ai_gemini_cookie_card_title(lang))
                    .size(13)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
            cookie_status_row,
            column![
                import_btn,
                text(ai_gemini_import_hint(lang))
                    .size(11)
                    .color(p.text_secondary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .width(Length::Fill),
            paste_row,
        ]
        .spacing(10)
        .width(Length::Fill);

        if let Some(status) = &modal.gemini_web_import_status {
            let banner: Element<'a, UiMessage> = match status {
                Ok(msg) => {
                    let ok_color = p.success;
                    let ok_bg = Color { a: 0.12, ..ok_color };
                    let ok_border = Color { a: 0.55, ..ok_color };
                    container(
                        row![
                            icons::icon(icons::check(), 14.0, ok_color),
                            text(msg)
                                .size(11.5)
                                .color(ok_color)
                                .wrapping(text::Wrapping::WordOrGlyph)
                                .shaping(text::Shaping::Advanced),
                        ]
                        .spacing(7)
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 11])
                    .width(Length::Fill)
                    .style(move |_t: &iced::Theme| container::Style {
                        background: Some(Background::Color(ok_bg)),
                        border: Border {
                            color: ok_border,
                            width: 1.0,
                            radius: 5.0.into(),
                        },
                        ..Default::default()
                    })
                    .into()
                }
                Err(err) => container(
                    row![
                        icons::icon(icons::alert(), 14.0, p.danger),
                        text(err)
                            .size(11.5)
                            .color(p.danger)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center),
                )
                .padding([8, 11])
                .width(Length::Fill)
                .style(theme::danger_banner)
                .into(),
            };
            cookie_card_col = cookie_card_col.push(banner);
        }

        let cookie_card = container(cookie_card_col)
            .padding([14, 16])
            .width(Length::Fill)
            .style(theme::card);

        let gemini_model_picker = build_dynamic_model_picker(
            modal,
            provider,
            &effective_model,
            ai_gemini_model_label(lang),
            ai_gemini_model_placeholder(lang),
            false,
            p,
            lang,
        );

        let gemini_model_card = container(
            column![
                gemini_model_picker,
                rule::horizontal(1).style(theme::subtle_rule),
                setting_row(
                    "Auth User (/u/N)",
                    Some(ai_gemini_auth_user_hint(lang)),
                    text_input("0 / 1", &ai.gemini_web_auth_user)
                        .on_input(UiMessage::SettingsAiGeminiWebAuthUserChanged)
                        .padding([6, 10])
                        .size(12.5)
                        .width(Length::Fixed(90.0))
                        .style(theme::form_input),
                    p,
                ),
                rule::horizontal(1).style(theme::subtle_rule),
                setting_row(
                    ai_gemini_temp_chats_label(lang),
                    None,
                    toggler(ai.gemini_web_temporary_chats)
                        .on_toggle(UiMessage::SettingsAiGeminiWebTempChatsToggled)
                        .size(18.0),
                    p,
                ),
            ]
            .spacing(12)
            .width(Length::Fill),
        )
        .padding([14, 16])
        .width(Length::Fill)
        .style(theme::card);

        provider_config_cards.push(cookie_card.into());
        provider_config_cards.push(gemini_model_card.into());
    } else if provider.is_mcp() {
        let mut fetch_tools_btn = button(
            row![
                icons::icon(icons::refresh(), 13.0, p.text_primary),
                text(if modal.mcp_tools_loading {
                    ai_mcp_loading_tools_label(lang)
                } else {
                    ai_mcp_fetch_tools_label(lang)
                })
                .size(11.5)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 11])
        .style(theme::secondary_button);

        if !modal.mcp_tools_loading {
            fetch_tools_btn = fetch_tools_btn.on_press(UiMessage::SettingsAiMcpFetchTools);
        }

        let mut discover_row = row![fetch_tools_btn]
            .spacing(8)
            .align_y(Alignment::Center);

        if !modal.mcp_tools.is_empty() {
            discover_row = discover_row.push(
                container(
                    text(ai_mcp_tools_count_label(lang, modal.mcp_tools.len()))
                        .size(11)
                        .color(p.text_secondary),
                )
                .padding([3, 8])
                .style(theme::muted_badge),
            );
        }

        let mut mcp_col = column![
            row![
                icons::icon(icons::plug(), 15.0, p.accent_primary),
                text("MCP Server (HTTP / Web)")
                    .size(13)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
            column![
                text("MCP Endpoint URL")
                    .size(12.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary),
                text_input("https://your-mcp.example.com/mcp", &effective_base_url)
                    .on_input(UiMessage::SettingsAiBaseUrlChanged)
                    .padding([7, 10])
                    .size(12.5)
                    .width(Length::Fill)
                    .style(theme::form_input),
            ]
            .spacing(6)
            .width(Length::Fill),
            rule::horizontal(1).style(theme::subtle_rule),
            discover_row,
        ]
        .spacing(10)
        .width(Length::Fill);

        if let Some(err) = &modal.mcp_tools_error {
            mcp_col = mcp_col.push(
                container(
                    row![
                        icons::icon(icons::alert(), 14.0, p.danger),
                        text(err)
                            .size(11.5)
                            .color(p.danger)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center),
                )
                .padding([8, 11])
                .width(Length::Fill)
                .style(theme::danger_banner),
            );
        }

        if !modal.mcp_tools.is_empty() {
            let accent = p.accent_primary;
            let accent_soft = p.accent_soft;
            let surface_elevated = p.surface_elevated;
            let surface_hover = p.surface_hover;
            let border_subtle = p.border_subtle;
            let text_primary = p.text_primary;

            let mut tools_list = column![].spacing(6).width(Length::Fill);
            for tool in &modal.mcp_tools {
                let active = ai.mcp_tool_name.trim() == tool.name;
                let mut tool_header = row![
                    icons::icon(
                        icons::plug(),
                        12.5,
                        if active { accent } else { p.text_secondary },
                    ),
                    text(&tool.name)
                        .size(12)
                        .font(theme::font_mono())
                        .color(if active { accent } else { text_primary }),
                    space::horizontal(),
                    container(
                        text(format!("arg: {}", tool.suggested_prompt_arg))
                            .size(10)
                            .font(theme::font_mono())
                            .color(p.text_secondary),
                    )
                    .padding([2, 6])
                    .style(theme::muted_badge),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(Length::Fill);

                if active {
                    tool_header = tool_header.push(icons::icon(icons::check(), 12.5, p.success));
                }

                let mut tool_body = column![tool_header].spacing(4).width(Length::Fill);
                if !tool.description.trim().is_empty() {
                    tool_body = tool_body.push(
                        text(&tool.description)
                            .size(11)
                            .color(p.text_secondary)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .shaping(text::Shaping::Advanced),
                    );
                }

                tools_list = tools_list.push(
                    button(tool_body)
                        .width(Length::Fill)
                        .padding([8, 10])
                        .style(move |_t: &iced::Theme, status: button::Status| {
                            let hovered = matches!(
                                status,
                                button::Status::Hovered | button::Status::Pressed
                            );
                            button::Style {
                                background: Some(Background::Color(if active {
                                    accent_soft
                                } else if hovered {
                                    surface_hover
                                } else {
                                    surface_elevated
                                })),
                                text_color: if active { accent } else { text_primary },
                                border: Border {
                                    color: if active || hovered {
                                        accent
                                    } else {
                                        border_subtle
                                    },
                                    width: if active { 1.5 } else { 1.0 },
                                    radius: 6.0.into(),
                                },
                                ..Default::default()
                            }
                        })
                        .on_press(UiMessage::SettingsAiMcpSelectTool {
                            name: tool.name.clone(),
                            prompt_arg: tool.suggested_prompt_arg.clone(),
                        }),
                );
            }
            mcp_col = mcp_col.push(tools_list);
        }

        let effective_prompt_arg = ai.effective_mcp_prompt_arg();
        let tool_name_field = column![
            text(ai_mcp_tool_name_label(lang))
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            text_input(ai_mcp_tool_name_placeholder(lang), &ai.mcp_tool_name)
                .on_input(UiMessage::SettingsAiMcpToolNameChanged)
                .padding([7, 10])
                .size(12.5)
                .width(Length::Fill)
                .style(theme::form_input),
        ]
        .spacing(5)
        .width(Length::Fill);

        let prompt_arg_field = column![
            text(ai_mcp_prompt_arg_label(lang))
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            text_input("prompt", &effective_prompt_arg)
                .on_input(UiMessage::SettingsAiMcpPromptArgChanged)
                .padding([7, 10])
                .size(12.5)
                .width(Length::Fill)
                .style(theme::form_input),
        ]
        .spacing(5)
        .width(Length::Fill);

        let mcp_fields_layout: Element<'a, UiMessage> = if content_w < 380.0 {
            column![tool_name_field, prompt_arg_field]
                .spacing(8)
                .width(Length::Fill)
                .into()
        } else {
            row![tool_name_field, prompt_arg_field]
                .spacing(10)
                .width(Length::Fill)
                .into()
        };

        mcp_col = mcp_col
            .push(rule::horizontal(1).style(theme::subtle_rule))
            .push(mcp_fields_layout);

        let mcp_card = container(mcp_col)
            .padding([14, 16])
            .width(Length::Fill)
            .style(theme::card);

        provider_config_cards.push(mcp_card.into());
        provider_config_cards.push(build_api_key_card(
            modal,
            provider,
            saved_key,
            ai_mcp_bearer_title(lang).to_string(),
            p,
            lang,
        ));
    } else {
        // HTTP Cloud & Local API
        if provider == AiProviderKind::Cloudflare {
            let cf_ready = ai.cloudflare_endpoint_ready();
            let cf_status: Element<'a, UiMessage> = if cf_ready {
                let ok_color = p.success;
                let ok_bg = Color { a: 0.13, ..ok_color };
                container(
                    row![
                        icons::icon(icons::check(), 11.5, ok_color),
                        text(ai_cli_ready_short(lang))
                            .size(10.5)
                            .font(theme::font_semibold())
                            .color(ok_color),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding([2, 7])
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(ok_bg)),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: 4.0.into(),
                    },
                    ..Default::default()
                })
                .into()
            } else {
                shortcut_warning_badge(ai_cloudflare_missing_id_label(lang).to_string(), p)
            };

            let cf_card = container(
                column![
                    row![
                        icons::icon(icons::sparkles(), 15.0, p.accent_primary),
                        text("Cloudflare Account ID")
                            .size(13)
                            .font(theme::font_semibold())
                            .color(p.text_primary),
                        space::horizontal(),
                        cf_status,
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                    text_input(
                        ai_cloudflare_account_placeholder(lang),
                        &ai.cloudflare_account_id,
                    )
                    .on_input(UiMessage::SettingsAiCloudflareAccountIdChanged)
                    .padding([7, 10])
                    .size(12.5)
                    .width(Length::Fill)
                    .style(theme::form_input),
                    text(ai_cloudflare_account_hint(lang))
                        .size(11)
                        .color(p.text_secondary)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                    container(
                        text(format!("Endpoint: {effective_base_url}"))
                            .size(11)
                            .font(theme::font_mono())
                            .color(if cf_ready { p.success } else { p.text_muted })
                            .wrapping(text::Wrapping::WordOrGlyph),
                    )
                    .padding([5, 8])
                    .width(Length::Fill)
                    .style(theme::subtle_card),
                ]
                .spacing(8)
                .width(Length::Fill),
            )
            .padding([14, 16])
            .width(Length::Fill)
            .style(theme::card);

            provider_config_cards.push(cf_card.into());
        }

        let key_card_title = if provider == AiProviderKind::Cloudflare {
            ai_cloudflare_token_title(lang).to_string()
        } else {
            format!("API Key · {}", provider.display_name())
        };

        provider_config_cards.push(build_api_key_card(
            modal,
            provider,
            saved_key,
            key_card_title,
            p,
            lang,
        ));

        let http_model_picker = build_dynamic_model_picker(
            modal,
            provider,
            &effective_model,
            "Model",
            provider.default_model(),
            false,
            p,
            lang,
        );

        let mut base_url_caption_row = row![
            text(format!(
                "{}: {}",
                default_label(lang),
                provider.default_base_url()
            ))
            .size(11)
            .font(theme::font_mono())
            .color(p.text_muted)
            .width(Length::Fill)
            .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        if effective_base_url != provider.default_base_url() {
            base_url_caption_row = base_url_caption_row.push(
                button(text(s.reset).size(11))
                    .padding([3, 8])
                    .style(theme::ghost_button)
                    .on_press(UiMessage::SettingsAiBaseUrlChanged(String::new())),
            );
        }

        let model_url_card = container(
            column![
                http_model_picker,
                rule::horizontal(1).style(theme::subtle_rule),
                column![
                    text("Base URL")
                        .size(12.5)
                        .font(theme::font_semibold())
                        .color(p.text_primary),
                    text_input(provider.default_base_url(), &effective_base_url)
                        .on_input(UiMessage::SettingsAiBaseUrlChanged)
                        .padding([7, 10])
                        .size(12.5)
                        .width(Length::Fill)
                        .style(theme::form_input),
                    base_url_caption_row,
                ]
                .spacing(6)
                .width(Length::Fill),
            ]
            .spacing(12)
            .width(Length::Fill),
        )
        .padding([14, 16])
        .width(Length::Fill)
        .style(theme::card);

        provider_config_cards.push(model_url_card.into());
    }

    // 5. Response & Context Card
    let lang_pills: Vec<Element<'a, UiMessage>> = AiResponseLanguage::ALL
        .iter()
        .copied()
        .map(|rl| {
            let active = ai.response_language == rl;
            button(
                text(rl.label())
                    .size(11.5)
                    .font(if active {
                        theme::font_semibold()
                    } else {
                        theme::active_ui_font()
                    })
                    .shaping(text::Shaping::Advanced),
            )
            .padding([5, 11])
            .style(theme::filter_pill_button(active))
            .on_press(UiMessage::SettingsAiResponseLangChanged(rl))
            .into()
        })
        .collect();

    let ctx_chips: Vec<Element<'a, UiMessage>> = [15usize, 30, 50, 80]
        .into_iter()
        .map(|count| {
            let active = ai.max_context_messages == count;
            button(
                text(format!("{count}"))
                    .size(11.5)
                    .font(if active {
                        theme::font_semibold()
                    } else {
                        theme::active_ui_font()
                    }),
            )
            .padding([5, 11])
            .style(theme::filter_pill_button(active))
            .on_press(UiMessage::SettingsAiMaxContextChanged(count))
            .into()
        })
        .collect();

    let mut response_col = column![
        setting_row(
            ai_response_lang_label(lang),
            None,
            Row::with_children(lang_pills)
                .spacing(6)
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(6),
            p,
        ),
        rule::horizontal(1).style(theme::subtle_rule),
    ]
    .spacing(12)
    .width(Length::Fill);

    // Show Temperature slider for HTTP API providers
    if !provider.is_cli() && !provider.is_mcp() && !provider.is_gemini_web() {
        let slider_w = if content_w < 410.0 {
            Length::Fixed(130.0)
        } else {
            Length::Fixed(180.0)
        };
        let clamped_temp = ai.temperature.clamp(0.0, 1.2);
        let temp_control = row![
            slider(
                0.0_f32..=1.2_f32,
                clamped_temp,
                UiMessage::SettingsAiTemperatureChanged,
            )
            .step(0.1_f32)
            .width(slider_w),
            container(
                text(format!("{:.1}", ai.temperature))
                    .size(12)
                    .font(theme::font_mono())
                    .color(p.text_primary),
            )
            .width(Length::Fixed(38.0))
            .center_x(Length::Fixed(38.0))
            .padding([3, 4])
            .style(theme::muted_badge),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        response_col = response_col
            .push(setting_row(
                ai_temperature_label(lang),
                Some(ai_temperature_hint(lang)),
                temp_control,
                p,
            ))
            .push(rule::horizontal(1).style(theme::subtle_rule));
    }

    response_col = response_col
        .push(setting_row(
            ai_context_label(lang),
            Some(ai_context_hint(lang)),
            Row::with_children(ctx_chips)
                .spacing(6)
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(6),
            p,
        ))
        .push(rule::horizontal(1).style(theme::subtle_rule))
        .push(
            column![
                text(ai_system_prompt_label(lang))
                    .size(12.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
                text_input(ai_system_prompt_placeholder(lang), &ai.system_prompt)
                    .on_input(UiMessage::SettingsAiSystemPromptChanged)
                    .padding([7, 10])
                    .size(12.5)
                    .width(Length::Fill)
                    .style(theme::form_input),
            ]
            .spacing(6)
            .width(Length::Fill),
        );

    let response_card = container(response_col)
        .padding([14, 16])
        .width(Length::Fill)
        .style(theme::card);

    // 6. Test Connection Card
    let mut test_btn = button(
        row![
            icons::icon(icons::sparkles(), 14.0, p.text_on_accent),
            text(if modal.ai_testing {
                ai_testing_label(lang)
            } else {
                ai_test_connection_label(lang)
            })
            .size(12)
            .font(theme::font_semibold()),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 14])
    .style(theme::primary_button);

    if !modal.ai_testing {
        test_btn = test_btn.on_press(UiMessage::SettingsAiTestConnection);
    }

    let mut test_col = column![
        row![
            column![
                text(ai_test_section_title(lang))
                    .size(13)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
                text(ai_test_section_hint(lang))
                    .size(11.5)
                    .color(p.text_secondary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(2)
            .width(Length::Fill),
            test_btn,
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    ]
    .spacing(10)
    .width(Length::Fill);

    if let Some(res) = &modal.ai_test_result {
        let banner: Element<'a, UiMessage> = match res {
            Ok(msg) => {
                let ok_color = p.success;
                let ok_bg = Color { a: 0.12, ..ok_color };
                let ok_border = Color { a: 0.55, ..ok_color };
                container(
                    row![
                        icons::icon(icons::check(), 15.0, ok_color),
                        text(msg)
                            .size(12)
                            .color(ok_color)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([9, 12])
                .width(Length::Fill)
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(ok_bg)),
                    border: Border {
                        color: ok_border,
                        width: 1.0,
                        radius: 6.0.into(),
                    },
                    ..Default::default()
                })
                .into()
            }
            Err(err) => container(
                row![
                    icons::icon(icons::alert(), 15.0, p.danger),
                    text(err)
                        .size(12)
                        .color(p.danger)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([9, 12])
            .width(Length::Fill)
            .style(theme::danger_banner)
            .into(),
        };
        test_col = test_col.push(banner);
    }

    let test_card = container(test_col)
        .padding([14, 16])
        .width(Length::Fill)
        .style(theme::card);

    let mcp_server_heading = row![
        icons::icon(icons::plug(), 16.0, p.accent_primary),
        section_heading(mcp_server_section_heading(lang), p),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mcp_server_card = build_mcp_server_card(state, modal, p, lang, content_w);

    let mut out = column![heading_row, enable_card, provider_card]
        .spacing(14)
        .width(Length::Fill);

    for card in provider_config_cards {
        out = out.push(card);
    }

    out.push(response_card)
        .push(test_card)
        .push(rule::horizontal(1).style(theme::subtle_rule))
        .push(mcp_server_heading)
        .push(mcp_server_card)
        .into()
}

fn build_mcp_server_card<'a>(
    state: &'a NativeAppState,
    modal: &'a SettingsModalState,
    p: &ChatworkPalette,
    lang: Language,
    content_w: f32,
) -> Element<'a, UiMessage> {
    let cfg = &state.config.mcp_server;
    let active_port = state.mcp_server_bound_port.unwrap_or(cfg.port);

    let status_pill: Element<'a, UiMessage> = if state.mcp_server_running {
        let ok_color = p.success;
        let ok_bg = Color { a: 0.14, ..ok_color };
        let ok_border = Color { a: 0.55, ..ok_color };
        container(
            text(mcp_server_running_pill(lang, active_port))
                .size(11)
                .font(theme::font_semibold())
                .color(ok_color)
                .shaping(text::Shaping::Advanced),
        )
        .padding([3, 9])
        .style(move |_t: &iced::Theme| container::Style {
            background: Some(Background::Color(ok_bg)),
            border: Border {
                color: ok_border,
                width: 1.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        })
        .into()
    } else {
        container(
            text(mcp_server_stopped_pill(lang))
                .size(11)
                .color(p.text_muted)
                .shaping(text::Shaping::Advanced),
        )
        .padding([3, 9])
        .style(theme::muted_badge)
        .into()
    };

    let mut card_col = column![
        row![
            icons::icon(icons::plug(), 15.0, p.accent_primary),
            text(mcp_server_card_title(lang))
                .size(13)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
            status_pill,
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    ]
    .spacing(11)
    .width(Length::Fill);

    if let Some(err) = &state.mcp_server_error {
        card_col = card_col.push(
            container(
                row![
                    icons::icon(icons::alert(), 14.0, p.danger),
                    text(err)
                        .size(11.5)
                        .color(p.danger)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .padding([8, 11])
            .width(Length::Fill)
            .style(theme::danger_banner),
        );
    }

    // 1. Master Enable Toggle
    card_col = card_col
        .push(setting_row(
            mcp_server_enable_label(lang),
            Some(mcp_server_enable_hint(lang)),
            toggler(cfg.enabled)
                .on_toggle(UiMessage::SettingsMcpServerEnabledToggled)
                .size(18.0),
            p,
        ))
        .push(rule::horizontal(1).style(theme::subtle_rule));

    // 2. Port & Public HTTPS Tunnel URL Inputs
    let port_field = column![
        text(mcp_server_port_label(lang))
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
        text_input("3847", &modal.mcp_server_port_input)
            .on_input(UiMessage::SettingsMcpServerPortChanged)
            .padding([7, 10])
            .size(12.5)
            .width(Length::Fixed(110.0))
            .style(theme::form_input),
    ]
    .spacing(5);

    let public_url_field = column![
        text(mcp_server_public_url_label(lang))
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
        text_input(mcp_server_public_url_placeholder(lang), &cfg.public_base_url)
            .on_input(UiMessage::SettingsMcpServerPublicUrlChanged)
            .padding([7, 10])
            .size(12.5)
            .width(Length::Fill)
            .style(theme::form_input),
    ]
    .spacing(5)
    .width(Length::Fill);

    let endpoint_inputs: Element<'a, UiMessage> = if content_w < 390.0 {
        column![port_field, public_url_field]
            .spacing(8)
            .width(Length::Fill)
            .into()
    } else {
        row![port_field, public_url_field]
            .spacing(10)
            .align_y(Alignment::Start)
            .width(Length::Fill)
            .into()
    };

    let masked_url_box = container(
        row![
            icons::icon(icons::key(), 12.5, p.text_muted),
            text(cfg.masked_connector_url())
                .size(11)
                .font(theme::font_mono())
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([6, 9])
    .width(Length::Fill)
    .style(theme::subtle_card);

    card_col = card_col
        .push(endpoint_inputs)
        .push(masked_url_box)
        .push(rule::horizontal(1).style(theme::subtle_rule));

    // 3. Security Toggle (Read-only + Draft by default)
    card_col = card_col
        .push(setting_row(
            mcp_server_write_tools_label(lang),
            Some(mcp_server_write_tools_hint(lang)),
            toggler(cfg.allow_write_tools)
                .on_toggle(UiMessage::SettingsMcpServerWriteToolsToggled)
                .size(18.0),
            p,
        ))
        .push(rule::horizontal(1).style(theme::subtle_rule));

    // 4. 1-Click Action Buttons (wrapping row)
    let copy_gemini_btn: Element<'a, UiMessage> = button(
        row![
            icons::icon(icons::copy(), 13.5, p.text_on_accent),
            text(mcp_server_copy_gemini_label(lang))
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_on_accent)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 13])
    .style(theme::primary_button)
    .on_press(UiMessage::SettingsMcpServerCopyGeminiUrl)
    .into();

    let copy_local_btn: Element<'a, UiMessage> = button(
        row![
            icons::icon(icons::copy(), 13.0, p.text_secondary),
            text(mcp_server_copy_local_label(lang))
                .size(11.5)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 11])
    .style(theme::secondary_button)
    .on_press(UiMessage::SettingsMcpServerCopyLocalUrl)
    .into();

    let rotate_key_btn: Element<'a, UiMessage> = button(
        row![
            icons::icon(icons::key(), 13.0, p.text_secondary),
            text(mcp_server_rotate_key_label(lang))
                .size(11.5)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 11])
    .style(theme::secondary_button)
    .on_press(UiMessage::SettingsMcpServerRotateKey)
    .into();

    let actions_row = Row::with_children(vec![copy_gemini_btn, copy_local_btn, rotate_key_btn])
        .spacing(8)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(7);

    // 5. Compact 3-Step Setup Hint Card
    let (step1, step2, step3) = mcp_server_setup_steps(lang, active_port);
    let setup_hint_card = container(
        column![
            row![
                icons::icon(icons::info_box(), 13.5, p.accent_primary),
                text(mcp_server_setup_title(lang))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            text(step1)
                .size(11)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
            text(step2)
                .size(11)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
            text(step3)
                .size(11)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4)
        .width(Length::Fill),
    )
    .padding([10, 12])
    .width(Length::Fill)
    .style(theme::subtle_card);

    card_col = card_col.push(actions_row).push(setup_hint_card);

    container(card_col)
        .padding([14, 16])
        .width(Length::Fill)
        .style(theme::card)
        .into()
}

// =============================================================================
// Tab 7: Plugins & Modules (External Plugins + Built-in Native Modules + SDK)
// =============================================================================

fn plugins_section<'a>(
    state: &'a NativeAppState,
    modal: &'a SettingsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let external_count = state
        .loaded_plugins
        .iter()
        .filter(|pl| !pl.is_builtin_module)
        .count();
    let builtin_count = state
        .loaded_plugins
        .iter()
        .filter(|pl| pl.is_builtin_module)
        .count();
    let effective_theme_id = state.effective_theme_id();

    let heading_row = row![
        icons::icon(icons::plug(), 16.5, p.accent_primary),
        section_heading(plugins_section_title(lang), p),
        space::horizontal(),
        container(
            text(plugins_count_badge_label(lang, external_count, builtin_count))
                .size(11)
                .font(theme::font_semibold())
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .padding([3, 9])
        .style(theme::muted_badge),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let toolbar = Row::with_children(vec![
        button(
            row![
                icons::icon(icons::sparkles(), 13.0, p.text_on_accent),
                text(plugins_scaffold_btn_label(lang))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(p.text_on_accent)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(theme::primary_button)
        .on_press(UiMessage::ScaffoldSamplePlugin)
        .into(),
        button(
            row![
                icons::icon(icons::upload(), 13.0, p.text_secondary),
                text(plugins_import_file_btn_label(lang))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .style(theme::secondary_button)
        .on_press(UiMessage::ImportPluginFile)
        .into(),
        button(
            row![
                icons::icon(icons::folder_plus(), 13.0, p.text_secondary),
                text(plugins_import_folder_btn_label(lang))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .style(theme::secondary_button)
        .on_press(UiMessage::ImportPluginFolder)
        .into(),
        button(
            row![
                icons::icon(icons::refresh(), 13.0, p.text_secondary),
                text(plugins_reload_btn_label(lang))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .style(theme::secondary_button)
        .on_press(UiMessage::ReloadPlugins)
        .into(),
        button(
            row![
                icons::icon(icons::folder_open(), 13.0, p.text_secondary),
                text(plugins_open_folder_btn_label(lang))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .style(theme::secondary_button)
        .on_press(UiMessage::OpenPluginsFolder)
        .into(),
    ])
    .spacing(6)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let plugins_path_text = format!("{}", plugins_dir().display());
    let header_card = container(
        column![
            text(plugins_section_hint(lang))
                .size(11.5)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
            text(plugins_path_text)
                .size(10.5)
                .font(theme::font_mono())
                .color(p.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph),
            toolbar,
        ]
        .spacing(9)
        .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card);

    let security_card = container(setting_row(
        plugins_allow_scripts_label(lang),
        Some(plugins_allow_scripts_hint(lang)),
        toggler(state.config.allow_plugin_scripts)
            .on_toggle(UiMessage::ToggleAllowPluginScripts)
            .size(18.0),
        p,
    ))
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card);

    let mut out = column![heading_row, header_card, security_card]
        .spacing(12)
        .width(Length::Fill);

    if let Some(status) = &modal.plugin_status {
        let banner: Element<'a, UiMessage> = match status {
            Ok(msg) => {
                let ok_color = p.success;
                let ok_bg = Color { a: 0.12, ..ok_color };
                let ok_border = Color { a: 0.55, ..ok_color };
                container(
                    row![
                        icons::icon(icons::check(), 14.0, ok_color),
                        text(msg)
                            .size(11.5)
                            .color(ok_color)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center),
                )
                .padding([8, 12])
                .width(Length::Fill)
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(ok_bg)),
                    border: Border {
                        color: ok_border,
                        width: 1.0,
                        radius: 6.0.into(),
                    },
                    ..Default::default()
                })
                .into()
            }
            Err(err) => container(
                row![
                    icons::icon(icons::alert(), 14.0, p.danger),
                    text(err)
                        .size(11.5)
                        .color(p.danger)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .padding([8, 12])
            .width(Length::Fill)
            .style(theme::danger_banner)
            .into(),
        };
        out = out.push(banner);
    }

    if !state.plugin_errors.is_empty() {
        let warn = p.warning;
        let warn_bg = Color { a: 0.12, ..warn };
        let warn_border = Color { a: 0.55, ..warn };
        let mut err_col = column![
            row![
                icons::icon(icons::alert(), 13.5, warn),
                text(plugins_errors_heading(lang, state.plugin_errors.len()))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(warn)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .spacing(3)
        .width(Length::Fill);

        for line in state.plugin_errors.iter().take(5) {
            err_col = err_col.push(
                text(format!("• {line}"))
                    .size(10.5)
                    .color(p.text_secondary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            );
        }
        if state.plugin_errors.len() > 5 {
            err_col = err_col.push(
                text(format!("… +{}", state.plugin_errors.len() - 5))
                    .size(10.5)
                    .color(p.text_muted),
            );
        }

        out = out.push(
            container(err_col)
                .padding([9, 12])
                .width(Length::Fill)
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(warn_bg)),
                    border: Border {
                        color: warn_border,
                        width: 1.0,
                        radius: 6.0.into(),
                    },
                    ..Default::default()
                }),
        );
    }

    if state.loaded_plugins.is_empty() {
        out = out.push(
            container(
                text(plugins_empty_hint(lang))
                    .size(12)
                    .color(p.text_secondary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([12, 14])
            .width(Length::Fill)
            .style(theme::subtle_card),
        );
    } else {
        let mut list = column![].spacing(8).width(Length::Fill);
        for plugin in &state.loaded_plugins {
            let enabled = state.is_plugin_enabled(&plugin.id);
            list = list.push(loaded_plugin_card(
                plugin,
                enabled,
                state.config.allow_plugin_scripts,
                &effective_theme_id,
                p,
                s,
                lang,
            ));
        }
        out = out.push(list);
    }

    // Concise SDK Guide Footer Card
    let sdk_footer = container(
        column![
            row![
                icons::icon(icons::code(), 14.0, p.accent_primary),
                text(plugins_sdk_footer_title(lang))
                    .size(12)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            text(plugins_sdk_footer_body(lang))
                .size(11)
                .color(p.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
            Row::with_children(vec![
                container(
                    text("plugins/sample-plugin-template/")
                        .size(10.5)
                        .font(theme::font_mono())
                        .color(p.text_secondary),
                )
                .padding([2, 7])
                .style(theme::muted_badge)
                .into(),
                container(
                    text("docs/PLUGIN_SDK.md")
                        .size(10.5)
                        .font(theme::font_mono())
                        .color(p.text_secondary),
                )
                .padding([2, 7])
                .style(theme::muted_badge)
                .into(),
                container(
                    text("src/plugins/sample_module.rs")
                        .size(10.5)
                        .font(theme::font_mono())
                        .color(p.text_secondary),
                )
                .padding([2, 7])
                .style(theme::muted_badge)
                .into(),
            ])
            .spacing(6)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(5),
        ]
        .spacing(6)
        .width(Length::Fill),
    )
    .padding([11, 14])
    .width(Length::Fill)
    .style(theme::subtle_card);

    out.push(sdk_footer).into()
}

fn loaded_plugin_card<'a>(
    plugin: &'a LoadedPlugin,
    enabled: bool,
    allow_scripts: bool,
    effective_theme_id: &str,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let toggle_id = plugin.id.clone();

    let mut header_left = row![
        text(&plugin.name)
            .size(13)
            .font(theme::font_semibold())
            .color(if enabled {
                p.text_primary
            } else {
                p.text_muted
            })
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if !plugin.version.trim().is_empty() {
        let ver = plugin.version.trim();
        let ver_text = if ver.starts_with('v') || ver.starts_with('V') {
            ver.to_string()
        } else {
            format!("v{ver}")
        };
        header_left = header_left.push(
            container(
                text(ver_text)
                    .size(10)
                    .font(theme::font_mono())
                    .color(p.text_secondary),
            )
            .padding([2, 6])
            .style(theme::muted_badge),
        );
    }

    let source_badge: Element<'a, UiMessage> = if plugin.is_builtin_module {
        container(
            text(plugins_native_module_badge(lang))
                .size(10)
                .font(theme::font_semibold())
                .shaping(text::Shaping::Advanced),
        )
        .padding([2, 7])
        .style(theme::ai_badge)
        .into()
    } else {
        container(
            text(plugins_external_badge(lang))
                .size(10)
                .font(theme::font_semibold())
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .padding([2, 7])
        .style(theme::muted_badge)
        .into()
    };

    header_left = header_left.push(source_badge);

    let top_row = row![
        container(header_left).width(Length::Fill),
        toggler(enabled)
            .on_toggle(move |_| UiMessage::TogglePluginEnabled(toggle_id.clone()))
            .size(17.0),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let mut card_col = column![
        top_row,
        text(format_loaded_plugin_meta(plugin))
            .size(10.5)
            .color(p.text_muted)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(6)
    .width(Length::Fill);

    if !plugin.description.trim().is_empty() {
        card_col = card_col.push(
            text(&plugin.description)
                .size(11.5)
                .color(if enabled {
                    p.text_secondary
                } else {
                    p.text_muted
                })
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        );
    }

    // Capability pills + Slash command pills
    let mut pills: Vec<Element<'a, UiMessage>> = Vec::new();
    for cap in plugin.capability_labels() {
        if cap == "Script" && !allow_scripts {
            let warn = p.warning;
            let warn_bg = Color { a: 0.14, ..warn };
            let warn_border = Color { a: 0.55, ..warn };
            pills.push(
                container(
                    text("Script")
                        .size(10)
                        .font(theme::font_semibold())
                        .color(warn),
                )
                .padding([2, 7])
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(warn_bg)),
                    border: Border {
                        color: warn_border,
                        width: 1.0,
                        radius: 4.0.into(),
                    },
                    ..Default::default()
                })
                .into(),
            );
        } else {
            pills.push(
                container(
                    text(cap)
                        .size(10)
                        .font(theme::font_semibold())
                        .color(p.text_secondary),
                )
                .padding([2, 7])
                .style(theme::muted_badge)
                .into(),
            );
        }
    }

    for act in &plugin.composer_actions {
        if let Some(cmd) = &act.slash_command {
            let accent = p.accent_primary;
            let accent_bg = p.accent_soft;
            pills.push(
                container(
                    text(cmd)
                        .size(10)
                        .font(theme::font_mono())
                        .color(accent),
                )
                .padding([2, 7])
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(accent_bg)),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: 4.0.into(),
                    },
                    ..Default::default()
                })
                .into(),
            );
        }
    }

    if !pills.is_empty() {
        card_col = card_col.push(
            Row::with_children(pills)
                .spacing(5)
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(5),
        );
    }

    // Bottom actions: quick Apply Theme (when bundled & enabled) + Delete (external only)
    let mut actions: Vec<Element<'a, UiMessage>> = Vec::new();
    if enabled {
        if let Some(bundled_theme) = &plugin.theme {
            if effective_theme_id == bundled_theme.id {
                let ok_color = p.success;
                let ok_bg = Color { a: 0.14, ..ok_color };
                actions.push(
                    container(
                        row![
                            icons::icon(icons::check(), 11.5, ok_color),
                            text(theme_active_pill_label(lang))
                                .size(11)
                                .font(theme::font_semibold())
                                .color(ok_color),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                    .padding([4, 9])
                    .style(move |_t: &iced::Theme| container::Style {
                        background: Some(Background::Color(ok_bg)),
                        border: Border {
                            color: Color::TRANSPARENT,
                            width: 0.0,
                            radius: 5.0.into(),
                        },
                        ..Default::default()
                    })
                    .into(),
                );
            } else {
                actions.push(
                    button(
                        row![
                            icons::icon(icons::sparkles(), 12.0, p.text_on_accent),
                            text(plugins_apply_theme_btn_label(lang))
                                .size(11)
                                .font(theme::font_semibold())
                                .color(p.text_on_accent)
                                .shaping(text::Shaping::Advanced),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    )
                    .padding([5, 10])
                    .style(theme::primary_button)
                    .on_press(UiMessage::SelectThemePreset(bundled_theme.id.clone()))
                    .into(),
                );
            }
        }
    }

    if !plugin.is_builtin_module {
        actions.push(
            button(
                row![
                    icons::icon(icons::trash(), 12.0, p.danger),
                    text(s.delete)
                        .size(11)
                        .font(theme::font_semibold())
                        .color(p.danger),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([5, 9])
            .style(theme::secondary_button)
            .on_press(UiMessage::DeletePlugin(plugin.id.clone()))
            .into(),
        );
    }

    if !actions.is_empty() {
        card_col = card_col.push(
            Row::with_children(actions)
                .spacing(6)
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(6),
        );
    }

    container(card_col)
        .padding([12, 14])
        .width(Length::Fill)
        .style(if enabled {
            theme::card
        } else {
            theme::subtle_card
        })
        .into()
}

fn format_loaded_plugin_meta(plugin: &LoadedPlugin) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !plugin.author.trim().is_empty() {
        parts.push(plugin.author.trim().to_string());
    }
    parts.push(plugin.id.clone());
    parts.join(" · ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProviderBtnBadge {
    None,
    Ready,
    HasKey,
    Optional,
}

fn provider_supports_model_fetch(provider: AiProviderKind) -> bool {
    provider.is_gemini_web()
        || provider == AiProviderKind::AgyCli
        || (!provider.is_cli() && !provider.is_mcp())
}

#[allow(clippy::too_many_arguments)]
fn build_dynamic_model_picker<'a>(
    modal: &'a SettingsModalState,
    provider: AiProviderKind,
    effective_model: &str,
    label: &'static str,
    placeholder: &'static str,
    include_cli_default_chip: bool,
    p: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let supports_fetch = provider_supports_model_fetch(provider);
    let fetched = modal
        .ai_fetched_models
        .get(provider.id())
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut header_row = row![
        text(label)
            .size(12.5)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if !fetched.is_empty() {
        header_row = header_row.push(
            container(
                text(ai_fetched_models_count_label(lang, fetched.len()))
                    .size(10.5)
                    .color(p.text_secondary),
            )
            .padding([2, 7])
            .style(theme::muted_badge),
        );
    }

    let model_input = text_input(placeholder, effective_model)
        .on_input(UiMessage::SettingsAiModelChanged)
        .padding([7, 10])
        .size(12.5)
        .width(Length::Fill)
        .style(theme::form_input);

    let mut input_row = row![model_input]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    if supports_fetch {
        let mut fetch_btn = button(
            row![
                icons::icon(icons::refresh(), 12.5, p.text_primary),
                text(if modal.ai_models_loading {
                    ai_models_loading_short(lang)
                } else {
                    ai_fetch_models_label(lang)
                })
                .size(11.5)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .style(theme::secondary_button);

        if !modal.ai_models_loading {
            fetch_btn = fetch_btn.on_press(UiMessage::SettingsAiFetchModels);
        }

        input_row = input_row.push(fetch_btn);
    }

    let mut col = column![header_row, input_row]
        .spacing(7)
        .width(Length::Fill);

    if supports_fetch {
        if let Some(err) = &modal.ai_models_error {
            col = col.push(
                container(
                    row![
                        icons::icon(icons::alert(), 13.5, p.danger),
                        text(err)
                            .size(11.5)
                            .color(p.danger)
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
    }

    let mut chips: Vec<Element<'a, UiMessage>> = Vec::new();
    if include_cli_default_chip {
        let active = effective_model.trim().is_empty();
        chips.push(
            button(
                text(ai_cli_default_chip_label(lang))
                    .size(11)
                    .font(if active {
                        theme::font_semibold()
                    } else {
                        theme::active_ui_font()
                    })
                    .color(if active {
                        p.text_on_accent
                    } else {
                        p.text_secondary
                    })
                    .shaping(text::Shaping::Advanced),
            )
            .padding([4, 9])
            .style(theme::filter_pill_button(active))
            .on_press(UiMessage::SettingsAiModelChanged(String::new()))
            .into(),
        );
    }

    for model_id in fetched {
        let active = effective_model.trim() == model_id.as_str();
        chips.push(
            button(
                text(model_id)
                    .size(11)
                    .font(theme::font_mono())
                    .color(if active {
                        p.text_on_accent
                    } else {
                        p.text_secondary
                    }),
            )
            .padding([4, 9])
            .style(theme::filter_pill_button(active))
            .on_press(UiMessage::SettingsAiModelChanged(model_id.clone()))
            .into(),
        );
    }

    if !chips.is_empty() {
        col = col.push(
            Row::with_children(chips)
                .spacing(6)
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(6),
        );
    }

    if supports_fetch && fetched.is_empty() {
        let hint = if modal.ai_models_loading {
            ai_models_loading_hint(lang)
        } else {
            ai_fetch_models_empty_hint(lang)
        };
        col = col.push(
            text(hint)
                .size(11)
                .color(p.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        );
    }

    col.into()
}

fn provider_selector_btn<'a>(
    kind: AiProviderKind,
    active: bool,
    badge: ProviderBtnBadge,
    p: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let accent = p.accent_primary;
    let accent_soft = p.accent_soft;
    let surface_elevated = p.surface_elevated;
    let surface_hover = p.surface_hover;
    let border_subtle = p.border_subtle;
    let text_primary = p.text_primary;

    let mut label_row = row![
        text(kind.display_name())
            .size(12)
            .font(if active {
                theme::font_semibold()
            } else {
                theme::active_ui_font()
            })
            .color(if active { accent } else { text_primary })
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    match badge {
        ProviderBtnBadge::Ready => {
            let ok_color = p.success;
            let ok_bg = Color { a: 0.14, ..ok_color };
            label_row = label_row.push(
                container(
                    row![
                        icons::icon(icons::check(), 10.0, ok_color),
                        text(ai_cli_ready_short(lang))
                            .size(9.5)
                            .font(theme::font_semibold())
                            .color(ok_color)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(3)
                    .align_y(Alignment::Center),
                )
                .padding([1, 5])
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(ok_bg)),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: 4.0.into(),
                    },
                    ..Default::default()
                }),
            );
        }
        ProviderBtnBadge::HasKey => {
            label_row = label_row.push(icons::icon(icons::check(), 11.5, p.success));
        }
        ProviderBtnBadge::Optional => {
            label_row = label_row.push(
                text(ai_optional_short(lang))
                    .size(10)
                    .color(p.text_muted),
            );
        }
        ProviderBtnBadge::None => {}
    }

    button(label_row)
        .padding([7, 11])
        .style(move |_t: &iced::Theme, status: button::Status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if active {
                    accent_soft
                } else if hovered {
                    surface_hover
                } else {
                    surface_elevated
                })),
                text_color: if active { accent } else { text_primary },
                border: Border {
                    color: if active || hovered {
                        accent
                    } else {
                        border_subtle
                    },
                    width: if active { 1.5 } else { 1.0 },
                    radius: 6.0.into(),
                },
                ..Default::default()
            }
        })
        .on_press(UiMessage::SettingsAiProviderChanged(kind))
        .into()
}

fn build_api_key_card<'a>(
    modal: &'a SettingsModalState,
    provider: AiProviderKind,
    saved_key: Option<&str>,
    title: String,
    p: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let key_status_row: Element<'a, UiMessage> = if let Some(k) = saved_key {
        let masked = crate::session::mask_api_key(k);
        let ok_color = p.success;
        let ok_bg = Color { a: 0.13, ..ok_color };
        let ok_border = Color { a: 0.55, ..ok_color };

        let saved_pill = container(
            row![
                icons::icon(icons::check(), 12.5, ok_color),
                text(ai_key_saved_label(lang, &masked))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(ok_color)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([4, 9])
        .style(move |_t: &iced::Theme| container::Style {
            background: Some(Background::Color(ok_bg)),
            border: Border {
                color: ok_border,
                width: 1.0,
                radius: 5.0.into(),
            },
            ..Default::default()
        });

        let clear_btn = button(
            row![
                icons::icon(icons::trash(), 12.5, p.danger),
                text(ai_clear_key_label(lang))
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(p.danger),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([5, 10])
        .style(theme::secondary_button)
        .on_press(UiMessage::SettingsAiClearApiKey);

        Row::with_children(vec![saved_pill.into(), clear_btn.into()])
            .spacing(8)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(6)
            .into()
    } else if !provider.requires_api_key() {
        container(
            row![
                icons::icon(icons::info_box(), 12.5, p.text_secondary),
                text(ai_key_optional_label(lang, provider.display_name()))
                    .size(11.5)
                    .color(p.text_secondary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([4, 9])
        .style(theme::muted_badge)
        .into()
    } else {
        shortcut_warning_badge(ai_key_missing_label(lang).to_string(), p)
    };

    let has_input_key = !modal.ai_api_key_input.trim().is_empty();
    let mut save_key_btn = button(
        row![
            icons::icon(icons::check(), 13.0, p.text_on_accent),
            text(ai_save_key_label(lang))
                .size(12)
                .font(theme::font_semibold()),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .style(theme::primary_button);

    if has_input_key {
        save_key_btn = save_key_btn.on_press(UiMessage::SettingsAiSaveApiKey);
    }

    let toggle_show_btn = button(
        text(if modal.ai_show_api_key {
            ai_hide_label(lang)
        } else {
            ai_show_label(lang)
        })
        .size(11.5)
        .color(p.text_primary),
    )
    .padding([6, 10])
    .style(theme::secondary_button)
    .on_press(UiMessage::SettingsAiToggleShowApiKey);

    let key_input = text_input(ai_key_placeholder(lang, provider), &modal.ai_api_key_input)
        .secure(!modal.ai_show_api_key)
        .on_input(UiMessage::SettingsAiApiKeyInputChanged)
        .on_submit(UiMessage::SettingsAiSaveApiKey)
        .padding([7, 10])
        .size(12.5)
        .width(Length::Fill)
        .style(theme::form_input);

    let key_input_row = row![key_input, toggle_show_btn, save_key_btn]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    container(
        column![
            row![
                icons::icon(icons::key(), 15.0, p.accent_primary),
                text(title)
                    .size(13)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
            key_status_row,
            key_input_row,
            text(ai_key_security_note(lang))
                .size(11)
                .color(p.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(9)
        .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card)
    .into()
}

// =============================================================================
// Tab 6: Account & Updates
// =============================================================================

fn account_and_updates_section<'a>(
    state: &'a NativeAppState,
    modal: &'a SettingsModalState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let form = &modal.profile_form;

    let profile_block: Element<'a, UiMessage> = if let Some(me) = &state.my_profile {
        let mut details = column![
            row![
                text(&me.name)
                    .size(15)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
                container(
                    text(format!("#{}", me.account_id))
                        .size(11)
                        .color(p.text_secondary)
                )
                .padding([2, 6])
                .style(theme::muted_badge),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(3)
        .width(Length::Fill);

        if !me.chatwork_id.is_empty() {
            details = details.push(
                text(format!("@{}", me.chatwork_id))
                    .size(12)
                    .font(theme::font_mono())
                    .color(p.text_secondary),
            );
        }
        let org_dept = match (me.organization_name.trim(), me.department.trim()) {
            ("", "") => String::new(),
            (o, "") => o.to_string(),
            ("", d) => d.to_string(),
            (o, d) => format!("{o} · {d}"),
        };
        if !org_dept.is_empty() {
            details = details.push(
                text(org_dept)
                    .size(12)
                    .color(p.text_muted)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            );
        }

        let edit_toggle_btn = button(
            row![
                icons::icon(
                    if form.editing {
                        icons::chevron_up()
                    } else {
                        icons::edit_pencil()
                    },
                    13.0,
                    p.text_primary,
                ),
                text(profile_edit_button_label(lang, form.editing))
                    .size(12)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(if form.editing {
            theme::ghost_button
        } else {
            theme::secondary_button
        })
        .on_press(UiMessage::MyProfileToggleEdit);

        let summary_row = row![
            avatar_widget(state, me.account_id, &me.name, &me.avatar_url, 46.0),
            details,
            edit_toggle_btn,
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        let mut profile_col = column![].spacing(10).width(Length::Fill);

        // Optional cover banner preview strip (56px rounded Cover + Linear filtering)
        let cover_url = form.cover_image_url.trim();
        if !cover_url.is_empty() {
            if let Some(cover_handle) = state.media_handle(cover_url) {
                profile_col = profile_col.push(
                    container(
                        image(cover_handle.clone())
                            .width(Length::Fill)
                            .height(Length::Fixed(56.0))
                            .content_fit(ContentFit::Cover)
                            .filter_method(image::FilterMethod::Linear)
                            .border_radius(6.0),
                    )
                    .width(Length::Fill)
                    .height(Length::Fixed(56.0))
                    .clip(true),
                );
            }
        }

        profile_col = profile_col.push(summary_row);

        // Inline Web-Parity Edit My Profile form when expanded
        if form.editing {
            profile_col = profile_col
                .push(rule::horizontal(1).style(theme::subtle_rule))
                .push(render_my_profile_editor(state, me, form, p, s, lang));
        }

        profile_col.into()
    } else {
        row![
            icons::icon(icons::user(), 24.0, p.text_muted),
            text(not_signed_in_label(lang))
                .size(13)
                .color(p.text_secondary),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
    };

    let (status_label, status_color) = match (&state.auth, &state.sync_status) {
        (AuthState::SessionExpired { .. }, _) => (s.login_session_expired, p.danger),
        (_, SyncStatus::Connected) => (s.connected, p.success),
        (_, SyncStatus::Connecting) => (s.connecting, p.accent_primary),
        (_, SyncStatus::Reconnecting { .. }) => (s.reconnecting, p.warning),
        (_, SyncStatus::Error(_)) => (s.offline, p.danger),
        (_, SyncStatus::Disconnected) => (s.offline, p.text_muted),
    };

    let active_host = if state.host_url.trim().is_empty() {
        state.config.chatwork_host.as_str()
    } else {
        state.host_url.as_str()
    };

    let is_kddi = active_host.contains("kddi.ne.jp");
    let host_picker = Row::with_children(vec![
        button(text(s.login_host_chatwork).size(12))
            .padding([6, 11])
            .style(theme::filter_pill_button(!is_kddi))
            .on_press(UiMessage::SelectAuthHost(CHATWORK_URL.to_string()))
            .into(),
        button(text(s.login_host_kddi).size(12))
            .padding([6, 11])
            .style(theme::filter_pill_button(is_kddi))
            .on_press(UiMessage::SelectAuthHost(KDDI_URL.to_string()))
            .into(),
    ])
    .spacing(8)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let account_actions = row![
        button(
            row![
                icons::icon(icons::refresh(), 14.0, p.text_primary),
                text(s.login_relogin).size(12).font(theme::font_semibold()),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 14])
        .style(theme::secondary_button)
        .on_press(UiMessage::StartLogin),
        button(
            row![
                icons::icon(icons::logout(), 14.0, theme::contrast_text_for(p.danger)),
                text(s.logout).size(12).font(theme::font_semibold()),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 14])
        .style(theme::danger_button)
        .on_press(UiMessage::LogoutRequested),
    ]
    .spacing(8);

    let account_card = container(
        column![
            profile_block,
            rule::horizontal(1).style(theme::subtle_rule),
            row![
                text(format!("{}: ", s.login_host_label))
                    .size(12)
                    .color(p.text_secondary),
                text(active_host)
                    .size(12)
                    .font(theme::font_mono())
                    .color(p.text_primary),
                space::horizontal(),
                text(status_label)
                    .size(11)
                    .font(theme::font_semibold())
                    .color(status_color),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
            host_picker,
            account_actions,
        ]
        .spacing(10)
        .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card);

    // Updates section (matching toolkit.js bottom section)
    let update_status_hint = match state.updater_status.phase {
        "available" => {
            if let Some(v) = &state.updater_status.version {
                format!("{} (v{v})", s.update_available)
            } else {
                s.update_available.to_string()
            }
        }
        "ready" => s.update_ready.to_string(),
        "downloading" => format!("{} ({}%)", s.update_downloading, state.updater_status.progress),
        "current" => s.update_up_to_date.to_string(),
        _ => format!("{}: v{APP_VERSION}", s.update_current_version),
    };

    let updates_card = container(
        column![
            row![
                icons::brand_icon(state.config.icon_variant().as_str(), 28.0),
                column![
                    text(format!("{APP_NAME} v{APP_VERSION}"))
                        .size(14)
                        .font(theme::font_semibold())
                        .color(p.text_primary),
                    text(update_status_hint)
                        .size(12)
                        .color(p.text_secondary)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(2)
                .width(Length::Fill),
                button(
                    row![
                        icons::icon(icons::refresh(), 14.0, p.text_on_accent),
                        text(s.check_updates).size(12).font(theme::font_semibold()),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([7, 14])
                .style(theme::primary_button)
                .on_press(UiMessage::OpenUpdateModal),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        ]
        .spacing(10)
        .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card);

    column![
        section_heading(s.profile, p),
        account_card,
        section_heading(s.update_title, p),
        updates_card,
    ]
    .spacing(14)
    .width(Length::Fill)
    .into()
}

fn render_my_profile_editor<'a>(
    state: &'a NativeAppState,
    me: &'a crate::ui::state::UserProfile,
    form: &'a MyProfileFormState,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let spin = state.animation_spin_radians();

    // Top bar: title + loading spinner + Refresh button
    let mut editor_top = row![
        text(profile_editor_subtitle(lang))
            .size(13)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if form.loading {
        editor_top = editor_top.push(
            row![
                icons::icon_rotated(icons::refresh(), 13.0, p.accent_primary, spin),
                text(s.loading)
                    .size(11)
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        );
    }

    let mut reload_icon_btn = button(if form.loading {
        icons::icon_rotated(icons::refresh(), 13.5, p.text_secondary, spin)
    } else {
        icons::icon(icons::refresh(), 13.5, p.text_secondary)
    })
    .padding(5)
    .style(theme::ghost_button);
    if !form.loading {
        reload_icon_btn = reload_icon_btn.on_press(UiMessage::MyProfileLoadRequested);
    }

    editor_top = editor_top.push(space::horizontal()).push(tooltip(
        reload_icon_btn,
        container(text(s.refresh).size(11))
            .padding([4, 8])
            .style(theme::tooltip_box),
        tooltip::Position::Top,
    ));

    // -------------------------------------------------------------------------
    // Avatar & Cover Upload Strip (no Delete button — matches live Chatwork Web)
    // -------------------------------------------------------------------------
    let avatar_btn_label = if form.uploading_avatar {
        profile_uploading_label(lang)
    } else {
        profile_change_avatar_label(lang)
    };
    let mut pick_avatar_btn = button(
        row![
            if form.uploading_avatar {
                icons::icon_rotated(icons::refresh(), 13.0, p.text_primary, spin)
            } else {
                icons::icon(icons::upload(), 13.0, p.text_primary)
            },
            text(avatar_btn_label)
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 10])
    .style(theme::secondary_button);
    if !form.uploading_avatar {
        pick_avatar_btn = pick_avatar_btn.on_press(UiMessage::MyProfilePickAvatar);
    }

    let avatar_strip = row![
        avatar_widget(state, me.account_id, &me.name, &me.avatar_url, 52.0),
        column![
            text(profile_avatar_title(lang))
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            text("JPG / PNG / GIF ≤ 5 MB")
                .size(11)
                .color(p.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        pick_avatar_btn,
        privacy_scope_pill(
            form.privacy.avatar,
            UiMessage::MyProfileAvatarPrivacyChanged(next_privacy_scope(form.privacy.avatar)),
            p,
            lang,
        ),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let cover_thumb: Element<'a, UiMessage> = {
        let cover_url = form.cover_image_url.trim();
        if !cover_url.is_empty() {
            if let Some(handle) = state.media_handle(cover_url) {
                container(
                    image(handle.clone())
                        .width(Length::Fixed(72.0))
                        .height(Length::Fixed(28.0))
                        .content_fit(ContentFit::Cover)
                        .filter_method(image::FilterMethod::Linear)
                        .border_radius(4.0),
                )
                .width(Length::Fixed(72.0))
                .height(Length::Fixed(28.0))
                .clip(true)
                .into()
            } else {
                cover_placeholder_thumb(p)
            }
        } else {
            cover_placeholder_thumb(p)
        }
    };

    let cover_btn_label = if form.uploading_cover {
        profile_uploading_label(lang)
    } else {
        profile_change_cover_label(lang)
    };
    let mut pick_cover_btn = button(
        row![
            if form.uploading_cover {
                icons::icon_rotated(icons::refresh(), 13.0, p.text_primary, spin)
            } else {
                icons::icon(icons::upload(), 13.0, p.text_primary)
            },
            text(cover_btn_label)
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 10])
    .style(theme::secondary_button);
    if !form.uploading_cover {
        pick_cover_btn = pick_cover_btn.on_press(UiMessage::MyProfilePickCover);
    }

    let cover_strip = row![
        cover_thumb,
        column![
            text(profile_cover_title(lang))
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            text("800×250 · ≤ 5 MB").size(11).color(p.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        pick_cover_btn,
        privacy_scope_pill(
            form.privacy.cover,
            UiMessage::MyProfileCoverPrivacyChanged(next_privacy_scope(form.privacy.cover)),
            p,
            lang,
        ),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let media_card = container(
        column![
            avatar_strip,
            rule::horizontal(1).style(theme::subtle_rule),
            cover_strip,
        ]
        .spacing(10)
        .width(Length::Fill),
    )
    .padding([10, 12])
    .width(Length::Fill)
    .style(theme::subtle_card);

    // -------------------------------------------------------------------------
    // Basic Info & Search
    // -------------------------------------------------------------------------
    let name_editable = form.is_editable("name");
    let name_len = form.name.chars().count();
    let name_row = profile_basic_field_row(
        profile_field_name_label(lang),
        true,
        &form.name,
        profile_field_name_placeholder(lang),
        ProfileField::Name,
        name_editable,
        Some((name_len, MAX_PROFILE_NAME_CHARS)),
        p,
        lang,
    );

    let cwid_editable = form.is_editable("cwid");
    let cwid_len = form.chatwork_id.chars().count();
    let mut cwid_input = text_input("example_id", &form.chatwork_id)
        .padding([6, 10])
        .size(12)
        .width(Length::Fill)
        .style(theme::form_input);
    if cwid_editable {
        cwid_input = cwid_input
            .on_input(|v| UiMessage::MyProfileFieldChanged(ProfileField::ChatworkId, v));
    }

    let can_check_cwid =
        cwid_editable && !form.checking_cwid && !form.chatwork_id.trim().is_empty();
    let mut check_cwid_btn = button(
        row![
            if form.checking_cwid {
                icons::icon_rotated(icons::refresh(), 12.5, p.text_primary, spin)
            } else {
                icons::icon(icons::search(), 12.5, p.text_primary)
            },
            text(profile_check_cwid_label(lang))
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 10])
    .style(theme::secondary_button);
    if can_check_cwid {
        check_cwid_btn = check_cwid_btn.on_press(UiMessage::MyProfileCheckChatworkId);
    }

    let mut cwid_header = row![
        text("Chatwork ID")
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_secondary),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    if !cwid_editable {
        cwid_header = cwid_header.push(profile_locked_badge(p, lang));
    }
    cwid_header = cwid_header.push(space::horizontal()).push(
        text(format!("{cwid_len}/{MAX_CHATWORK_ID_CHARS}"))
            .size(11)
            .color(if cwid_len > MAX_CHATWORK_ID_CHARS {
                p.danger
            } else {
                p.text_muted
            }),
    );

    let mut cwid_col = column![
        cwid_header,
        row![cwid_input, check_cwid_btn]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    ]
    .spacing(4)
    .width(Length::Fill);

    if let Some(available) = form.cwid_available {
        let (icon_h, color, msg) = if available {
            (
                icons::check(),
                p.success,
                profile_cwid_status_label(lang, true),
            )
        } else {
            (
                icons::alert(),
                p.danger,
                profile_cwid_status_label(lang, false),
            )
        };
        cwid_col = cwid_col.push(
            row![
                icons::icon(icon_h, 12.0, color),
                text(msg)
                    .size(11)
                    .font(theme::font_semibold())
                    .color(color)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        );
    }

    let allow_search_row = setting_row(
        profile_allow_search_label(lang),
        Some(profile_allow_search_hint(lang)),
        toggler(form.allow_search)
            .on_toggle(UiMessage::MyProfileAllowSearchToggled)
            .size(18),
        p,
    );

    // -------------------------------------------------------------------------
    // Organization & Work
    // -------------------------------------------------------------------------
    let org_section = column![
        profile_subsection_heading(profile_section_org_title(lang), p),
        profile_scoped_field_row(
            profile_field_org_label(lang),
            &form.organization_name,
            "",
            ProfileField::OrganizationName,
            ProfilePrivacyField::OrganizationName,
            form.privacy.organization_name,
            form.is_editable("orgname"),
            MAX_ORGANIZATION_NAME_CHARS,
            p,
            lang,
        ),
        profile_scoped_field_row(
            profile_field_dept_label(lang),
            &form.department,
            "",
            ProfileField::Department,
            ProfilePrivacyField::Department,
            form.privacy.department,
            form.is_editable("department"),
            MAX_PROFILE_FIELD_CHARS,
            p,
            lang,
        ),
        profile_scoped_field_row(
            profile_field_title_label(lang),
            &form.title,
            "",
            ProfileField::Title,
            ProfilePrivacyField::Title,
            form.privacy.title,
            form.is_editable("title"),
            MAX_PROFILE_FIELD_CHARS,
            p,
            lang,
        ),
    ]
    .spacing(8)
    .width(Length::Fill);

    // -------------------------------------------------------------------------
    // Contact & Links
    // -------------------------------------------------------------------------
    let contact_section = column![
        profile_subsection_heading(profile_section_contact_title(lang), p),
        profile_scoped_field_row(
            profile_field_address_label(lang),
            &form.address,
            "",
            ProfileField::Address,
            ProfilePrivacyField::Address,
            form.privacy.address,
            form.is_editable("address"),
            MAX_PROFILE_FIELD_CHARS,
            p,
            lang,
        ),
        profile_scoped_field_row(
            "URL",
            &form.url,
            "https://...",
            ProfileField::Url,
            ProfilePrivacyField::Url,
            form.privacy.url,
            form.is_editable("url"),
            MAX_PROFILE_FIELD_CHARS,
            p,
            lang,
        ),
        profile_scoped_field_row(
            "Email",
            &form.mail,
            "name@example.com",
            ProfileField::Mail,
            ProfilePrivacyField::Mail,
            form.privacy.mail,
            form.is_editable("email"),
            MAX_PROFILE_FIELD_CHARS,
            p,
            lang,
        ),
        profile_scoped_field_row(
            profile_field_tel_org_label(lang),
            &form.tel_organization,
            "",
            ProfileField::TelOrganization,
            ProfilePrivacyField::TelOrganization,
            form.privacy.tel_organization,
            form.is_editable("tel_organization"),
            MAX_PROFILE_FIELD_CHARS,
            p,
            lang,
        ),
        profile_scoped_field_row(
            profile_field_tel_ext_label(lang),
            &form.tel_extension,
            "",
            ProfileField::TelExtension,
            ProfilePrivacyField::TelExtension,
            form.privacy.tel_extension,
            form.is_editable("tel_extension"),
            MAX_PROFILE_FIELD_CHARS,
            p,
            lang,
        ),
        profile_scoped_field_row(
            profile_field_tel_mobile_label(lang),
            &form.tel_mobile,
            "",
            ProfileField::TelMobile,
            ProfilePrivacyField::TelMobile,
            form.privacy.tel_mobile,
            form.is_editable("tel_mobile"),
            MAX_PROFILE_FIELD_CHARS,
            p,
            lang,
        ),
    ]
    .spacing(8)
    .width(Length::Fill);

    // -------------------------------------------------------------------------
    // Social Accounts
    // -------------------------------------------------------------------------
    let social_section = column![
        profile_subsection_heading(profile_section_social_title(lang), p),
        profile_scoped_field_row(
            "Facebook",
            &form.facebook,
            "",
            ProfileField::Facebook,
            ProfilePrivacyField::Facebook,
            form.privacy.facebook,
            form.is_editable("facebook"),
            MAX_PROFILE_FIELD_CHARS,
            p,
            lang,
        ),
        profile_scoped_field_row(
            "Twitter / X",
            &form.twitter,
            "",
            ProfileField::Twitter,
            ProfilePrivacyField::Twitter,
            form.privacy.twitter,
            form.is_editable("twitter"),
            MAX_PROFILE_FIELD_CHARS,
            p,
            lang,
        ),
        profile_scoped_field_row(
            "Skype",
            &form.skype,
            "",
            ProfileField::Skype,
            ProfilePrivacyField::Skype,
            form.privacy.skype,
            form.is_editable("skype"),
            MAX_PROFILE_FIELD_CHARS,
            p,
            lang,
        ),
    ]
    .spacing(8)
    .width(Length::Fill);

    // -------------------------------------------------------------------------
    // Introduction / About
    // -------------------------------------------------------------------------
    let intro_editable = form.is_editable("introduction");
    let intro_len = state.my_profile_intro_editor.text().chars().count();
    let mut intro_header = row![
        text(profile_field_intro_label(lang))
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if !intro_editable {
        intro_header = intro_header.push(profile_locked_badge(p, lang));
    }

    intro_header = intro_header
        .push(space::horizontal())
        .push(
            text(format!("{intro_len}/{MAX_PROFILE_INTRODUCTION_CHARS}"))
                .size(11)
                .color(if intro_len > MAX_PROFILE_INTRODUCTION_CHARS {
                    p.danger
                } else {
                    p.text_muted
                }),
        )
        .push(privacy_scope_pill(
            form.privacy.introduction,
            UiMessage::MyProfilePrivacyChanged(
                ProfilePrivacyField::Introduction,
                next_privacy_scope(form.privacy.introduction),
            ),
            p,
            lang,
        ));

    let mut intro_editor = text_editor(&state.my_profile_intro_editor)
        .placeholder(profile_field_intro_placeholder(lang))
        .height(Length::Fixed(88.0))
        .padding(8)
        .size(13)
        .style(theme::composer_editor);
    if intro_editable {
        intro_editor = intro_editor.on_action(UiMessage::MyProfileIntroAction);
    }

    let intro_section = column![intro_header, intro_editor]
        .spacing(6)
        .width(Length::Fill);

    // -------------------------------------------------------------------------
    // Assemble form + Feedback banners + Action row
    // -------------------------------------------------------------------------
    let mut form_col = column![
        editor_top,
        media_card,
        profile_subsection_heading(profile_section_basic_title(lang), p),
        name_row,
        cwid_col,
        allow_search_row,
        rule::horizontal(1).style(theme::subtle_rule),
        org_section,
        rule::horizontal(1).style(theme::subtle_rule),
        contact_section,
        rule::horizontal(1).style(theme::subtle_rule),
        social_section,
        rule::horizontal(1).style(theme::subtle_rule),
        intro_section,
    ]
    .spacing(10)
    .width(Length::Fill);

    if let Some(err) = &form.error {
        form_col = form_col.push(
            container(
                row![
                    icons::icon(icons::alert(), 14.0, p.danger),
                    text(err.as_str())
                        .size(12)
                        .color(p.danger)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .padding([8, 10])
            .width(Length::Fill)
            .style(theme::danger_banner),
        );
    }

    if let Some(ok_msg) = &form.status {
        let ok_fg = p.success;
        let ok_bg = Color { a: 0.14, ..ok_fg };
        let ok_border = Color { a: 0.50, ..ok_fg };
        form_col = form_col.push(
            container(
                row![
                    icons::icon(icons::check(), 14.0, ok_fg),
                    text(ok_msg.as_str())
                        .size(12)
                        .font(theme::font_semibold())
                        .color(ok_fg)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .padding([8, 10])
            .width(Length::Fill)
            .style(move |_theme: &iced::Theme| container::Style {
                background: Some(Background::Color(ok_bg)),
                text_color: Some(ok_fg),
                border: Border {
                    color: ok_border,
                    width: 1.0,
                    radius: 6.0.into(),
                },
                ..Default::default()
            }),
        );
    }

    let can_save = !form.saving && !form.loading;
    let save_label = if form.saving {
        profile_saving_label(lang)
    } else {
        profile_save_button_label(lang)
    };
    let mut save_btn = button(
        row![
            if form.saving {
                icons::icon_rotated(icons::refresh(), 14.0, p.text_on_accent, spin)
            } else {
                icons::icon(icons::check(), 14.0, p.text_on_accent)
            },
            text(save_label)
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_on_accent)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 14])
    .style(theme::primary_button);
    if can_save {
        save_btn = save_btn.on_press(UiMessage::MyProfileSaveRequested);
    }

    let mut reload_btn = button(
        row![
            icons::icon(icons::refresh(), 13.0, p.text_primary),
            text(profile_reload_button_label(lang))
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([7, 12])
    .style(theme::secondary_button);
    if !form.loading {
        reload_btn = reload_btn.on_press(UiMessage::MyProfileLoadRequested);
    }

    let close_editor_btn = button(
        text(s.close)
            .size(12)
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced),
    )
    .padding([7, 12])
    .style(theme::ghost_button)
    .on_press(UiMessage::MyProfileToggleEdit);

    form_col = form_col.push(
        row![save_btn, reload_btn, space::horizontal(), close_editor_btn]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    );

    form_col.into()
}

fn cover_placeholder_thumb<'a>(p: &ChatworkPalette) -> Element<'a, UiMessage> {
    container(icons::icon(icons::image_file(), 14.0, p.text_muted))
        .width(Length::Fixed(72.0))
        .height(Length::Fixed(28.0))
        .center_x(Length::Fixed(72.0))
        .center_y(Length::Fixed(28.0))
        .style(theme::card)
        .into()
}

fn profile_subsection_heading<'a>(
    label: &'static str,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    text(label)
        .size(12)
        .font(theme::font_bold())
        .color(p.text_primary)
        .shaping(text::Shaping::Advanced)
        .into()
}

fn profile_locked_badge<'a>(p: &ChatworkPalette, lang: Language) -> Element<'a, UiMessage> {
    container(
        row![
            icons::icon(icons::lock(), 10.5, p.text_muted),
            text(profile_org_locked_label(lang))
                .size(10)
                .color(p.text_muted)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([1, 6])
    .style(theme::muted_badge)
    .into()
}

fn next_privacy_scope(scope: ProfilePrivacyScope) -> ProfilePrivacyScope {
    match scope {
        ProfilePrivacyScope::Public => ProfilePrivacyScope::Contact,
        ProfilePrivacyScope::Contact => ProfilePrivacyScope::Public,
    }
}

fn privacy_scope_label(lang: Language, scope: ProfilePrivacyScope) -> &'static str {
    match (lang, scope) {
        (Language::Vi, ProfilePrivacyScope::Public) => "Công khai",
        (Language::Vi, ProfilePrivacyScope::Contact) => "Chỉ danh bạ",
        (Language::Ja, ProfilePrivacyScope::Public) => "公開",
        (Language::Ja, ProfilePrivacyScope::Contact) => "コンタクトのみ",
        (Language::En, ProfilePrivacyScope::Public) => "Public",
        (Language::En, ProfilePrivacyScope::Contact) => "Contacts",
    }
}

fn privacy_scope_tooltip(lang: Language, scope: ProfilePrivacyScope) -> &'static str {
    match (lang, scope) {
        (Language::Vi, ProfilePrivacyScope::Public) => {
            "Đang công khai — nhấn để đổi sang Chỉ danh bạ"
        }
        (Language::Vi, ProfilePrivacyScope::Contact) => {
            "Chỉ hiển thị với danh bạ — nhấn để đổi sang Công khai"
        }
        (Language::Ja, ProfilePrivacyScope::Public) => {
            "公開中 — クリックでコンタクトのみに変更"
        }
        (Language::Ja, ProfilePrivacyScope::Contact) => {
            "コンタクトのみ — クリックで公開に変更"
        }
        (Language::En, ProfilePrivacyScope::Public) => {
            "Public — click to restrict to Contacts only"
        }
        (Language::En, ProfilePrivacyScope::Contact) => {
            "Contacts only — click to make Public"
        }
    }
}

fn privacy_scope_pill<'a>(
    scope: ProfilePrivacyScope,
    msg: UiMessage,
    p: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let is_public = scope == ProfilePrivacyScope::Public;
    let fg = if is_public {
        p.text_on_accent
    } else {
        p.text_secondary
    };
    tooltip(
        button(
            text(privacy_scope_label(lang, scope))
                .size(11)
                .font(if is_public {
                    theme::font_semibold()
                } else {
                    theme::active_ui_font()
                })
                .color(fg)
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 9])
        .style(theme::filter_pill_button(is_public))
        .on_press(msg),
        container(
            text(privacy_scope_tooltip(lang, scope))
                .size(11)
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Top,
    )
    .into()
}

#[allow(clippy::too_many_arguments)]
fn profile_basic_field_row<'a>(
    label: &'static str,
    required: bool,
    value: &'a str,
    placeholder: &'static str,
    field: ProfileField,
    editable: bool,
    limit: Option<(usize, usize)>,
    p: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let mut header = row![
        text(label)
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(5)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if required {
        header = header.push(text("*").size(12).font(theme::font_bold()).color(p.danger));
    }
    if !editable {
        header = header.push(profile_locked_badge(p, lang));
    }
    if let Some((cur, max)) = limit {
        header = header.push(space::horizontal()).push(
            text(format!("{cur}/{max}"))
                .size(11)
                .color(if cur > max { p.danger } else { p.text_muted }),
        );
    }

    let mut input = text_input(placeholder, value)
        .padding([6, 10])
        .size(12)
        .width(Length::Fill)
        .style(theme::form_input);
    if editable {
        input = input.on_input(move |v| UiMessage::MyProfileFieldChanged(field, v));
    }

    column![header, input]
        .spacing(4)
        .width(Length::Fill)
        .into()
}

#[allow(clippy::too_many_arguments)]
fn profile_scoped_field_row<'a>(
    label: &'static str,
    value: &'a str,
    placeholder: &'static str,
    field: ProfileField,
    privacy_field: ProfilePrivacyField,
    scope: ProfilePrivacyScope,
    editable: bool,
    max_chars: usize,
    p: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let cur_len = value.chars().count();
    let mut header = row![
        text(label)
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if !editable {
        header = header.push(profile_locked_badge(p, lang));
    }
    if cur_len > (max_chars * 4) / 5 {
        header = header.push(space::horizontal()).push(
            text(format!("{cur_len}/{max_chars}"))
                .size(11)
                .color(if cur_len > max_chars {
                    p.danger
                } else {
                    p.text_muted
                }),
        );
    }

    let mut input = text_input(placeholder, value)
        .padding([6, 10])
        .size(12)
        .width(Length::Fill)
        .style(theme::form_input);
    if editable {
        input = input.on_input(move |v| UiMessage::MyProfileFieldChanged(field, v));
    }

    let input_row = row![
        input,
        privacy_scope_pill(
            scope,
            UiMessage::MyProfilePrivacyChanged(privacy_field, next_privacy_scope(scope)),
            p,
            lang,
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    column![header, input_row]
        .spacing(4)
        .width(Length::Fill)
        .into()
}

fn profile_edit_button_label(lang: Language, editing: bool) -> &'static str {
    if editing {
        match lang {
            Language::Vi => "Thu gọn",
            Language::Ja => "閉じる",
            Language::En => "Close",
        }
    } else {
        match lang {
            Language::Vi => "Chỉnh sửa hồ sơ",
            Language::Ja => "プロフィール編集",
            Language::En => "Edit Profile",
        }
    }
}

fn profile_editor_subtitle(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Cập nhật hồ sơ cá nhân (Chatwork)",
        Language::Ja => "プロフィール設定（Chatwork Web 同期）",
        Language::En => "Edit My Profile (Chatwork)",
    }
}

fn profile_avatar_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Ảnh đại diện",
        Language::Ja => "プロフィール画像",
        Language::En => "Profile Avatar",
    }
}

fn profile_cover_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Ảnh bìa hồ sơ",
        Language::Ja => "カバー画像",
        Language::En => "Cover Image",
    }
}

fn profile_change_avatar_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đổi ảnh",
        Language::Ja => "画像を変更",
        Language::En => "Change Avatar",
    }
}

fn profile_change_cover_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đổi ảnh bìa",
        Language::Ja => "カバー変更",
        Language::En => "Change Cover",
    }
}

fn profile_uploading_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đang tải lên…",
        Language::Ja => "アップロード中…",
        Language::En => "Uploading…",
    }
}

fn profile_section_basic_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Thông tin cơ bản & Tìm kiếm",
        Language::Ja => "基本情報・検索設定",
        Language::En => "Basic Info & Search",
    }
}

fn profile_section_org_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tổ chức & Công việc",
        Language::Ja => "組織・所属",
        Language::En => "Organization & Work",
    }
}

fn profile_section_contact_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Liên hệ & Liên kết",
        Language::Ja => "連絡先・リンク",
        Language::En => "Contact & Links",
    }
}

fn profile_section_social_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tài khoản mạng xã hội",
        Language::Ja => "SNSアカウント",
        Language::En => "Social Accounts",
    }
}

fn profile_field_name_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tên hiển thị",
        Language::Ja => "表示名",
        Language::En => "Display Name",
    }
}

fn profile_field_name_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Nhập tên hiển thị của bạn…",
        Language::Ja => "表示名を入力…",
        Language::En => "Enter your display name…",
    }
}

fn profile_check_cwid_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Kiểm tra",
        Language::Ja => "確認",
        Language::En => "Check",
    }
}

fn profile_cwid_status_label(lang: Language, available: bool) -> &'static str {
    match (lang, available) {
        (Language::Vi, true) => "Chatwork ID khả dụng",
        (Language::Vi, false) => "Chatwork ID này đã được sử dụng",
        (Language::Ja, true) => "この Chatwork ID は利用可能です",
        (Language::Ja, false) => "この Chatwork ID はすでに使用されています",
        (Language::En, true) => "Chatwork ID is available",
        (Language::En, false) => "Chatwork ID is already taken",
    }
}

fn profile_allow_search_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Cho phép tìm thấy tôi qua tìm kiếm",
        Language::Ja => "ユーザー検索での表示を許可",
        Language::En => "Allow people to find me by search",
    }
}

fn profile_allow_search_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Người dùng khác có thể tìm theo tên, email hoặc Chatwork ID.",
        Language::Ja => "他のユーザーが名前・メール・Chatwork ID で検索できるようになります。",
        Language::En => "Others can find your account by name, email, or Chatwork ID.",
    }
}

fn profile_field_org_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tổ chức / Công ty",
        Language::Ja => "組織名",
        Language::En => "Organization",
    }
}

fn profile_field_dept_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Phòng ban",
        Language::Ja => "所属",
        Language::En => "Department",
    }
}

fn profile_field_title_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chức danh",
        Language::Ja => "役職",
        Language::En => "Job Title",
    }
}

fn profile_field_address_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Địa chỉ",
        Language::Ja => "住所",
        Language::En => "Address",
    }
}

fn profile_field_tel_org_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Điện thoại công ty",
        Language::Ja => "電話番号（勤務先）",
        Language::En => "Work Phone",
    }
}

fn profile_field_tel_ext_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Số máy lẻ (Ext)",
        Language::Ja => "内線番号",
        Language::En => "Extension",
    }
}

fn profile_field_tel_mobile_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Di động",
        Language::Ja => "携帯電話番号",
        Language::En => "Mobile",
    }
}

fn profile_field_intro_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Giới thiệu bản thân",
        Language::Ja => "自己紹介",
        Language::En => "Introduction",
    }
}

fn profile_field_intro_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Viết vài dòng giới thiệu về bạn…",
        Language::Ja => "自己紹介を入力…",
        Language::En => "Write a brief introduction about yourself…",
    }
}

fn profile_org_locked_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Quản trị khóa",
        Language::Ja => "管理者ロック",
        Language::En => "Org locked",
    }
}

fn profile_save_button_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Lưu hồ sơ",
        Language::Ja => "プロフィールを保存",
        Language::En => "Save Profile",
    }
}

fn profile_saving_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đang lưu…",
        Language::Ja => "保存中…",
        Language::En => "Saving…",
    }
}

fn profile_reload_button_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tải lại",
        Language::Ja => "再読み込み",
        Language::En => "Reload",
    }
}

// =============================================================================
// Shared Sub-Widgets & Helpers
// =============================================================================

fn theme_mode_selector<'a>(
    state: &'a NativeAppState,
    s: &'static Strings,
) -> Element<'a, UiMessage> {
    Row::with_children(vec![
        theme_pill(s.theme_light, ThemeMode::Light, state.config.theme_mode),
        theme_pill(s.theme_dark, ThemeMode::Dark, state.config.theme_mode),
        theme_pill(s.theme_system, ThemeMode::System, state.config.theme_mode),
    ])
    .spacing(6)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6)
    .into()
}

fn theme_pill<'a>(
    label: &'static str,
    mode: ThemeMode,
    current: ThemeMode,
) -> Element<'a, UiMessage> {
    let active = mode == current;
    button(text(label).size(12).font(if active {
        theme::font_semibold()
    } else {
        theme::active_ui_font()
    }))
    .padding([6, 12])
    .style(theme::filter_pill_button(active))
    .on_press(UiMessage::SetThemeMode(mode))
    .into()
}

fn zoom_controls<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    s: &'static Strings,
) -> Element<'a, UiMessage> {
    let pct = (state.config.zoom_factor * 100.0).round() as i32;
    row![
        button(icons::icon(icons::zoom_out(), 15.0, p.text_primary))
            .padding([6, 8])
            .style(theme::secondary_button)
            .on_press(UiMessage::ZoomOut),
        slider(
            ZOOM_MIN..=ZOOM_MAX,
            state.config.zoom_factor.clamp(ZOOM_MIN, ZOOM_MAX),
            UiMessage::SetZoomFactor,
        )
        .step(0.05)
        .width(Length::Fill),
        button(icons::icon(icons::zoom_in(), 15.0, p.text_primary))
            .padding([6, 8])
            .style(theme::secondary_button)
            .on_press(UiMessage::ZoomIn),
        container(
            text(format!("{pct}%"))
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_primary)
        )
        .width(Length::Fixed(46.0))
        .center_x(Length::Fixed(46.0)),
        button(text(s.reset).size(11))
            .padding([5, 10])
            .style(theme::ghost_button)
            .on_press(UiMessage::ZoomReset),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn setting_row<'a>(
    label: &'static str,
    hint: Option<&'static str>,
    control: impl Into<Element<'a, UiMessage>>,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let mut left_col = column![
        text(label)
            .size(12.5)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(3)
    .width(Length::Fill);

    if let Some(h) = hint {
        left_col = left_col.push(
            text(h)
                .size(11.5)
                .color(p.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        );
    }

    row![left_col, control.into()]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

fn setting_group<'a>(
    label: &'static str,
    control: impl Into<Element<'a, UiMessage>>,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    container(
        column![
            text(label)
                .size(12.5)
                .font(theme::font_semibold())
                .color(p.text_primary),
            control.into(),
        ]
        .spacing(10)
        .width(Length::Fill),
    )
    .padding([14, 16])
    .width(Length::Fill)
    .style(theme::card)
    .into()
}

fn clamp_modal_bounds(state: &NativeAppState, target_w: f32, target_h: f32) -> (f32, f32) {
    let zoom = (state.config.zoom_factor as f32).clamp(0.5, 1.5);
    let avail_w = (state.window_size.width / zoom - 48.0).max(360.0);
    let avail_h = (state.window_size.height / zoom - 48.0).max(280.0);
    (target_w.min(avail_w), target_h.min(avail_h))
}

fn section_heading<'a>(label: &'static str, p: &ChatworkPalette) -> Element<'a, UiMessage> {
    text(label)
        .size(14)
        .font(theme::font_semibold())
        .color(p.text_primary)
        .into()
}

fn nav_tab_btn<'a>(
    icon_handle: iced::widget::svg::Handle,
    label: &'static str,
    active: bool,
    tab: SettingsTab,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let icon_color = if active {
        p.accent_primary
    } else {
        p.text_secondary
    };
    button(
        row![
            icons::icon(icon_handle, 15.0, icon_color),
            text(label)
                .size(12)
                .font(if active {
                    theme::font_semibold()
                } else {
                    theme::active_ui_font()
                })
                .color(if active {
                    p.accent_primary
                } else {
                    p.text_primary
                }),
        ]
        .spacing(9)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([9, 10])
    .style(theme::sidebar_room_button(active))
    .on_press(UiMessage::SettingsTabChanged(tab))
    .into()
}

fn stat_pill<'a>(
    label: &'static str,
    value: usize,
    accent: Color,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    container(
        row![
            text(label).size(11).color(p.text_secondary),
            text(value.to_string())
                .size(12)
                .font(theme::font_bold())
                .color(accent),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([4, 9])
    .style(theme::card)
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
                .size((size * 0.4).max(11.0))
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

fn toolbar_kind_label(kind: ToolbarButtonKind, s: &'static Strings) -> &'static str {
    match kind {
        ToolbarButtonKind::Info => s.tool_info,
        ToolbarButtonKind::Title => s.tool_info_title,
        ToolbarButtonKind::Code => s.tool_code,
        ToolbarButtonKind::Hr => s.tool_hr,
        ToolbarButtonKind::Preview => s.tool_preview,
        ToolbarButtonKind::Pr => s.tool_pr,
        ToolbarButtonKind::QuickLeave => s.tool_leave,
        ToolbarButtonKind::Files => s.tool_files,
        ToolbarButtonKind::Translate => s.tool_translate_page,
    }
}

fn toolbar_kind_icon(kind: ToolbarButtonKind) -> iced::widget::svg::Handle {
    match kind {
        ToolbarButtonKind::Info => icons::info_box(),
        ToolbarButtonKind::Title => icons::title_tag(),
        ToolbarButtonKind::Code => icons::code(),
        ToolbarButtonKind::Hr => icons::hr_line(),
        ToolbarButtonKind::Preview => icons::preview(),
        ToolbarButtonKind::Pr => icons::pull_request(),
        ToolbarButtonKind::QuickLeave => icons::leave(),
        ToolbarButtonKind::Files => icons::files(),
        ToolbarButtonKind::Translate => icons::translate(),
    }
}

fn toolbar_to_shortcut(kind: ToolbarButtonKind) -> ShortcutAction {
    match kind {
        ToolbarButtonKind::Info => ShortcutAction::Info,
        ToolbarButtonKind::Title => ShortcutAction::InfoTitle,
        ToolbarButtonKind::Code => ShortcutAction::Code,
        ToolbarButtonKind::Hr => ShortcutAction::Hr,
        ToolbarButtonKind::Preview => ShortcutAction::Preview,
        ToolbarButtonKind::Pr => ShortcutAction::PullRequest,
        ToolbarButtonKind::QuickLeave => ShortcutAction::Leave,
        ToolbarButtonKind::Files => ShortcutAction::Files,
        ToolbarButtonKind::Translate => ShortcutAction::TranslatePage,
    }
}

fn shortcut_action_icon(action: ShortcutAction) -> iced::widget::svg::Handle {
    match action {
        ShortcutAction::Info => icons::info_box(),
        ShortcutAction::InfoTitle => icons::title_tag(),
        ShortcutAction::Code => icons::code(),
        ShortcutAction::Hr => icons::hr_line(),
        ShortcutAction::Leave => icons::leave(),
        ShortcutAction::Preview => icons::preview(),
        ShortcutAction::PullRequest => icons::pull_request(),
        ShortcutAction::Files => icons::files(),
        ShortcutAction::TranslatePage => icons::translate(),
    }
}

fn toolbar_tab_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Thanh công cụ",
        Language::Ja => "ツールバー",
        Language::En => "Toolbar",
    }
}

fn send_enter_hint_on(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Nhấn Enter để gửi tin nhắn, Shift+Enter để xuống dòng.",
        Language::Ja => "Enterで送信、Shift+Enterで改行します。",
        Language::En => "Press Enter to send messages, Shift+Enter for a new line.",
    }
}

fn send_enter_hint_off(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Nhấn Ctrl+Enter (hoặc Cmd+Enter) để gửi tin nhắn, Enter để xuống dòng.",
        Language::Ja => "Ctrl+Enter（またはCmd+Enter）で送信、Enterで改行します。",
        Language::En => "Press Ctrl+Enter (or Cmd+Enter) to send messages, Enter for a new line.",
    }
}

fn pr_project_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tự động điền sẵn vào mẫu Pull Request khi chèn vào ô chat.",
        Language::Ja => "プルリクエストテンプレート挿入時に自動で入力されます。",
        Language::En => "Automatically pre-filled when inserting a Pull Request template.",
    }
}

fn inheriting_global_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Nhóm này hiện đang dùng thiết lập chung.",
        Language::Ja => "このグループは現在共通設定を使用しています。",
        Language::En => "This group currently inherits global toolbar settings.",
    }
}

fn default_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Mặc định",
        Language::Ja => "デフォルト",
        Language::En => "Default",
    }
}

fn recording_banner_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đang ghi phím tắt mới… (Esc: hủy · Backspace/Delete: về mặc định)",
        Language::Ja => "新しいキーを入力してください…（Esc: キャンセル・Backspace: 初期化）",
        Language::En => "Recording shortcut… (Esc: cancel · Backspace/Delete: reset to default)",
    }
}

fn view_all_shortcuts_label(lang: Language, is_mac: bool) -> &'static str {
    match (lang, is_mac) {
        (Language::Vi, false) => "Xem tất cả phím tắt (Ctrl+/)",
        (Language::Vi, true) => "Xem tất cả phím tắt (⌘/)",
        (Language::Ja, false) => "すべてのショートカット (Ctrl+/)",
        (Language::Ja, true) => "すべてのショートカット (⌘/)",
        (Language::En, false) => "View all shortcuts (Ctrl+/)",
        (Language::En, true) => "View all shortcuts (⌘/)",
    }
}

fn reserved_shortcuts_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Phím tắt hệ thống cố định (không ghi đè):",
        Language::Ja => "予約済みアプリショートカット（固定）:",
        Language::En => "Reserved built-in app shortcuts:",
    }
}

fn reserved_shortcuts_list(is_mac: bool) -> &'static str {
    if is_mac {
        "⌘⇧K · ⌘/ · F1 · ⌘, · ⌘R · ⌘⇧E · ⌘+/-/0 · ⌥←/→"
    } else {
        "Ctrl+Shift+K · Ctrl+/ · F1 · Ctrl+, · Ctrl+R · Ctrl+Shift+E · Ctrl++/-/0 · Alt+←/→"
    }
}

fn shortcut_conflict_label(lang: Language, other_name: &str) -> String {
    match lang {
        Language::Vi => format!("Trùng phím với: {other_name}"),
        Language::Ja => format!("重複: {other_name}"),
        Language::En => format!("Conflicts with: {other_name}"),
    }
}

fn shortcut_builtin_conflict_label(lang: Language, builtin_name: &str) -> String {
    match lang {
        Language::Vi => format!("Trùng phím hệ thống: {builtin_name}"),
        Language::Ja => format!("組み込みキーと重複: {builtin_name}"),
        Language::En => format!("Conflicts with built-in: {builtin_name}"),
    }
}

fn shortcut_warning_badge<'a>(label: String, p: &ChatworkPalette) -> Element<'a, UiMessage> {
    let warn = p.warning;
    let warn_bg = Color { a: 0.14, ..warn };
    let warn_border = Color { a: 0.55, ..warn };

    container(
        row![
            icons::icon(icons::alert(), 11.5, warn),
            text(label)
                .size(10.5)
                .font(theme::font_semibold())
                .color(warn)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([2, 7])
    .style(move |_theme: &iced::Theme| container::Style {
        background: Some(Background::Color(warn_bg)),
        border: Border {
            color: warn_border,
            width: 1.0,
            radius: 4.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn reserved_builtin_conflict(combo: &KeyCombo, lang: Language) -> Option<&'static str> {
    let key = combo.key.as_str();
    if combo.primary && combo.shift && !combo.alt && key.eq_ignore_ascii_case("K") {
        return Some(match lang {
            Language::Vi => "Tìm kiếm toàn cục",
            Language::Ja => "全体検索",
            Language::En => "Global Search",
        });
    }
    if (combo.primary && !combo.alt && matches!(key, "/" | "?"))
        || (!combo.primary && !combo.shift && !combo.alt && key.eq_ignore_ascii_case("F1"))
    {
        return Some(match lang {
            Language::Vi => "Hướng dẫn phím tắt",
            Language::Ja => "ショートカット一覧",
            Language::En => "Shortcuts Guide",
        });
    }
    if combo.primary && !combo.shift && !combo.alt && key == "," {
        return Some(match lang {
            Language::Vi => "Cài đặt",
            Language::Ja => "設定",
            Language::En => "Settings",
        });
    }
    if combo.primary && !combo.shift && !combo.alt && key.eq_ignore_ascii_case("R") {
        return Some(match lang {
            Language::Vi => "Làm mới dữ liệu",
            Language::Ja => "データ更新",
            Language::En => "Refresh",
        });
    }
    if combo.primary && combo.shift && !combo.alt && key.eq_ignore_ascii_case("E") {
        return Some(match lang {
            Language::Vi => "Mở rộng khung soạn tin",
            Language::Ja => "入力欄の拡大・縮小",
            Language::En => "Expand Composer",
        });
    }
    if combo.primary
        && !combo.alt
        && (matches!(key, "=" | "+" | "-" | "_") || (!combo.shift && key == "0"))
    {
        return Some(match lang {
            Language::Vi => "Thu phóng giao diện",
            Language::Ja => "ズーム操作",
            Language::En => "Zoom Controls",
        });
    }
    if !combo.primary
        && !combo.shift
        && combo.alt
        && (key.eq_ignore_ascii_case("Left") || key.eq_ignore_ascii_case("Right"))
    {
        return Some(match lang {
            Language::Vi => "Lịch sử phòng (Trước/Sau)",
            Language::Ja => "ルーム履歴（戻る/進む）",
            Language::En => "Room History (Back/Forward)",
        });
    }
    None
}

fn import_json_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Hoặc dán nội dung JSON cây thư mục v1 vào đây để xem trước…",
        Language::Ja => "またはフォルダツリーv1のJSONをここに貼り付けてプレビュー…",
        Language::En => "Or paste folder-tree v1 JSON here to preview changes…",
    }
}

fn preview_count_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Danh mục",
        Language::Ja => "カテゴリ",
        Language::En => "Categories",
    }
}

fn preview_changes_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Thay đổi",
        Language::Ja => "変更",
        Language::En => "Changes",
    }
}

fn preview_skipped_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Bỏ qua",
        Language::Ja => "スキップ",
        Language::En => "Skipped",
    }
}

fn not_signed_in_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chưa đăng nhập tài khoản Chatwork.",
        Language::Ja => "Chatworkアカウントにログインしていません。",
        Language::En => "Not signed in to a Chatwork account.",
    }
}

fn font_section_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Font chữ (Coding / UI)",
        Language::Ja => "フォント（コーディング / UI）",
        Language::En => "Font (Coding / UI)",
    }
}

fn font_section_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chọn font lập trình cho giao diện chat và code. Khởi động lại app để áp dụng toàn bộ font mặc định.",
        Language::Ja => "チャットとコード表示に使うフォントを選択します。アプリ再起動後に全体へ適用されます。",
        Language::En => "Choose a developer-friendly font for chat and code. Restart the app to apply globally.",
    }
}

fn font_chatwork_web_desc(lang: Language) -> &'static str {
    #[cfg(target_os = "macos")]
    {
        match lang {
            Language::Vi => "SF Pro · Giống bản Web",
            Language::Ja => "SF Pro · Web版と同じ",
            Language::En => "SF Pro · Web original",
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        match lang {
            Language::Vi => "Segoe UI (Mặc định)",
            Language::Ja => "Segoe UI（既定）",
            Language::En => "Segoe UI (Default)",
        }
    }
}

fn font_cascadia_mono_desc(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Monospace hiện đại · Dấu tiếng Việt rõ nét",
        Language::Ja => "モダンな等幅フォント・高い視認性",
        Language::En => "Modern coding monospace · Crisp diacritics",
    }
}

fn font_cascadia_code_desc(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Font lập trình hỗ trợ ligatures (=> != ===)",
        Language::Ja => "リガチャ対応のコーディングフォント",
        Language::En => "Programming font with ligatures (=> != ===)",
    }
}

fn font_consolas_desc(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Monospace cổ điển gọn gàng cho terminal & code",
        Language::Ja => "定番のクリアな等幅フォント",
        Language::En => "Classic compact monospace for code & logs",
    }
}

fn font_system_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Hệ thống (Sans)",
        Language::Ja => "システム（Sans）",
        Language::En => "System (Sans)",
    }
}

fn font_system_desc(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Font không chân mặc định của hệ điều hành",
        Language::Ja => "OS標準のサンセリフフォント",
        Language::En => "Default OS proportional sans-serif font",
    }
}

fn themes_gallery_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Bộ giao diện (Multiple Themes)",
        Language::Ja => "テーマ一覧 (Multiple Themes)",
        Language::En => "Themes",
    }
}

fn themes_gallery_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "12 bộ giao diện chọn lọc áp dụng tức thì không cần khởi động lại ứng dụng.",
        Language::Ja => "厳選された12種類のテーマを再起動なしで即座に適用できます。",
        Language::En => "12 curated built-in themes applied live with zero restart.",
    }
}

fn theme_system_auto_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tự động theo hệ thống",
        Language::Ja => "システム連動",
        Language::En => "System Auto",
    }
}

fn theme_dark_light_badge(lang: Language, is_dark: bool) -> &'static str {
    match (lang, is_dark) {
        (Language::Vi, true) => "Tối",
        (Language::Vi, false) => "Sáng",
        (Language::Ja, true) => "ダーク",
        (Language::Ja, false) => "ライト",
        (Language::En, true) => "Dark",
        (Language::En, false) => "Light",
    }
}

fn theme_plugins_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Plugin Theme tùy chỉnh",
        Language::Ja => "カスタムテーマプラグイン",
        Language::En => "Custom Theme Plugins",
    }
}

fn theme_import_btn_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "+ Import Theme (.json)",
        Language::Ja => "+ テーマをインポート (.json)",
        Language::En => "+ Import Theme (.json)",
    }
}

fn theme_export_btn_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Export mẫu (.json)",
        Language::Ja => "テンプレート書き出し (.json)",
        Language::En => "Export Template (.json)",
    }
}

fn theme_reload_btn_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Quét lại thư mục",
        Language::Ja => "フォルダを再読み込み",
        Language::En => "Reload Folder",
    }
}

fn theme_open_folder_btn_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Mở thư mục themes/",
        Language::Ja => "themes/ フォルダを開く",
        Language::En => "Open themes/ Folder",
    }
}

fn theme_plugin_errors_heading(lang: Language, count: usize) -> String {
    match lang {
        Language::Vi => format!("Có {count} file plugin theme không hợp lệ:"),
        Language::Ja => format!("{count} 件のテーマプラグインにエラーがあります:"),
        Language::En => format!("{count} custom theme plugin file(s) failed to load:"),
    }
}

fn theme_plugins_empty_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chưa có plugin theme nào. Bấm «Export mẫu (.json)» để tạo file mẫu, chỉnh màu sắc theo ý thích rồi bấm «+ Import Theme (.json)» hoặc thả trực tiếp vào thư mục themes/:",
        Language::Ja => "カスタムテーマはまだありません。「テンプレート書き出し」でひな形を保存して色を編集し、インポートまたは themes/ フォルダに配置してください：",
        Language::En => "No custom theme plugins installed yet. Export a starter template, customize any colors, and import it or drop .json files into the themes/ folder:",
    }
}

fn theme_apply_btn_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Áp dụng",
        Language::Ja => "適用",
        Language::En => "Apply",
    }
}

fn theme_active_pill_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đang dùng",
        Language::Ja => "使用中",
        Language::En => "Active",
    }
}

fn theme_delete_btn_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Xóa",
        Language::Ja => "削除",
        Language::En => "Delete",
    }
}

fn theme_manage_in_plugins_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tab Plugin",
        Language::Ja => "プラグインへ",
        Language::En => "Plugins Tab",
    }
}

fn plugins_tab_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Plugin",
        Language::Ja => "プラグイン",
        Language::En => "Plugins",
    }
}

fn plugins_section_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Plugin & Module mở rộng",
        Language::Ja => "プラグイン & 拡張モジュール",
        Language::En => "Plugins & Extension Modules",
    }
}

fn plugins_section_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Mở rộng THK-Chat với Theme, Slash Commands (/daily, /standup...), thao tác tin nhắn và script ngoài từ thư mục plugins/.",
        Language::Ja => "plugins/ フォルダからテーマ・スラッシュコマンド・メッセージ操作・外部スクリプトを追加できます。",
        Language::En => "Extend THK-Chat with custom themes, /slash commands, message actions, and external script hooks from plugins/.",
    }
}

fn plugins_count_badge_label(lang: Language, external: usize, builtin: usize) -> String {
    match lang {
        Language::Vi => format!("{external} Plugin ngoài · {builtin} Module tích hợp"),
        Language::Ja => format!("外部 {external} · 内蔵 {builtin}"),
        Language::En => format!("{external} External · {builtin} Built-in"),
    }
}

fn plugins_scaffold_btn_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tạo Plugin mẫu (1-click)",
        Language::Ja => "サンプルプラグイン作成",
        Language::En => "Create Sample Plugin (1-click)",
    }
}

fn plugins_import_file_btn_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "+ Cài Plugin (.json)",
        Language::Ja => "+ Plugin 追加 (.json)",
        Language::En => "+ Install Plugin (.json)",
    }
}

fn plugins_import_folder_btn_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "+ Cài thư mục Plugin",
        Language::Ja => "+ Plugin フォルダ追加",
        Language::En => "+ Install Plugin Folder",
    }
}

fn plugins_reload_btn_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Quét lại",
        Language::Ja => "再読み込み",
        Language::En => "Reload",
    }
}

fn plugins_open_folder_btn_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Mở thư mục plugins/",
        Language::Ja => "plugins/ を開く",
        Language::En => "Open plugins/",
    }
}

fn plugins_allow_scripts_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Cho phép chạy Script ngoài (exec.command)",
        Language::Ja => "外部スクリプトの実行を許可 (exec.command)",
        Language::En => "Allow external script hooks (exec.command)",
    }
}

fn plugins_allow_scripts_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Mặc định tắt. Khi bật, script chạy giới hạn trong thư mục riêng của plugin (timeout 15s, không bao giờ truyền cookie hay token).",
        Language::Ja => "既定オフ。有効時は各プラグイン専用フォルダ内で実行され（15秒制限）、Cookie やトークンは一切渡されません。",
        Language::En => "Off by default. Scripts run sandboxed to each plugin's directory (15s timeout, zero access to cookies or API tokens).",
    }
}

fn plugins_errors_heading(lang: Language, count: usize) -> String {
    match lang {
        Language::Vi => format!("Có {count} plugin không thể tải:"),
        Language::Ja => format!("{count} 件のプラグイン読み込みエラー:"),
        Language::En => format!("{count} plugin(s) failed to load:"),
    }
}

fn plugins_empty_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chưa có plugin nào. Bấm «Tạo Plugin mẫu (1-click)» để trải nghiệm ngay Theme + Slash Commands + Script mẫu!",
        Language::Ja => "プラグインがありません。「サンプルプラグイン作成」でテーマ・コマンド・スクリプトをすぐ試せます。",
        Language::En => "No plugins installed yet. Click «Create Sample Plugin (1-click)» to install the starter DevKit plugin.",
    }
}

fn plugins_native_module_badge(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Native Module",
        Language::Ja => "Native Module",
        Language::En => "Native Module",
    }
}

fn plugins_external_badge(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "External Plugin",
        Language::Ja => "External Plugin",
        Language::En => "External Plugin",
    }
}

fn plugins_apply_theme_btn_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Áp dụng Theme",
        Language::Ja => "テーマを適用",
        Language::En => "Apply Theme",
    }
}

fn plugins_sdk_footer_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tài liệu phát triển Plugin & Module SDK",
        Language::Ja => "Plugin & Module 開発 SDK ガイド",
        Language::En => "Plugin & Module Developer SDK",
    }
}

fn plugins_sdk_footer_body(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Nhân bản mẫu plugin ngoài (JSON + PowerShell/Python/Node) hoặc tạo Native Rust Module (AppModule) theo hướng dẫn SDK:",
        Language::Ja => "外部プラグインテンプレート（JSON + スクリプト）や Native Rust Module（AppModule）の実装方法は以下を参照してください：",
        Language::En => "Clone the starter external plugin template (JSON + PowerShell/Python/Node) or add a Native Rust AppModule using the SDK docs:",
    }
}

fn ai_tab_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Trợ lý AI",
        Language::Ja => "AI アシスタント",
        Language::En => "AI Assistant",
    }
}

fn ai_enable_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Bật Trợ lý AI (tương tự Chatwork AI)",
        Language::Ja => "AI アシスタントを有効にする（Chatwork AI 相当）",
        Language::En => "Enable AI Assistant (Chatwork AI-style)",
    }
}

fn ai_enable_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tóm tắt phòng chat, soạn phản hồi và cải thiện tin nhắn bằng AI ngay trong ứng dụng.",
        Language::Ja => "ルーム要約・返信案の作成・下書き改善をアプリ内で直接利用できます。",
        Language::En => "Summarize rooms, draft replies, and polish composer messages directly in-app.",
    }
}

fn ai_provider_section_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Nhà cung cấp AI (Provider)",
        Language::Ja => "AI プロバイダー",
        Language::En => "AI Provider",
    }
}

fn ai_provider_section_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chọn nhà cung cấp AI. Model, Base URL và API Key được lưu riêng cho từng provider.",
        Language::Ja => "利用する AI プロバイダーを選択します。モデル・Base URL・API キーは個別に保持されます。",
        Language::En => "Choose an AI provider. Model, Base URL, and API Key are remembered per provider.",
    }
}

fn ai_optional_short(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tùy chọn",
        Language::Ja => "任意",
        Language::En => "Optional",
    }
}

fn ai_key_saved_label(lang: Language, masked: &str) -> String {
    match lang {
        Language::Vi => format!("Đã lưu mã hóa DPAPI: {masked}"),
        Language::Ja => format!("暗号化保存済み (DPAPI): {masked}"),
        Language::En => format!("Encrypted & saved (DPAPI): {masked}"),
    }
}

fn ai_key_optional_label(lang: Language, provider_name: &str) -> String {
    match lang {
        Language::Vi => format!("Không bắt buộc API Key cho {provider_name}"),
        Language::Ja => format!("{provider_name} では API キーは必須ではありません"),
        Language::En => format!("API Key not required for {provider_name}"),
    }
}

fn ai_key_missing_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chưa cấu hình API Key",
        Language::Ja => "API キーが未設定です",
        Language::En => "API Key not configured",
    }
}

fn ai_key_placeholder(lang: Language, provider: AiProviderKind) -> &'static str {
    if !provider.requires_api_key() {
        match lang {
            Language::Vi => "Nhập API Key (tùy chọn)…",
            Language::Ja => "API キーを入力（任意）…",
            Language::En => "Enter API Key (optional)…",
        }
    } else {
        match lang {
            Language::Vi => "Dán API Key mới để lưu mã hóa…",
            Language::Ja => "暗号化保存する API キーを入力…",
            Language::En => "Paste new API Key to save encrypted…",
        }
    }
}

fn ai_key_security_note(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "API Key được mã hóa bằng Windows DPAPI trong ai_keys.dat, không bao giờ lưu vào config.json.",
        Language::Ja => "API キーは Windows DPAPI で ai_keys.dat に暗号化保存され、config.json には記録されません。",
        Language::En => "API keys are encrypted separately in ai_keys.dat via OS protection and never stored in config.json.",
    }
}

fn ai_save_key_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Lưu API Key",
        Language::Ja => "API キーを保存",
        Language::En => "Save API Key",
    }
}

fn ai_clear_key_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Xóa key",
        Language::Ja => "キーを削除",
        Language::En => "Clear key",
    }
}

fn ai_show_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Hiện",
        Language::Ja => "表示",
        Language::En => "Show",
    }
}

fn ai_hide_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Ẩn",
        Language::Ja => "隠す",
        Language::En => "Hide",
    }
}

fn ai_response_lang_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Ngôn ngữ phản hồi AI",
        Language::Ja => "AI 応答言語",
        Language::En => "AI Response Language",
    }
}

fn ai_temperature_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Độ sáng tạo (Temperature)",
        Language::Ja => "温度パラメータ (Temperature)",
        Language::En => "Temperature",
    }
}

fn ai_temperature_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Thấp hơn (0.1–0.4) cho tóm tắt chính xác; cao hơn cho văn phong linh hoạt.",
        Language::Ja => "低いほど正確な要約、高いほど多様な表現になります。",
        Language::En => "Lower (0.1–0.4) for accurate summaries; higher for more creative phrasing.",
    }
}

fn ai_context_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Số tin nhắn ngữ cảnh",
        Language::Ja => "コンテキストメッセージ数",
        Language::En => "Context Messages",
    }
}

fn ai_context_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Số tin nhắn gần nhất gửi kèm khi tóm tắt hoặc soạn phản hồi.",
        Language::Ja => "要約や返信生成時に参照する直近のメッセージ件数。",
        Language::En => "Recent room messages included when summarizing or drafting replies.",
    }
}

fn ai_system_prompt_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chỉ dẫn hệ thống (tùy chọn)",
        Language::Ja => "カスタムシステム指示（任意）",
        Language::En => "Custom System Instructions (optional)",
    }
}

fn ai_system_prompt_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "VD: Trả lời ngắn gọn bằng gạch đầu dòng, giữ nguyên thuật ngữ kỹ thuật…",
        Language::Ja => "例：箇条書きで簡潔に回答し、専門用語はそのまま保持する…",
        Language::En => "e.g., Reply concisely in bullet points and preserve technical terms…",
    }
}

fn ai_test_section_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Kiểm tra kết nối AI",
        Language::Ja => "AI 接続テスト",
        Language::En => "Test AI Connection",
    }
}

fn ai_test_section_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Gửi yêu cầu kiểm tra nhanh tới provider và model hiện tại.",
        Language::Ja => "現在のプロバイダーとモデルにテストリクエストを送信します。",
        Language::En => "Send a lightweight ping request to the selected provider and model.",
    }
}

fn ai_test_connection_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Kiểm tra kết nối",
        Language::Ja => "接続テスト",
        Language::En => "Test Connection",
    }
}

fn ai_testing_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đang kiểm tra…",
        Language::Ja => "テスト中…",
        Language::En => "Testing…",
    }
}

fn ai_cli_group_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "AI CLI có sẵn trên máy (không cần API Key)",
        Language::Ja => "ローカル AI CLI（API キー不要）",
        Language::En => "Local AI CLIs (no API Key required)",
    }
}

fn ai_web_group_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Gemini Web (Cookie) & MCP (HTTP / Web)",
        Language::Ja => "Gemini Web (Cookie) & MCP (HTTP / Web)",
        Language::En => "Gemini Web (Cookie) & MCP (HTTP / Web)",
    }
}

fn ai_gemini_cookie_card_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Cookie Gemini Web (mã hóa DPAPI)",
        Language::Ja => "Gemini Web Cookie（DPAPI 暗号化）",
        Language::En => "Gemini Web Cookie (DPAPI encrypted)",
    }
}

fn ai_gemini_cookie_saved_label(
    lang: Language,
    count: usize,
    has_sapisid: bool,
    has_psid: bool,
) -> String {
    let sap = if has_sapisid { "✓" } else { "✗" };
    let ps = if has_psid { "✓" } else { "✗" };
    match lang {
        Language::Vi => {
            format!("Đã lưu mã hóa DPAPI · {count} cookie (SAPISID {sap} · PSID {ps})")
        }
        Language::Ja => {
            format!("DPAPI 暗号化保存済み · {count} Cookie (SAPISID {sap} · PSID {ps})")
        }
        Language::En => {
            format!("Saved encrypted (DPAPI) · {count} cookies (SAPISID {sap} · PSID {ps})")
        }
    }
}

fn ai_gemini_cookie_empty_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chưa nạp cookie (Flash có thể thử ẩn danh; nhập cookie Google để dùng Pro / Workspace)",
        Language::Ja => "Cookie 未設定（Flash は匿名試行可能。Pro / Workspace 利用には Google Cookie をインポートしてください）",
        Language::En => "No cookie imported yet (Flash may work anonymously; import Google cookie for Pro / Workspace)",
    }
}

fn ai_gemini_import_json_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Import file JSON Cookie…",
        Language::Ja => "JSON Cookie ファイルをインポート…",
        Language::En => "Import JSON Cookie File…",
    }
}

fn ai_gemini_import_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Hỗ trợ JSON của Cookie-Editor, EditThisCookie, gemini-cookie-sync-extension hoặc cookies.txt",
        Language::Ja => "Cookie-Editor / EditThisCookie / gemini-cookie-sync-extension の JSON または cookies.txt に対応",
        Language::En => "Supports Cookie-Editor, EditThisCookie, gemini-cookie-sync-extension JSON, or Netscape cookies.txt",
    }
}

fn ai_gemini_cookie_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Hoặc dán chuỗi Cookie (SAPISID=...; __Secure-1PSID=...) / JSON vào đây…",
        Language::Ja => "または Cookie 文字列（SAPISID=...; __Secure-1PSID=...）/ JSON を貼り付け…",
        Language::En => "Or paste Cookie string (SAPISID=...; __Secure-1PSID=...) / JSON here…",
    }
}

fn ai_gemini_save_cookie_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Lưu Cookie",
        Language::Ja => "Cookie を保存",
        Language::En => "Save Cookie",
    }
}

fn ai_gemini_clear_cookie_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Xóa Cookie",
        Language::Ja => "Cookie を削除",
        Language::En => "Clear Cookie",
    }
}

fn ai_gemini_model_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Model & @think=N",
        Language::Ja => "モデル & @think=N",
        Language::En => "Model & @think=N",
    }
}

fn ai_gemini_model_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "gemini-3.6-flash (hỗ trợ @think=0..4)",
        Language::Ja => "gemini-3.6-flash（@think=0..4 対応）",
        Language::En => "gemini-3.6-flash (supports @think=0..4)",
    }
}

fn ai_gemini_auth_user_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Để trống = tài khoản mặc định; nhập 1 nếu Google Workspace ở /u/1",
        Language::Ja => "空欄＝既定アカウント。Google Workspace が /u/1 の場合は 1 を入力",
        Language::En => "Leave blank for default account; enter 1 if Google Workspace is on /u/1",
    }
}

fn ai_gemini_temp_chats_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chat tạm thời (không lưu vào lịch sử Gemini Web)",
        Language::Ja => "一時チャット（Gemini Web の履歴に残さない）",
        Language::En => "Temporary chats (do not save to Gemini Web history)",
    }
}

fn ai_fetch_models_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tải model từ web",
        Language::Ja => "Web から取得",
        Language::En => "Fetch models",
    }
}

fn ai_models_loading_short(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đang tải…",
        Language::Ja => "取得中…",
        Language::En => "Loading…",
    }
}

fn ai_models_loading_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đang tải danh sách model trực tiếp từ tài khoản/server…",
        Language::Ja => "アカウント / サーバーから最新モデル一覧を取得中…",
        Language::En => "Fetching latest models from account/server…",
    }
}

fn ai_fetch_models_empty_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Bấm «Tải model từ web» để lấy danh sách model mới nhất từ tài khoản/server (hoặc tự nhập tên model).",
        Language::Ja => "「Web から取得」をクリックして最新モデル一覧を取得するか、モデル名を直接入力してください。",
        Language::En => "Click «Fetch models» to load the latest models from your account/server (or type any model name manually).",
    }
}

fn ai_fetched_models_count_label(lang: Language, count: usize) -> String {
    match lang {
        Language::Vi => format!("{count} model"),
        Language::Ja => format!("{count} 件"),
        Language::En => format!("{count} models"),
    }
}

fn ai_http_group_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Cloud & Local HTTP API",
        Language::Ja => "クラウド & ローカル HTTP API",
        Language::En => "Cloud & Local HTTP API",
    }
}

fn ai_rescan_cli_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Quét lại CLI",
        Language::Ja => "CLI を再スキャン",
        Language::En => "Rescan CLIs",
    }
}

fn ai_cli_ready_short(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Sẵn sàng",
        Language::Ja => "利用可能",
        Language::En => "Ready",
    }
}

fn ai_cli_detected_label(lang: Language, path: &str) -> String {
    match lang {
        Language::Vi => format!("Đã phát hiện: {path}"),
        Language::Ja => format!("検出済み: {path}"),
        Language::En => format!("Detected: {path}"),
    }
}

fn ai_cli_not_found_label(lang: Language, cmd: &str) -> String {
    match lang {
        Language::Vi => {
            format!("Chưa tìm thấy `{cmd}` trong PATH — nhập đường dẫn bên dưới hoặc cài đặt CLI")
        }
        Language::Ja => {
            format!("PATH に `{cmd}` が見つかりません — 下にバイナリパスを入力するか CLI をインストールしてください")
        }
        Language::En => {
            format!("`{cmd}` not found in PATH — enter its full path below or install the CLI")
        }
    }
}

fn ai_custom_cli_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Nhập lệnh CLI tùy chỉnh (hỗ trợ {prompt} trong tham số hoặc nhận qua stdin)",
        Language::Ja => "カスタム CLI コマンドを入力（引数に {prompt} を含めるか stdin で受け取ります）",
        Language::En => "Enter a custom CLI command (supports {prompt} in args or reads prompt via stdin)",
    }
}

fn ai_cli_command_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Lệnh / Đường dẫn thực thi (Command / Binary Path)",
        Language::Ja => "コマンド / バイナリパス",
        Language::En => "Command / Binary Path",
    }
}

fn ai_custom_cli_cmd_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "VD: C:\\tools\\my-ai.exe hoặc my-cli",
        Language::Ja => "例: C:\\tools\\my-ai.exe または my-cli",
        Language::En => "e.g. C:\\tools\\my-ai.exe or my-cli",
    }
}

fn ai_cli_extra_args_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tham số CLI bổ sung (tùy chọn)",
        Language::Ja => "追加 CLI 引数（任意）",
        Language::En => "Extra CLI Args (optional)",
    }
}

fn ai_cli_args_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "VD: --effort low",
        Language::Ja => "例: --effort low",
        Language::En => "e.g. --effort low",
    }
}

fn ai_custom_cli_args_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "VD: -p {prompt} hoặc để trống để đọc stdin",
        Language::Ja => "例: -p {prompt}（空欄なら stdin を使用）",
        Language::En => "e.g. -p {prompt} or leave blank for stdin",
    }
}

fn ai_cli_model_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Model tùy chọn (để trống dùng mặc định CLI)",
        Language::Ja => "モデル指定（空欄は CLI の既定モデル）",
        Language::En => "Model override (leave blank for CLI default)",
    }
}

fn ai_cli_default_model_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Mặc định của CLI",
        Language::Ja => "CLI の既定モデル",
        Language::En => "CLI default model",
    }
}

fn ai_cli_default_chip_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Mặc định CLI",
        Language::Ja => "CLI 既定",
        Language::En => "CLI default",
    }
}

fn ai_cli_no_key_note(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "AI CLI dùng trực tiếp phiên đăng nhập trên máy của bạn — không cần nhập API Key.",
        Language::Ja => "ローカル CLI は端末でログイン済みのアカウントをそのまま使用するため API キー不要です。",
        Language::En => "Local AI CLIs reuse your existing CLI login session — no API Key required.",
    }
}

fn ai_mcp_bearer_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Bearer Token (tùy chọn, mã hóa DPAPI)",
        Language::Ja => "Bearer トークン（任意・DPAPI 暗号化）",
        Language::En => "Bearer Token (optional, DPAPI encrypted)",
    }
}

fn ai_mcp_fetch_tools_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tải danh sách Tool (tools/list)",
        Language::Ja => "ツール一覧を取得 (tools/list)",
        Language::En => "Fetch Tools (tools/list)",
    }
}

fn ai_mcp_loading_tools_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đang tải tool…",
        Language::Ja => "ツール取得中…",
        Language::En => "Loading tools…",
    }
}

fn ai_mcp_tools_count_label(lang: Language, count: usize) -> String {
    match lang {
        Language::Vi => format!("{count} tool"),
        Language::Ja => format!("{count} 件のツール"),
        Language::En => format!("{count} tools"),
    }
}

fn ai_mcp_tool_name_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tên Tool (Tool Name)",
        Language::Ja => "ツール名 (Tool Name)",
        Language::En => "Tool Name",
    }
}

fn ai_mcp_tool_name_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "VD: chat_assistant",
        Language::Ja => "例: chat_assistant",
        Language::En => "e.g. chat_assistant",
    }
}

fn ai_mcp_prompt_arg_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tên tham số prompt (Prompt Arg)",
        Language::Ja => "プロンプト引数名 (Prompt Arg)",
        Language::En => "Prompt Argument Name",
    }
}

fn ai_cloudflare_token_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Cloudflare API Token (mã hóa DPAPI)",
        Language::Ja => "Cloudflare API トークン（DPAPI 暗号化）",
        Language::En => "Cloudflare API Token (DPAPI encrypted)",
    }
}

fn ai_cloudflare_account_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "32-char Cloudflare Account ID...",
        Language::Ja => "32文字の Cloudflare Account ID...",
        Language::En => "32-char Cloudflare Account ID...",
    }
}

fn ai_cloudflare_account_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Lấy tại Cloudflare Dashboard → Workers & Pages / AI → Account ID (hoặc nhập thẳng URL Cloudflare AI Gateway vào ô Base URL)",
        Language::Ja => "Cloudflare ダッシュボード → Workers & Pages / AI → Account ID で確認（または Base URL に AI Gateway URL を直接入力）",
        Language::En => "Find in Cloudflare Dashboard → Workers & Pages / AI → Account ID (or enter a Cloudflare AI Gateway URL directly in Base URL)",
    }
}

fn ai_cloudflare_missing_id_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chưa nhập Account ID",
        Language::Ja => "Account ID 未入力",
        Language::En => "Account ID required",
    }
}

fn mcp_server_section_heading(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Kết nối Gemini Web / Claude.ai / ChatGPT (THK-Chat MCP Server)",
        Language::Ja => "Gemini Web / Claude.ai / ChatGPT 連携（THK-Chat MCP Server）",
        Language::En => "Connect Gemini Web / Claude.ai / ChatGPT (THK-Chat MCP Server)",
    }
}

fn mcp_server_card_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Máy chủ MCP nội bộ (Gemini Web / Claude.ai / ChatGPT)",
        Language::Ja => "内蔵 MCP サーバー（Gemini Web / Claude.ai / ChatGPT）",
        Language::En => "Built-in MCP Server (Gemini Web / Claude.ai / ChatGPT)",
    }
}

fn mcp_server_running_pill(lang: Language, port: u16) -> String {
    match lang {
        Language::Vi => format!("● Đang chạy :{port}"),
        Language::Ja => format!("● 稼働中 :{port}"),
        Language::En => format!("● Running :{port}"),
    }
}

fn mcp_server_stopped_pill(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "○ Đã tắt",
        Language::Ja => "○ 停止中",
        Language::En => "○ Stopped",
    }
}

fn mcp_server_enable_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Bật máy chủ MCP Stateless HTTP (127.0.0.1)",
        Language::Ja => "Stateless HTTP MCP サーバーを有効にする (127.0.0.1)",
        Language::En => "Enable Stateless HTTP MCP Server (127.0.0.1)",
    }
}

fn mcp_server_enable_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chỉ lắng nghe trên 127.0.0.1 với khóa bí mật 256-bit lưu mã hóa DPAPI.",
        Language::Ja => "127.0.0.1 のみで待ち受け、256-bit 秘密鍵（DPAPI 暗号化）で保護します。",
        Language::En => "Binds strictly to 127.0.0.1 and requires a DPAPI-protected 256-bit secret key.",
    }
}

fn mcp_server_port_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Cổng (Port)",
        Language::Ja => "ポート番号",
        Language::En => "Port",
    }
}

fn mcp_server_public_url_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Public HTTPS Tunnel URL (tùy chọn)",
        Language::Ja => "公開 HTTPS トンネル URL（任意）",
        Language::En => "Public HTTPS Tunnel URL (optional)",
    }
}

fn mcp_server_public_url_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "https://ten-may.tailnet.ts.net (Tailscale Funnel / Cloudflare Tunnel)",
        Language::Ja => "https://your-host.tailnet.ts.net (Tailscale Funnel / Cloudflare Tunnel)",
        Language::En => "https://your-host.tailnet.ts.net (Tailscale Funnel / Cloudflare Tunnel)",
    }
}

fn mcp_server_write_tools_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Cho phép AI gửi tin / tạo task (mặc định tắt — chỉ đọc + chèn bản nháp an toàn)",
        Language::Ja => "AI によるメッセージ送信・タスク作成を許可（既定オフ：読取＋下書き挿入のみ）",
        Language::En => "Allow AI to send messages / create tasks (off by default — read-only + safe draft)",
    }
}

fn mcp_server_write_tools_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tắt để đảm bảo AI ngoài không bao giờ tự gửi tin nhắn thay bạn.",
        Language::Ja => "オフにすると外部 AI が勝手に送信やタスク作成を行うことを防ぎます。",
        Language::En => "Keep disabled so external AI connectors can only read rooms/tasks and insert drafts.",
    }
}

fn mcp_server_copy_gemini_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Sao chép URL cho Gemini Web",
        Language::Ja => "Gemini Web 用 URL をコピー",
        Language::En => "Copy URL for Gemini Web",
    }
}

fn mcp_server_copy_local_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Sao chép URL nội bộ",
        Language::Ja => "ローカル URL をコピー",
        Language::En => "Copy Local URL",
    }
}

fn mcp_server_rotate_key_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Đổi khóa bí mật",
        Language::Ja => "秘密鍵を再生成",
        Language::En => "Rotate Secret Key",
    }
}

fn mcp_server_setup_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Hướng dẫn kết nối nhanh (3 bước):",
        Language::Ja => "クイック接続ガイド（3 ステップ）:",
        Language::En => "Quick Setup (3 steps):",
    }
}

fn mcp_server_setup_steps(lang: Language, port: u16) -> (String, &'static str, &'static str) {
    match lang {
        Language::Vi => (
            format!(
                "1. Bật máy chủ MCP và mở đường hầm HTTPS (Tailscale Funnel hoặc Cloudflare Tunnel trỏ về 127.0.0.1:{port})."
            ),
            "2. Bấm «Sao chép URL cho Gemini Web» (link đã chứa khóa bí mật 256-bit).",
            "3. Mở gemini.google.com → Cài đặt → Trình kết nối → + Tuỳ chỉnh → dán URL và gõ @THK-Chat tóm tắt tin chưa đọc.",
        ),
        Language::Ja => (
            format!(
                "1. MCP サーバーを有効にし、HTTPS トンネル（Tailscale Funnel または Cloudflare Tunnel）で 127.0.0.1:{port} を公開します。"
            ),
            "2. 「Gemini Web 用 URL をコピー」をクリックします（256-bit 秘密鍵付き）。",
            "3. gemini.google.com → 設定 → コネクタ → + カスタム → URL を貼り付けて @THK-Chat で未読を要約できます。",
        ),
        Language::En => (
            format!(
                "1. Enable the MCP server and expose 127.0.0.1:{port} over HTTPS (Tailscale Funnel or Cloudflare Tunnel)."
            ),
            "2. Click «Copy URL for Gemini Web» (includes your 256-bit secret key).",
            "3. Open gemini.google.com → Settings → Connectors → + Custom → paste the URL and ask @THK-Chat to summarize unread chats.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use iced::Size;

    #[test]
    fn clamps_settings_modal_bounds_across_zoom_levels() {
        let mut cfg = AppConfig::default();
        cfg.zoom_factor = 1.0;
        let mut state = NativeAppState::new(cfg);
        state.window_size = Size::new(1280.0, 820.0);
        assert_eq!(clamp_modal_bounds(&state, 780.0, 640.0), (780.0, 640.0));

        // At 150% zoom on a 1280x820 window, logical viewport is ~853x547 -> height clamps cleanly!
        state.config.zoom_factor = 1.5;
        let (w, h) = clamp_modal_bounds(&state, 780.0, 640.0);
        assert!(w <= 1280.0 / 1.5 - 48.0 + 0.01);
        assert!(h <= 820.0 / 1.5 - 48.0 + 0.01);
        assert!(h < 640.0);
    }

    #[test]
    fn default_shortcuts_have_no_conflicts_and_detects_duplicates_and_builtins() {
        let mut map = ShortcutMap::new();
        for action in ShortcutAction::ALL {
            let combo = map.get(action);
            assert!(
                map.find_conflict(action, &combo).is_none(),
                "default action {action:?} should not collide with another action"
            );
            assert!(
                reserved_builtin_conflict(&combo, Language::Vi).is_none(),
                "default action {action:?} should not collide with reserved built-in shortcuts"
            );
        }

        // Duplicate THK action conflict
        let info_combo = ShortcutAction::Info.default_combo();
        map.set_custom(ShortcutAction::Code, info_combo.clone());
        assert_eq!(
            map.find_conflict(ShortcutAction::Code, &info_combo),
            Some(ShortcutAction::Info)
        );
        assert_eq!(
            map.find_conflict(ShortcutAction::Info, &info_combo),
            Some(ShortcutAction::Code)
        );

        // Reserved built-in conflicts
        for reserved in [
            "Ctrl+Shift+K",
            "Ctrl+/",
            "F1",
            "Ctrl+,",
            "Ctrl+R",
            "Ctrl+Shift+E",
            "Ctrl+=",
            "Ctrl+-",
            "Ctrl+0",
            "Alt+Left",
            "Alt+Right",
        ] {
            let combo = KeyCombo::parse(reserved).expect("valid reserved combo");
            assert!(
                reserved_builtin_conflict(&combo, Language::En).is_some(),
                "expected built-in conflict for {reserved}"
            );
        }
    }

    #[test]
    fn ai_tab_labels_and_provider_presets_are_valid() {
        assert_eq!(ai_tab_label(Language::Vi), "Trợ lý AI");
        assert_eq!(ai_tab_label(Language::En), "AI Assistant");
        assert_eq!(ai_tab_label(Language::Ja), "AI アシスタント");

        let masked = crate::session::mask_api_key("sk-test1234567890abcdef");
        assert!(!masked.is_empty());
        assert!(ai_key_saved_label(Language::Vi, &masked).contains("DPAPI"));

        assert_eq!(AiProviderKind::HTTP_PROVIDERS.len(), 8);
        assert_eq!(AiProviderKind::CLI_PROVIDERS.len(), 5);
        assert_eq!(AiProviderKind::WEB_PROVIDERS.len(), 2);
        assert_eq!(AiProviderKind::MCP_PROVIDERS.len(), 1);
        assert_eq!(AiProviderKind::ALL.len(), 15);
        assert_eq!(
            AiProviderKind::ALL.len(),
            AiProviderKind::HTTP_PROVIDERS.len()
                + AiProviderKind::CLI_PROVIDERS.len()
                + AiProviderKind::WEB_PROVIDERS.len()
        );
        assert!(AiProviderKind::WEB_PROVIDERS.contains(&AiProviderKind::GeminiWeb));
        assert!(AiProviderKind::WEB_PROVIDERS.contains(&AiProviderKind::McpHttp));
        assert!(AiProviderKind::GeminiWeb.is_gemini_web());
        assert!(!AiProviderKind::GeminiWeb.requires_api_key());
        assert_eq!(AiProviderKind::GeminiWeb.preset_models().len(), 6);
        assert!(ai_gemini_cookie_saved_label(Language::Vi, 12, true, true).contains("12 cookie"));
        assert!(provider_supports_model_fetch(AiProviderKind::GeminiWeb));
        assert!(provider_supports_model_fetch(AiProviderKind::AgyCli));
        assert!(provider_supports_model_fetch(AiProviderKind::Cloudflare));
        assert!(provider_supports_model_fetch(AiProviderKind::OpenAi));
        assert!(!provider_supports_model_fetch(AiProviderKind::McpHttp));
        assert!(!provider_supports_model_fetch(AiProviderKind::CodexCli));
        assert_eq!(ai_fetch_models_label(Language::Vi), "Tải model từ web");
        assert!(AiProviderKind::HTTP_PROVIDERS.contains(&AiProviderKind::Cloudflare));
        assert!(ai_cloudflare_token_title(Language::Vi).contains("DPAPI"));
        assert!(ai_cloudflare_account_hint(Language::Vi).contains("AI Gateway"));

        for kind in AiProviderKind::ALL {
            assert!(!kind.id().is_empty());
            assert!(!kind.display_name().is_empty());
        }

        for kind in AiProviderKind::HTTP_PROVIDERS {
            assert!(!kind.is_cli() && !kind.is_mcp());
            assert!(!kind.default_base_url().is_empty());
            assert!(!kind.default_model().is_empty());
            assert!(!kind.preset_models().is_empty());
        }

        for kind in AiProviderKind::CLI_PROVIDERS {
            assert!(kind.is_cli());
            assert!(!kind.requires_api_key());
            if *kind != AiProviderKind::CustomCli {
                assert!(!kind.default_cli_command().is_empty());
            }
        }

        assert!(AiProviderKind::McpHttp.is_mcp());
        assert!(!AiProviderKind::McpHttp.requires_api_key());
        assert!(!AiProviderKind::McpHttp.default_base_url().is_empty());
        assert_eq!(ai_cli_default_chip_label(Language::Vi), "Mặc định CLI");
        assert!(ai_cli_detected_label(Language::Vi, "C:\\agy.exe").contains("C:\\agy.exe"));

        // Built-in MCP Server UI helpers
        assert_eq!(mcp_server_running_pill(Language::Vi, 3847), "● Đang chạy :3847");
        assert_eq!(mcp_server_stopped_pill(Language::Vi), "○ Đã tắt");
        let (s1, s2, s3) = mcp_server_setup_steps(Language::Vi, 3847);
        assert!(s1.contains("127.0.0.1:3847"));
        assert!(s2.contains("256-bit"));
        assert!(s3.contains("gemini.google.com"));

        // Multiple Built-in Themes + External Theme Plugins UI helpers
        assert_eq!(builtin_themes().len(), 12);
        assert_eq!(theme_dark_light_badge(Language::Vi, true), "Tối");
        assert_eq!(theme_dark_light_badge(Language::Vi, false), "Sáng");
        assert_eq!(theme_dark_light_badge(Language::En, true), "Dark");
        let c = rgba_to_color([0.5, 0.25, 0.75, 1.0]);
        assert!((c.r - 0.5).abs() < 1e-6 && (c.b - 0.75).abs() < 1e-6);

        let sample_plugin = LoadedThemePlugin {
            id: "plugin:ocean".to_string(),
            slug: "ocean".to_string(),
            name: "Ocean".to_string(),
            author: "THK".to_string(),
            version: "1.0".to_string(),
            description: "Deep blue".to_string(),
            base: "tokyo-night".to_string(),
            is_dark: true,
            colors: std::collections::HashMap::new(),
            preview: ThemePreviewSwatches {
                header_bg: [0.0, 0.0, 0.0, 1.0],
                sidebar_bg: [0.1, 0.1, 0.1, 1.0],
                timeline_bg: [0.2, 0.2, 0.2, 1.0],
                accent_primary: [0.3, 0.6, 0.9, 1.0],
                text_primary: [1.0, 1.0, 1.0, 1.0],
            },
            file_path: std::path::PathBuf::from("ocean.json"),
        };
        assert_eq!(
            format_plugin_meta(&sample_plugin, Language::Vi),
            "THK · v1.0 · Nền: tokyo-night"
        );

        // Plugins & Modules tab UI helpers
        assert_eq!(plugins_tab_label(Language::Vi), "Plugin");
        assert_eq!(plugins_tab_label(Language::En), "Plugins");
        assert_eq!(plugins_tab_label(Language::Ja), "プラグイン");
        assert!(plugins_count_badge_label(Language::Vi, 2, 1).contains("2 Plugin"));
        let mut bundled_theme = sample_plugin.clone();
        bundled_theme.file_path = std::path::PathBuf::from("C:/tmp/plugins/devkit/plugin.json");
        assert!(is_plugin_bundled_theme(
            &bundled_theme,
            &[sample_plugin.clone()],
            std::path::Path::new("C:/tmp/plugins")
        ));
        assert!(!is_plugin_bundled_theme(
            &sample_plugin,
            &[sample_plugin.clone()],
            std::path::Path::new("C:/tmp/plugins")
        ));

        // My Profile Settings UI helpers
        assert_eq!(
            next_privacy_scope(ProfilePrivacyScope::Public),
            ProfilePrivacyScope::Contact
        );
        assert_eq!(
            next_privacy_scope(ProfilePrivacyScope::Contact),
            ProfilePrivacyScope::Public
        );
        for lang in [Language::Vi, Language::En, Language::Ja] {
            assert_ne!(
                privacy_scope_label(lang, ProfilePrivacyScope::Public),
                privacy_scope_label(lang, ProfilePrivacyScope::Contact)
            );
            assert_ne!(
                profile_edit_button_label(lang, false),
                profile_edit_button_label(lang, true)
            );
            assert_ne!(
                profile_cwid_status_label(lang, true),
                profile_cwid_status_label(lang, false)
            );
            assert!(!profile_save_button_label(lang).is_empty());
            assert!(!profile_org_locked_label(lang).is_empty());
            assert!(!font_chatwork_web_desc(lang).is_empty());
        }
    }
}
