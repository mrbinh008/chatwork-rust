//! Collapsible Right Room Info panel (`roomMainContent__roomInfo`) in Iced 0.14.
//!
//! Features (100% Web Chatwork + THK Toolkit):
//! 1. THK Quick Leave card for Attendance rooms (rendered even when room is read-only)
//! 2. Room Description rendered via `message_card::render_bbcode_nodes` + inline Edit mode
//!    with dedicated THK Formatting Toolbar (Info, Title, Code, HR, Preview)
//! 3. Room Tasks section matching live Chatwork Web `#_roomTask` 1:1: `Tasks (N)` header,
//!    full-width white `"Add Task"` bar, `"Show tasks assigned to me"` checkbox + Open/Done
//!    toggle, `myTasks`-first ordering, and white bordered task cards with web BBCode rendering,
//!    Requester/Assignee 24px avatar + org rows, Progress `0/1`/`1/1`, `M/D/YYYY` due date +
//!    crimson `Past` pill, rectangular Done/Reopen button, and Jump/Delete actions
//! 4. Quick Files section (up to 6 recent files with preview/download) + "Mở Quản lý file"
//! 5. Room Members list with accent-insensitive search, Admin / Member / Read-only badges,
//!    and click-to-open Member Action & Profile dialog

use chrono::{Datelike, Local, TimeZone, Timelike};
use iced::alignment;
use iced::border::{self, Border};
use iced::widget::{
    button, checkbox, column, container, image, rich_text, row, rule, scrollable, space, span,
    stack, text, text_editor, text_input, tooltip,
};
use iced::{Background, Color, ContentFit, Element, Font, Length, Padding, Theme};

use crate::config::{AiConfig, AiProviderKind, ToolbarButtonKind};
use crate::domain::bbcode::{lookup_dtext, parse_bbcode, BbNode};
use crate::domain::i18n::{strings, Language};
use crate::domain::mention::normalize_search;
use crate::domain::shortcuts::{KeyCombo, ShortcutAction, ShortcutMap};
use crate::ui::composer::format_tool_tooltip;
use crate::ui::icons;
use crate::ui::message_card::{
    format_file_size, render_avatar, render_bbcode_nodes, resolve_best_sender_name, resolved_lang,
    styled_tooltip,
};
use crate::ui::state::{
    AiDraftTone, FileCategory, FileItem, NativeAppState, PreviewTarget, RoomInfoSection, RoomItem,
    RoomMember, RoomRole, RoomTaskFilter, SettingsTab, TaskGroupMember, TaskItem, TaskLimitType,
    TaskStatus, UiMessage,
};
use crate::ui::theme::{self, ChatworkPalette};

/// Authentic Chatwork Web (`www.chatwork.com` Maruni UI) tokens for the Right Room Info column.
#[derive(Debug, Clone, Copy, PartialEq)]
struct RightColumnWebPalette {
    column_bg: Color,
    section_header_ink: Color,
    card_bg: Color,
    card_border: Color,
    my_task_bg: Color,
    my_task_border: Color,
    my_task_divider: Color,
    done_task_bg: Color,
    done_task_border: Color,
    done_btn_bg: Color,
    done_btn_hover_bg: Color,
    done_btn_border: Color,
    done_btn_hover_border: Color,
    row_hairline: Color,
}

fn right_column_web_palette(is_dark: bool) -> RightColumnWebPalette {
    if is_dark {
        RightColumnWebPalette {
            column_bg: theme::hex(0x0D1723),
            section_header_ink: theme::hex(0x86A9BB),
            card_bg: theme::hex(0x182D46),
            card_border: theme::hex(0x203650),
            my_task_bg: theme::hex(0x013738),
            my_task_border: theme::hex(0x00856A),
            my_task_divider: theme::hex(0x0E524F),
            done_task_bg: theme::hex(0x111F30),
            done_task_border: theme::hex(0x203650),
            done_btn_bg: theme::hex(0x182D46),
            done_btn_hover_bg: theme::hex(0x1F3552),
            done_btn_border: theme::hex(0x36506E),
            done_btn_hover_border: theme::hex(0x78A7FF),
            row_hairline: theme::hex(0x203650),
        }
    } else {
        RightColumnWebPalette {
            column_bg: theme::hex(0xEBEFF4),
            section_header_ink: theme::hex(0x436475),
            card_bg: theme::hex(0xFFFFFF),
            card_border: theme::hex(0xD2DBE5),
            my_task_bg: theme::hex(0xE4F6F3),
            my_task_border: theme::hex(0x57CAB3),
            my_task_divider: theme::hex(0xB8E4DC),
            done_task_bg: theme::hex(0xEBEFF4),
            done_task_border: theme::hex(0xD2DBE5),
            done_btn_bg: theme::hex(0xF8FAFC),
            done_btn_hover_bg: theme::hex(0xFFFFFF),
            done_btn_border: theme::hex(0x8BA0B9),
            done_btn_hover_border: theme::hex(0x2A477F),
            row_hairline: theme::hex(0xEBEFF4),
        }
    }
}

fn web_framed_card_style(
    rp: RightColumnWebPalette,
    text_color: Color,
) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(rp.card_bg)),
        text_color: Some(text_color),
        border: Border {
            color: rp.card_border,
            width: 1.0,
            radius: 4.0.into(),
        },
        snap: true,
        ..container::Style::default()
    }
}

fn web_count_badge_style(rp: RightColumnWebPalette) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(rp.card_bg)),
        text_color: Some(rp.section_header_ink),
        border: Border {
            color: rp.card_border,
            width: 1.0,
            radius: 4.0.into(),
        },
        snap: true,
        ..container::Style::default()
    }
}

fn web_bordered_action_button_style(
    rp: RightColumnWebPalette,
    text_color: Color,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme: &Theme, status: button::Status| {
        let (bg, border_c) = match status {
            button::Status::Hovered | button::Status::Pressed => {
                (rp.done_btn_hover_bg, rp.done_btn_hover_border)
            }
            _ => (rp.done_btn_bg, rp.done_btn_border),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color,
            border: Border {
                color: border_c,
                width: 1.0,
                radius: 4.0.into(),
            },
            snap: true,
            ..button::Style::default()
        }
    }
}

fn wrap_room_info_column<'a>(
    content: Element<'a, UiMessage>,
    panel_width: f32,
    web_ui: bool,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    if web_ui {
        let rp = right_column_web_palette(p.is_dark);
        let col_bg = rp.column_bg;
        let fg = p.text_primary;
        // Live www.chatwork.com separates #F8FAFC timeline from #EBEFF4 right column purely
        // via clean tonal contrast (no harsh 1px vertical divider line).
        container(content)
            .width(Length::Fixed(panel_width))
            .height(Length::Fill)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(col_bg)),
                text_color: Some(fg),
                border: Border::default(),
                snap: true,
                ..container::Style::default()
            })
            .into()
    } else {
        container(content)
            .width(Length::Fixed(panel_width))
            .height(Length::Fill)
            .style(theme::room_info_panel)
            .into()
    }
}

/// Render the collapsible right-hand Room Info panel.
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let web_ui = theme::is_chatwork_web_ui_mode();
    let lang = resolved_lang(state);
    let s = strings(lang);

    let panel_width = state.effective_right_panel_width().max(210.0);

    let Some(room) = state.active_room() else {
        let empty = container(
            text(s.select_room_prompt)
                .size(13.0)
                .color(if web_ui {
                    right_column_web_palette(p.is_dark).section_header_ink
                } else {
                    p.text_muted
                })
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .padding(16)
        .into();
        return wrap_room_info_column(empty, panel_width, web_ui, &p);
    };

    let mut sections = column![].spacing(0.0).width(Length::Fill);

    // 1. THK Quick Leave Card (always visible on Attendance rooms, even if read-only!)
    let show_quick_leave = room.is_attendance_room()
        || (state.config.has_room_toolbar_override(room.room_id)
            && state
                .config
                .effective_toolbar(Some(room.room_id))
                .quick_leave);
    if show_quick_leave {
        sections = sections
            .push(render_quick_leave_section(state, &p, lang, web_ui))
            .push(rule::horizontal(1).style(theme::subtle_rule));
    }

    // 1b. Trợ lý AI (Chatwork AI-style assistant) when enabled in settings
    if state.config.ai.enabled {
        sections = sections
            .push(render_ai_assistant_section(state, &p, lang, web_ui))
            .push(rule::horizontal(1).style(theme::subtle_rule));
    }

    // 2. Room Description (BBCode display + inline edit mode with THK Formatting Toolbar)
    sections = sections
        .push(render_description_section(state, &p, lang, room, web_ui))
        .push(rule::horizontal(1).style(theme::subtle_rule));

    // 3. Room Tasks
    sections = sections
        .push(render_tasks_section(state, &p, lang, room, web_ui))
        .push(rule::horizontal(1).style(theme::subtle_rule));

    // 4. Quick Files + "Mở Quản lý file"
    sections = sections
        .push(render_files_section(state, &p, lang, room, web_ui))
        .push(rule::horizontal(1).style(theme::subtle_rule));

    // 5. Room Members
    sections = sections.push(render_members_section(state, &p, lang, room, web_ui));

    let body = scrollable(sections)
        .width(Length::Fill)
        .height(Length::Fill)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .into();

    wrap_room_info_column(body, panel_width, web_ui, &p)
}

// =============================================================================
// 1. THK Quick Leave Card
// =============================================================================

fn render_quick_leave_section<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    web_ui: bool,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let rp = right_column_web_palette(p.is_dark);
    let shortcuts = ShortcutMap::from_legacy_map(&state.config.custom_shortcuts);
    let leave_combo = state
        .config
        .custom_shortcuts
        .get(ToolbarButtonKind::QuickLeave.id())
        .or_else(|| {
            state
                .config
                .custom_shortcuts
                .get(ShortcutAction::Leave.key_id())
        })
        .and_then(|raw| KeyCombo::parse(raw))
        .unwrap_or_else(|| shortcuts.get(ShortcutAction::Leave))
        .format_for_current_os();

    let shortcut_pill: Element<'a, UiMessage> = if web_ui {
        container(
            text(leave_combo)
                .size(10.0)
                .font(theme::font_mono())
                .color(rp.section_header_ink),
        )
        .padding([1, 5])
        .style(web_count_badge_style(rp))
        .into()
    } else {
        container(
            text(leave_combo)
                .size(10.0)
                .font(theme::font_mono())
                .color(p.text_secondary),
        )
        .padding([1, 5])
        .style(theme::muted_badge)
        .into()
    };

    let header = row![
        text(s.quick_leave_title)
            .size(if web_ui { 12.0 } else { 11.0 })
            .font(if web_ui {
                theme::font_semibold()
            } else {
                theme::font_bold()
            })
            .color(p.tag_to_fg)
            .shaping(text::Shaping::Advanced),
        space::horizontal(),
        shortcut_pill,
    ]
    .spacing(6.0)
    .align_y(alignment::Vertical::Center);

    let success_color = p.success;
    let success_fg = theme::contrast_text_for(success_color);
    let btn_radius = if web_ui { 4.0 } else { 6.0 };
    let action_btn = button(
        row![
            icons::icon(icons::leave(), 15.0, success_fg),
            text(s.quick_leave_button)
                .size(13.0)
                .font(theme::font_semibold())
                .color(success_fg)
                .shaping(text::Shaping::Advanced),
            space::horizontal(),
            icons::icon(icons::external_link(), 13.0, success_fg),
        ]
        .spacing(8.0)
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([8, 10])
    .style(move |_theme: &Theme, status: button::Status| {
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => Color {
                r: (success_color.r * 0.88).clamp(0.0, 1.0),
                g: (success_color.g * 0.88).clamp(0.0, 1.0),
                b: (success_color.b * 0.88).clamp(0.0, 1.0),
                a: 1.0,
            },
            _ => success_color,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: theme::contrast_text_for(bg),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: btn_radius.into(),
            },
            ..button::Style::default()
        }
    })
    .on_press(UiMessage::OpenQuickLeaveMiniApp);

    let card_inner = column![
        header,
        action_btn,
        text(s.quick_leave_hint)
            .size(11.0)
            .color(if web_ui {
                rp.section_header_ink
            } else {
                p.text_secondary
            })
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(6.0)
    .width(Length::Fill);

    let card: Element<'a, UiMessage> = if web_ui {
        let ql_bg = p.quick_leave_bg;
        let ql_border = p.quick_leave_border;
        let ql_fg = p.text_primary;
        container(card_inner)
            .width(Length::Fill)
            .padding([10, 10])
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(ql_bg)),
                text_color: Some(ql_fg),
                border: Border {
                    color: ql_border,
                    width: 1.0,
                    radius: 4.0.into(),
                },
                snap: true,
                ..container::Style::default()
            })
            .into()
    } else {
        container(card_inner)
            .width(Length::Fill)
            .padding([10, 10])
            .style(theme::quick_leave_card)
            .into()
    };

    container(card)
        .width(Length::Fill)
        .padding([10, 12])
        .into()
}

// =============================================================================
// 1b. Trợ lý AI (Chatwork AI Assistant Section)
// =============================================================================

fn format_ai_header_badge(ai_cfg: &AiConfig) -> (String, String) {
    let provider = ai_cfg.provider;
    let provider_name = provider.display_name();
    let effective_model = ai_cfg.effective_model();
    let model_trimmed = effective_model.trim();

    if provider.is_cli() {
        let cmd = ai_cfg.effective_cli_command();
        let cmd_trimmed = cmd.trim();
        let concise_cli = match provider {
            AiProviderKind::AgyCli => "agy CLI".to_string(),
            AiProviderKind::CodexCli => "codex CLI".to_string(),
            AiProviderKind::ClaudeCli => "claude CLI".to_string(),
            AiProviderKind::GeminiCli => "gemini CLI".to_string(),
            AiProviderKind::CustomCli => {
                if !cmd_trimmed.is_empty() {
                    cmd_trimmed.to_string()
                } else {
                    "Custom CLI".to_string()
                }
            }
            _ => provider_name.to_string(),
        };
        let label = if !model_trimmed.is_empty() {
            model_trimmed.to_string()
        } else {
            concise_cli
        };
        let tip = if !model_trimmed.is_empty() {
            format!("{provider_name} · {model_trimmed}")
        } else if !cmd_trimmed.is_empty() {
            format!("{provider_name} ({cmd_trimmed})")
        } else {
            provider_name.to_string()
        };
        (label, tip)
    } else if provider.is_gemini_web() {
        let label = if !model_trimmed.is_empty() {
            model_trimmed.to_string()
        } else {
            AiProviderKind::GeminiWeb.default_model().to_string()
        };
        let tip = format!("{provider_name} · {label}");
        (label, tip)
    } else if provider.is_mcp() {
        let tool = ai_cfg.mcp_tool_name.trim();
        let label = if !tool.is_empty() {
            format!("MCP · {tool}")
        } else {
            "MCP".to_string()
        };
        let url = ai_cfg.effective_base_url();
        let tip = if !tool.is_empty() && !url.trim().is_empty() {
            format!("{provider_name} · {tool} ({})", url.trim())
        } else if !tool.is_empty() {
            format!("{provider_name} · {tool}")
        } else if !url.trim().is_empty() {
            format!("{provider_name} ({})", url.trim())
        } else {
            provider_name.to_string()
        };
        (label, tip)
    } else {
        let label = if !model_trimmed.is_empty() {
            model_trimmed.to_string()
        } else {
            provider_name.to_string()
        };
        let tip = format!("{provider_name} · {label}");
        (label, tip)
    }
}

fn format_ai_unconfigured_notice(ai_cfg: &AiConfig, lang: Language) -> String {
    let provider = ai_cfg.provider;
    let provider_name = provider.display_name();
    if provider == AiProviderKind::Cloudflare {
        if !ai_cfg.cloudflare_endpoint_ready() {
            match lang {
                Language::Vi => {
                    "Chưa nhập Cloudflare Account ID hoặc URL AI Gateway cho Cloudflare Workers AI."
                        .to_string()
                }
                Language::Ja => {
                    "Cloudflare Workers AI の Account ID または AI Gateway URL が未設定です。"
                        .to_string()
                }
                Language::En => {
                    "Cloudflare Account ID or AI Gateway URL is not configured for Cloudflare Workers AI."
                        .to_string()
                }
            }
        } else {
            match lang {
                Language::Vi => "Chưa cấu hình Cloudflare API Token.".to_string(),
                Language::Ja => "Cloudflare API トークンが未設定です。".to_string(),
                Language::En => "Cloudflare API Token is not configured.".to_string(),
            }
        }
    } else if provider.is_cli() {
        match lang {
            Language::Vi => {
                "Chưa nhập lệnh CLI cho Custom CLI. Mở Cài đặt để nhập lệnh CLI và sử dụng Trợ lý AI."
                    .to_string()
            }
            Language::Ja => {
                "Custom CLI のコマンドが未設定です。設定からコマンドを入力すると AI アシスタントを使用できます。"
                    .to_string()
            }
            Language::En => {
                "No CLI command is configured for Custom CLI. Open Settings to enter a CLI command."
                    .to_string()
            }
        }
    } else if provider.is_gemini_web() {
        match lang {
            Language::Vi => {
                "Chưa nạp Cookie cho Gemini Web. Mở Cài đặt để import file JSON Cookie hoặc dán Cookie Google."
                    .to_string()
            }
            Language::Ja => {
                "Gemini Web の Cookie が未設定です。設定から JSON Cookie をインポートまたは貼り付けてください。"
                    .to_string()
            }
            Language::En => {
                "Gemini Web cookie is not configured. Open Settings to import a Cookie JSON file or paste your Google cookies."
                    .to_string()
            }
        }
    } else if provider.is_mcp() {
        match lang {
            Language::Vi => {
                "Chưa cấu hình MCP URL hoặc chưa chọn Tool MCP. Mở Cài đặt để kết nối MCP Server và chọn công cụ."
                    .to_string()
            }
            Language::Ja => {
                "MCP URL または MCP ツールが未設定です。設定から MCP サーバーに接続してツールを選択してください。"
                    .to_string()
            }
            Language::En => {
                "MCP URL or MCP tool is not configured. Open Settings to connect your MCP Server and select a tool."
                    .to_string()
            }
        }
    } else {
        match lang {
            Language::Vi => format!(
                "Chưa cấu hình API Key cho {provider_name}. Thêm API Key trong Cài đặt để tóm tắt phòng và soạn tin bằng AI."
            ),
            Language::Ja => format!(
                "{provider_name} の API キーが未設定です。設定から API キーを追加すると、要約や下書き作成が使えます。"
            ),
            Language::En => format!(
                "API key is not configured for {provider_name}. Add an API key in Settings to summarize rooms and draft replies."
            ),
        }
    }
}

fn render_ai_assistant_section<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    web_ui: bool,
) -> Element<'a, UiMessage> {
    let is_open = state.room_info.ai_section_open;
    let rp = right_column_web_palette(p.is_dark);
    let chevron = if is_open {
        icons::chevron_down()
    } else {
        icons::chevron_right()
    };

    let ai_accent = if p.is_dark {
        theme::hex(0xC4B5FD)
    } else {
        theme::hex(0x6D28D9)
    };

    let section_title = match lang {
        Language::Vi => "Trợ lý AI",
        Language::Ja => "AI アシスタント",
        Language::En => "AI Assistant",
    };

    let header_chevron_ink = if web_ui {
        rp.section_header_ink
    } else {
        p.text_secondary
    };
    let header_title_ink = if web_ui {
        rp.section_header_ink
    } else {
        p.text_primary
    };
    let header_title_size = if web_ui { 12.0 } else { 14.0 };
    let header_title_font = if web_ui {
        theme::font_semibold()
    } else {
        theme::font_bold()
    };

    let toggle_header = button(
        row![
            icons::icon(chevron, 12.0, header_chevron_ink),
            icons::icon(icons::sparkles(), if web_ui { 13.0 } else { 14.5 }, ai_accent),
            text(section_title)
                .size(header_title_size)
                .font(header_title_font)
                .color(header_title_ink)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5.0)
        .align_y(alignment::Vertical::Center),
    )
    .padding([2, 2])
    .style(theme::ghost_button)
    .on_press(UiMessage::ToggleRoomAiSection);

    let provider = state.config.ai.provider;
    let (badge_full, model_tip) = format_ai_header_badge(&state.config.ai);
    let (short_badge, _) = truncate_display_units(&badge_full, 16);

    let badge_content: Element<'a, UiMessage> = if provider.is_cli() {
        row![
            icons::icon(icons::terminal(), 11.0, ai_accent),
            text(short_badge)
                .size(10.0)
                .font(theme::font_semibold())
                .color(ai_accent)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4.0)
        .align_y(alignment::Vertical::Center)
        .into()
    } else if provider.is_gemini_web() {
        row![
            icons::icon(icons::translate(), 11.0, ai_accent),
            text(short_badge)
                .size(10.0)
                .font(theme::font_semibold())
                .color(ai_accent)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4.0)
        .align_y(alignment::Vertical::Center)
        .into()
    } else if provider.is_mcp() {
        row![
            icons::icon(icons::plug(), 11.0, ai_accent),
            text(short_badge)
                .size(10.0)
                .font(theme::font_semibold())
                .color(ai_accent)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4.0)
        .align_y(alignment::Vertical::Center)
        .into()
    } else {
        text(short_badge)
            .size(10.0)
            .font(theme::font_semibold())
            .color(ai_accent)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced)
            .into()
    };

    let model_pill_box: Element<'a, UiMessage> = if web_ui {
        container(badge_content)
            .padding([2, 6])
            .style(web_count_badge_style(rp))
            .into()
    } else {
        container(badge_content)
            .padding([2, 7])
            .style(theme::ai_badge)
            .into()
    };

    let model_pill = styled_tooltip(model_pill_box, model_tip, tooltip::Position::Left);

    let header_row = row![toggle_header, space::horizontal(), model_pill]
        .spacing(4.0)
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill);

    let mut col = column![header_row].spacing(8.0).width(Length::Fill);

    if is_open {
        if !state.ai_has_credentials() {
            let unconfigured_msg = format_ai_unconfigured_notice(&state.config.ai, lang);
            let config_btn_label = match lang {
                Language::Vi => "Cấu hình AI Provider",
                Language::Ja => "AIプロバイダーを設定",
                Language::En => "Configure AI Provider",
            };
            let config_icon = if provider.is_cli() {
                icons::terminal()
            } else if provider.is_gemini_web() {
                icons::translate()
            } else if provider.is_mcp() {
                icons::plug()
            } else {
                icons::key()
            };

            let setup_inner = column![
                text(unconfigured_msg)
                    .size(12.0)
                    .line_height(1.42)
                    .color(if web_ui {
                        rp.section_header_ink
                    } else {
                        p.text_secondary
                    })
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
                button(
                    row![
                        icons::icon(config_icon, 13.0, p.text_on_accent),
                        text(config_btn_label)
                            .size(12.0)
                            .font(theme::font_semibold())
                            .color(p.text_on_accent)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(6.0)
                    .align_y(alignment::Vertical::Center),
                )
                .padding([5, 10])
                .style(theme::primary_button)
                .on_press(UiMessage::OpenSettingsModal(SettingsTab::Ai)),
            ]
            .spacing(8.0)
            .width(Length::Fill);

            let setup_card: Element<'a, UiMessage> = if web_ui {
                container(setup_inner)
                    .width(Length::Fill)
                    .padding([10, 10])
                    .style(web_framed_card_style(rp, p.text_primary))
                    .into()
            } else {
                container(setup_inner)
                    .width(Length::Fill)
                    .padding([10, 10])
                    .style(theme::ai_card)
                    .into()
            };

            col = col.push(setup_card);
        } else {
            // 2 side-by-side quick action buttons: Tóm tắt phòng & Soạn tin AI
            let sum_label = match lang {
                Language::Vi => "Tóm tắt phòng",
                Language::Ja => "チャット要約",
                Language::En => "AI Summary",
            };
            let draft_label = match lang {
                Language::Vi => "Soạn tin AI",
                Language::Ja => "AI下書き",
                Language::En => "AI Draft",
            };

            let mut sum_btn = button(
                container(
                    row![
                        icons::icon(icons::sparkles(), 14.0, ai_accent),
                        text(sum_label)
                            .size(12.0)
                            .font(theme::font_semibold())
                            .color(p.text_primary)
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(5.0)
                    .align_y(alignment::Vertical::Center),
                )
                .width(Length::Fill)
                .center_x(Length::Fill)
                .clip(true),
            )
            .width(Length::FillPortion(1))
            .padding([6, 6])
            .style(theme::secondary_button);

            if !state.ai.loading {
                sum_btn = sum_btn.on_press(UiMessage::AiSummarizeActiveRoom);
            }

            let draft_active = state.room_info.ai_show_draft_box;
            let draft_btn = button(
                container(
                    row![
                        icons::icon(
                            icons::edit_pencil(),
                            14.0,
                            if draft_active {
                                p.accent_primary
                            } else {
                                ai_accent
                            },
                        ),
                        text(draft_label)
                            .size(12.0)
                            .font(theme::font_semibold())
                            .color(if draft_active {
                                p.accent_primary
                            } else {
                                p.text_primary
                            })
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(5.0)
                    .align_y(alignment::Vertical::Center),
                )
                .width(Length::Fill)
                .center_x(Length::Fill)
                .clip(true),
            )
            .width(Length::FillPortion(1))
            .padding([6, 6])
            .style(move |t, st| {
                if draft_active {
                    theme::toolbar_button(true)(t, st)
                } else {
                    theme::secondary_button(t, st)
                }
            })
            .on_press(UiMessage::AiToggleDraftBox);

            col = col.push(
                row![sum_btn, draft_btn]
                    .spacing(6.0)
                    .width(Length::Fill),
            );

            // Expandable AI Draft composer box
            if state.room_info.ai_show_draft_box {
                let tone_chips: Vec<Element<'a, UiMessage>> = AiDraftTone::ALL
                    .iter()
                    .copied()
                    .map(|tone| {
                        let is_sel = tone == state.room_info.ai_draft_tone;
                        button(
                            text(tone.label(lang))
                                .size(10.5)
                                .font(theme::font_semibold())
                                .shaping(text::Shaping::Advanced),
                        )
                        .padding([3, 7])
                        .style(theme::filter_pill_button(is_sel))
                        .on_press(UiMessage::AiDraftToneChanged(tone))
                        .into()
                    })
                    .collect();

                let prompt_placeholder = match lang {
                    Language::Vi => "Nhập ý chính muốn AI soạn…",
                    Language::Ja => "AIに作成してほしい内容を入力…",
                    Language::En => "Describe what you want to write…",
                };
                let prompt_input = text_input(prompt_placeholder, &state.room_info.ai_draft_prompt)
                    .on_input(UiMessage::AiDraftPromptChanged)
                    .on_submit(UiMessage::AiRunDraftMessage)
                    .size(12.0)
                    .padding([6, 8])
                    .style(theme::search_input);

                let gen_label = match lang {
                    Language::Vi => "Tạo bản nháp",
                    Language::Ja => "下書きを作成",
                    Language::En => "Generate Draft",
                };
                let mut gen_btn = button(
                    container(
                        row![
                            icons::icon(icons::sparkles(), 13.0, p.text_on_accent),
                            text(gen_label)
                                .size(12.0)
                                .font(theme::font_semibold())
                                .color(p.text_on_accent)
                                .shaping(text::Shaping::Advanced),
                        ]
                        .spacing(5.0)
                        .align_y(alignment::Vertical::Center),
                    )
                    .width(Length::Fill)
                    .center_x(Length::Fill),
                )
                .width(Length::Fill)
                .padding([6, 10])
                .style(theme::primary_button);

                if !state.ai.loading {
                    gen_btn = gen_btn.on_press(UiMessage::AiRunDraftMessage);
                }

                let draft_inner = column![
                    row(tone_chips)
                        .spacing(4.0)
                        .wrap()
                        .vertical_spacing(4.0),
                    prompt_input,
                    gen_btn,
                ]
                .spacing(7.0)
                .width(Length::Fill);

                let draft_card: Element<'a, UiMessage> = if web_ui {
                    container(draft_inner)
                        .width(Length::Fill)
                        .padding([8, 9])
                        .style(web_framed_card_style(rp, p.text_primary))
                        .into()
                } else {
                    container(draft_inner)
                        .width(Length::Fill)
                        .padding([8, 9])
                        .style(theme::ai_card)
                        .into()
                };

                col = col.push(draft_card);
            }

            // Loading banner
            if state.ai.loading {
                let loading_text = if state.ai.active_label.trim().is_empty() {
                    match lang {
                        Language::Vi => "Đang xử lý với AI…",
                        Language::Ja => "AIが処理中…",
                        Language::En => "Working with AI…",
                    }
                    .to_string()
                } else {
                    state.ai.active_label.clone()
                };
                let loading_row = row![
                    icons::icon_rotated(
                        icons::refresh(),
                        14.0,
                        ai_accent,
                        state.animation_spin_radians(),
                    ),
                    text(loading_text)
                        .size(12.0)
                        .font(theme::font_semibold())
                        .color(ai_accent)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(6.0)
                .align_y(alignment::Vertical::Center)
                .width(Length::Fill);
                let loading_banner: Element<'a, UiMessage> = if web_ui {
                    container(loading_row)
                        .width(Length::Fill)
                        .padding([7, 9])
                        .style(web_framed_card_style(rp, p.text_primary))
                        .into()
                } else {
                    container(loading_row)
                        .width(Length::Fill)
                        .padding([7, 9])
                        .style(theme::ai_card)
                        .into()
                };
                col = col.push(loading_banner);
            }

            // Error banner with quick link to AI Settings
            if let Some(err) = &state.ai.error {
                let err_bg = p.danger_soft;
                let err_fg = p.danger;
                let err_border = Color {
                    a: 0.35,
                    ..p.danger
                };
                let err_radius = if web_ui { 4.0 } else { 6.0 };
                let settings_btn_label = match lang {
                    Language::Vi => "Cài đặt AI",
                    Language::Ja => "AI設定",
                    Language::En => "AI Settings",
                };
                col = col.push(
                    container(
                        column![
                            row![
                                icons::icon(icons::alert(), 13.0, err_fg),
                                text(err.clone())
                                    .size(12.0)
                                    .line_height(1.4)
                                    .color(err_fg)
                                    .wrapping(text::Wrapping::WordOrGlyph)
                                    .shaping(text::Shaping::Advanced),
                            ]
                            .spacing(5.0)
                            .align_y(alignment::Vertical::Top)
                            .width(Length::Fill),
                            button(
                                text(settings_btn_label)
                                    .size(11.0)
                                    .font(theme::font_semibold())
                                    .color(p.accent_primary)
                                    .shaping(text::Shaping::Advanced),
                            )
                            .padding([3, 8])
                            .style(theme::secondary_button)
                            .on_press(UiMessage::OpenSettingsModal(SettingsTab::Ai)),
                        ]
                        .spacing(6.0)
                        .width(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([8, 9])
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(err_bg)),
                        text_color: Some(err_fg),
                        border: Border {
                            color: err_border,
                            width: 1.0,
                            radius: err_radius.into(),
                        },
                        ..container::Style::default()
                    }),
                );
            }

            // Latest AI Result Card
            if let Some(res) = &state.ai.latest_result {
                let meta_line = format!(
                    "{} · {} ({}ms)",
                    res.provider_label, res.model, res.latency_ms
                );
                let close_tip = match lang {
                    Language::Vi => "Đóng kết quả",
                    Language::Ja => "結果を閉じる",
                    Language::En => "Clear result",
                };
                let close_btn = button(icons::icon(icons::close(), 12.0, p.text_secondary))
                    .padding([2, 4])
                    .style(theme::ghost_button)
                    .on_press(UiMessage::AiClearResult);

                let res_header = row![
                    text(res.title.clone())
                        .size(12.0)
                        .font(theme::font_bold())
                        .color(p.text_primary)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                    space::horizontal(),
                    styled_tooltip(close_btn, close_tip, tooltip::Position::Left),
                ]
                .spacing(6.0)
                .align_y(alignment::Vertical::Center)
                .width(Length::Fill);

                let mut action_btns: Vec<Element<'a, UiMessage>> = Vec::with_capacity(2);
                if res.insertable {
                    let insert_label = match lang {
                        Language::Vi => "Chèn vào ô chat",
                        Language::Ja => "チャットに挿入",
                        Language::En => "Insert to chat",
                    };
                    action_btns.push(
                        button(
                            text(insert_label)
                                .size(11.0)
                                .font(theme::font_semibold())
                                .color(p.text_on_accent)
                                .shaping(text::Shaping::Advanced),
                        )
                        .padding([4, 9])
                        .style(theme::primary_button)
                        .on_press(UiMessage::AiInsertResultToComposer(res.content.clone()))
                        .into(),
                    );
                }

                let copy_label = match lang {
                    Language::Vi => "Sao chép",
                    Language::Ja => "コピー",
                    Language::En => "Copy",
                };
                action_btns.push(
                    button(
                        row![
                            icons::icon(icons::copy(), 12.0, p.text_secondary),
                            text(copy_label)
                                .size(11.0)
                                .font(theme::font_semibold())
                                .color(p.text_primary)
                                .shaping(text::Shaping::Advanced),
                        ]
                        .spacing(4.0)
                        .align_y(alignment::Vertical::Center),
                    )
                    .padding([4, 9])
                    .style(theme::secondary_button)
                    .on_press(UiMessage::AiCopyResult(res.content.clone()))
                    .into(),
                );

                let result_inner = column![
                    res_header,
                    text(meta_line)
                        .size(if web_ui { 11.0 } else { 10.5 })
                        .color(if web_ui {
                            rp.section_header_ink
                        } else {
                            p.text_muted
                        })
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                    rule::horizontal(1).style(theme::subtle_rule),
                    text(res.content.clone())
                        .size(if web_ui { 13.0 } else { 12.0 })
                        .line_height(1.45)
                        .color(p.text_primary)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                    row(action_btns)
                        .spacing(6.0)
                        .align_y(alignment::Vertical::Center)
                        .wrap()
                        .vertical_spacing(5.0),
                ]
                .spacing(6.0)
                .width(Length::Fill);

                let result_card: Element<'a, UiMessage> = if web_ui {
                    container(result_inner)
                        .width(Length::Fill)
                        .padding([10, 11])
                        .style(web_framed_card_style(rp, p.text_primary))
                        .into()
                } else {
                    container(result_inner)
                        .width(Length::Fill)
                        .padding([9, 10])
                        .style(theme::ai_card)
                        .into()
                };

                col = col.push(result_card);
            }

            // Recent Results Accordion + Clear All / Per-Item Delete History Controls
            if !state.ai.recent_results.is_empty() {
                let rec_count = state.ai.recent_results.len();
                let rec_label = match lang {
                    Language::Vi => format!("Kết quả gần đây ({rec_count})"),
                    Language::Ja => format!("最近の結果 ({rec_count})"),
                    Language::En => format!("Recent results ({rec_count})"),
                };
                let clear_history_label = match lang {
                    Language::Vi => "Xóa lịch sử",
                    Language::Ja => "履歴を削除",
                    Language::En => "Clear history",
                };
                let clear_history_tip = match lang {
                    Language::Vi => "Xóa toàn bộ lịch sử kết quả AI",
                    Language::Ja => "AIの結果履歴をすべて削除",
                    Language::En => "Clear all AI result history",
                };
                let rec_chevron = if state.room_info.ai_show_recent {
                    icons::chevron_down()
                } else {
                    icons::chevron_right()
                };
                let rec_header_ink = if web_ui {
                    rp.section_header_ink
                } else {
                    p.text_secondary
                };

                let rec_toggle_btn = button(
                    row![
                        icons::icon(rec_chevron, 12.0, rec_header_ink),
                        text(rec_label)
                            .size(12.0)
                            .font(theme::font_semibold())
                            .color(rec_header_ink)
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(5.0)
                    .align_y(alignment::Vertical::Center),
                )
                .padding([3, 4])
                .style(theme::ghost_button)
                .on_press(UiMessage::AiToggleRecentResults);

                let clear_history_btn = styled_tooltip(
                    button(
                        row![
                            icons::icon(icons::trash(), 12.0, p.danger),
                            text(clear_history_label)
                                .size(11.0)
                                .font(theme::font_semibold())
                                .color(p.danger)
                                .wrapping(text::Wrapping::None)
                                .shaping(text::Shaping::Advanced),
                        ]
                        .spacing(4.0)
                        .align_y(alignment::Vertical::Center),
                    )
                    .padding([3, 6])
                    .style(theme::ghost_button)
                    .on_press(UiMessage::AiClearRecentResults),
                    clear_history_tip,
                    tooltip::Position::Left,
                );

                col = col.push(
                    row![rec_toggle_btn, space::horizontal(), clear_history_btn]
                        .spacing(6.0)
                        .align_y(alignment::Vertical::Center)
                        .width(Length::Fill),
                );

                if state.room_info.ai_show_recent {
                    let active_id = state.ai.latest_result.as_ref().map(|r| r.id);
                    let delete_item_tip = match lang {
                        Language::Vi => "Xóa mục này",
                        Language::Ja => "この履歴を削除",
                        Language::En => "Delete item",
                    };
                    let mut rec_list = column![].spacing(4.0).width(Length::Fill);
                    for entry in &state.ai.recent_results {
                        let is_selected = active_id == Some(entry.id);
                        let (title_short, _) = truncate_display_units(&entry.title, 26);
                        let sub = format!("{} · {}", entry.room_name, entry.model);
                        let (sub_short, _) = truncate_display_units(&sub, 30);

                        let select_btn = button(
                            column![
                                container(
                                    text(title_short)
                                        .size(12.0)
                                        .font(if is_selected {
                                            theme::font_bold()
                                        } else {
                                            theme::font_semibold()
                                        })
                                        .color(if is_selected {
                                            ai_accent
                                        } else {
                                            p.text_primary
                                        })
                                        .wrapping(text::Wrapping::None)
                                        .shaping(text::Shaping::Advanced),
                                )
                                .width(Length::Fill)
                                .clip(true),
                                container(
                                    text(sub_short)
                                        .size(10.0)
                                        .color(p.text_muted)
                                        .wrapping(text::Wrapping::None)
                                        .shaping(text::Shaping::Advanced),
                                )
                                .width(Length::Fill)
                                .clip(true),
                            ]
                            .spacing(1.5)
                            .width(Length::Fill),
                        )
                        .width(Length::Fill)
                        .padding([5, 8])
                        .style(move |t, st| {
                            if is_selected {
                                theme::toolbar_button(true)(t, st)
                            } else {
                                theme::secondary_button(t, st)
                            }
                        })
                        .on_press(UiMessage::AiSelectRecentResult(entry.id));

                        let del_item_btn = styled_tooltip(
                            button(icons::icon(icons::trash(), 12.0, p.text_muted))
                                .padding([6, 6])
                                .style(theme::ghost_button)
                                .on_press(UiMessage::AiDeleteRecentResult(entry.id)),
                            delete_item_tip,
                            tooltip::Position::Left,
                        );

                        rec_list = rec_list.push(
                            row![select_btn, del_item_btn]
                                .spacing(4.0)
                                .align_y(alignment::Vertical::Center)
                                .width(Length::Fill),
                        );
                    }
                    col = col.push(rec_list);
                }
            }
        }
    }

    container(col).width(Length::Fill).padding([10, 12]).into()
}

// =============================================================================
// 2. Room Description (BBCode + Inline Edit with THK Formatting Toolbar)
// =============================================================================

fn render_description_section<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    room: &'a RoomItem,
    web_ui: bool,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let rp = right_column_web_palette(p.is_dark);
    let editing = state.room_info.editing_description;

    let header_icon_ink = if web_ui {
        rp.section_header_ink
    } else {
        p.text_secondary
    };
    let header_text_ink = if web_ui {
        rp.section_header_ink
    } else {
        p.text_primary
    };

    let mut header = row![
        icons::icon(icons::info_box(), if web_ui { 13.0 } else { 14.0 }, header_icon_ink),
        text(s.room_description)
            .size(if web_ui { 12.0 } else { 13.0 })
            .font(if web_ui {
                theme::font_semibold()
            } else {
                theme::font_bold()
            })
            .color(header_text_ink)
            .shaping(text::Shaping::Advanced),
        space::horizontal(),
    ]
    .spacing(6.0)
    .align_y(alignment::Vertical::Center);

    if !editing && !room.is_readonly() {
        let edit_btn = button(icons::icon(icons::edit(), if web_ui { 13.0 } else { 13.5 }, header_icon_ink))
            .padding([3, 5])
            .style(theme::ghost_button)
            .on_press(UiMessage::StartEditRoomDescription);
        header = header.push(styled_tooltip(
            edit_btn,
            s.edit_description,
            tooltip::Position::Left,
        ));
    }

    let mut content_col = column![header].spacing(8.0).width(Length::Fill);

    if editing {
        let shortcuts = ShortcutMap::from_legacy_map(&state.config.custom_shortcuts);
        let fmt_buttons: &[(ToolbarButtonKind, ShortcutAction, iced::widget::svg::Handle)] = &[
            (ToolbarButtonKind::Info, ShortcutAction::Info, icons::info_box()),
            (
                ToolbarButtonKind::Title,
                ShortcutAction::InfoTitle,
                icons::title_tag(),
            ),
            (ToolbarButtonKind::Code, ShortcutAction::Code, icons::code()),
            (ToolbarButtonKind::Hr, ShortcutAction::Hr, icons::hr_line()),
        ];

        let mut tb = row![].spacing(3.0).align_y(alignment::Vertical::Center);
        for &(kind, action, ref handle) in fmt_buttons {
            let tip = format_tool_tooltip(state, &shortcuts, kind, action, lang);
            let btn = button(icons::icon(handle.clone(), 15.0, header_icon_ink))
                .padding([4, 5])
                .style(theme::toolbar_button(false))
                .on_press(UiMessage::RoomDescriptionFormat(kind));
            tb = tb.push(styled_tooltip(btn, tip, tooltip::Position::Top));
        }

        let preview_tip = format_tool_tooltip(
            state,
            &shortcuts,
            ToolbarButtonKind::Preview,
            ShortcutAction::Preview,
            lang,
        );
        let preview_btn = button(icons::icon(icons::preview(), 15.0, p.accent_primary))
            .padding([4, 5])
            .style(theme::toolbar_button(false))
            .on_press(UiMessage::OpenMessagePreview(PreviewTarget::RoomDescription));
        tb = tb.push(styled_tooltip(preview_btn, preview_tip, tooltip::Position::Top));

        let editor = text_editor(&state.room_info.description_editor)
            .placeholder(s.room_description)
            .on_action(UiMessage::RoomDescriptionAction)
            .height(Length::Fixed(130.0))
            .padding([6, 8])
            .size(13.0)
            .wrapping(text::Wrapping::WordOrGlyph)
            .style(theme::description_editor);

        let cancel_btn = button(
            text(s.cancel)
                .size(12.0)
                .shaping(text::Shaping::Advanced),
        )
        .padding([5, 10])
        .style(theme::secondary_button)
        .on_press(UiMessage::CancelEditRoomDescription);

        let mut save_btn = button(
            text(if state.room_info.saving_description {
                s.loading
            } else {
                s.save
            })
            .size(12.0)
            .font(theme::font_semibold())
            .color(p.text_on_accent)
            .shaping(text::Shaping::Advanced),
        )
        .padding([5, 12])
        .style(theme::primary_button);

        if !state.room_info.saving_description {
            save_btn = save_btn.on_press(UiMessage::SaveRoomDescription);
        }

        let editor_block = column![
            container(tb)
                .width(Length::Fill)
                .padding([3, 4])
                .style(theme::subtle_card),
            editor,
            row![space::horizontal(), cancel_btn, save_btn]
                .spacing(6.0)
                .align_y(alignment::Vertical::Center),
        ]
        .spacing(8.0)
        .width(Length::Fill);

        if web_ui {
            content_col = content_col.push(
                container(editor_block)
                    .width(Length::Fill)
                    .padding([10, 10])
                    .style(web_framed_card_style(rp, p.text_primary)),
            );
        } else {
            content_col = content_col.push(editor_block);
        }
    } else if room.description.trim().is_empty() {
        content_col = content_col.push(
            text(s.no_description)
                .size(if web_ui { 13.0 } else { 12.0 })
                .color(if web_ui {
                    rp.section_header_ink
                } else {
                    p.text_muted
                })
                .shaping(text::Shaping::Advanced),
        );
    } else {
        let is_long = room.description.lines().count() > 6 || room.description.chars().count() > 300;
        let display_raw: String = if is_long && !state.room_info.description_expanded {
            truncate_description(&room.description, 6, 300)
        } else {
            room.description.clone()
        };

        let nodes = parse_bbcode(&display_raw);
        let toggle_btn = if is_long {
            let toggle_label = if state.room_info.description_expanded {
                match lang {
                    Language::Vi => "Thu gọn",
                    Language::Ja => "折りたたむ",
                    Language::En => "Show less",
                }
            } else {
                match lang {
                    Language::Vi => "Xem thêm",
                    Language::Ja => "もっと見る",
                    Language::En => "Show more",
                }
            };
            Some(
                button(
                    text(toggle_label)
                        .size(12.0)
                        .font(theme::font_semibold())
                        .shaping(text::Shaping::Advanced),
                )
                .padding([2, 0])
                .style(theme::link_button)
                .on_press(UiMessage::ToggleRoomDescriptionExpanded),
            )
        } else {
            None
        };

        if web_ui {
            // Live www.chatwork.com renders view-only description directly on the #EBEFF4 / #0D1723
            // column surface without an extra white card wrapper.
            let wp = task_web_palette_for(p.is_dark, true);
            content_col = content_col.push(render_task_body_compact(
                state,
                p,
                wp,
                lang,
                &nodes,
                room.room_id,
                false,
            ));
            if let Some(btn) = toggle_btn {
                content_col = content_col.push(btn);
            }
        } else {
            content_col = content_col.push(render_bbcode_nodes(state, &nodes, room.room_id));
            if let Some(btn) = toggle_btn {
                content_col = content_col.push(btn);
            }
        }
    }

    container(content_col)
        .width(Length::Fill)
        .padding([10, 12])
        .into()
}

fn truncate_description(raw: &str, max_lines: usize, max_chars: usize) -> String {
    let mut out = String::new();
    let mut char_count = 0usize;
    for (idx, line) in raw.lines().enumerate() {
        if idx >= max_lines {
            out.push('…');
            return out;
        }
        if idx > 0 {
            out.push('\n');
            char_count += 1;
        }
        for ch in line.chars() {
            if char_count >= max_chars {
                out.push('…');
                return out;
            }
            out.push(ch);
            char_count += 1;
        }
    }
    out
}

// =============================================================================
// 3. Room Tasks Section (1:1 Live Chatwork Web `#_roomTask`)
// =============================================================================

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct RoomTaskCounts {
    open: usize,
    mine: usize,
    assigned_by_me: usize,
    done: usize,
    overdue: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskDueStyle {
    Overdue,
    DueToday,
    Normal,
    Done,
    NotSet,
}

#[derive(Debug, Clone, Copy)]
struct TaskWebPalette {
    card_bg: Color,
    card_border: Color,
    divider: Color,
    add_bar_bg: Color,
    add_bar_border: Color,
    add_bar_hover_border: Color,
    add_bar_ink: Color,
    text_ink: Color,
    label_ink: Color,
    meta_ink: Color,
    quote_rule: Color,
    link_ink: Color,
    mint_bg: Color,
    mint_fg: Color,
    rp_right_bg: Color,
    rp_right_border: Color,
    info_bg: Color,
    info_border: Color,
    crimson: Color,
    past_pill_bg: Color,
    done_btn_bg: Color,
    done_btn_hover_bg: Color,
    done_btn_border: Color,
    done_btn_hover_border: Color,
    action_icon_ink: Color,
    action_icon_hover_bg: Color,
}

fn task_web_palette_for(is_dark: bool, web_ui: bool) -> TaskWebPalette {
    if !web_ui {
        return task_web_palette(is_dark);
    }
    if is_dark {
        TaskWebPalette {
            card_bg: theme::hex(0x182D46),
            card_border: theme::hex(0x203650),
            divider: theme::hex(0x203650),
            add_bar_bg: theme::hex(0x182D46),
            add_bar_border: theme::hex(0x203650),
            add_bar_hover_border: theme::hex(0x78A7FF),
            add_bar_ink: theme::hex(0x78A7FF),
            text_ink: theme::hex(0xDCE0E5),
            label_ink: theme::hex(0x86A9BB),
            meta_ink: theme::hex(0x86A9BB),
            quote_rule: theme::hex(0x86A9BB),
            link_ink: theme::hex(0x78A7FF),
            mint_bg: theme::hex(0x007A61),
            mint_fg: theme::hex(0xFFFFFF),
            rp_right_bg: theme::hex(0x153052),
            rp_right_border: theme::hex(0x36506E),
            info_bg: theme::hex(0x1D2A39),
            info_border: theme::hex(0x36506E),
            crimson: theme::hex(0xFF7A85),
            past_pill_bg: theme::hex(0xD10013),
            done_btn_bg: theme::hex(0x182D46),
            done_btn_hover_bg: theme::hex(0x1F3552),
            done_btn_border: theme::hex(0x36506E),
            done_btn_hover_border: theme::hex(0x78A7FF),
            action_icon_ink: theme::hex(0x86A9BB),
            action_icon_hover_bg: theme::hex_alpha(0x78A7FF, 0.16),
        }
    } else {
        TaskWebPalette {
            card_bg: theme::hex(0xFFFFFF),
            card_border: theme::hex(0xD2DBE5),
            divider: theme::hex(0xD2DBE5),
            add_bar_bg: theme::hex(0xFFFFFF),
            add_bar_border: theme::hex(0xD2DBE5),
            add_bar_hover_border: theme::hex(0x1A51B7),
            add_bar_ink: theme::hex(0x2A477F),
            text_ink: theme::hex(0x242424),
            label_ink: theme::hex(0x436475),
            meta_ink: theme::hex(0x436475),
            quote_rule: theme::hex(0x436475),
            link_ink: theme::hex(0x1A51B7),
            mint_bg: theme::hex(0x57CAB3),
            mint_fg: theme::hex(0x004235),
            rp_right_bg: theme::hex(0xF8FAFC),
            rp_right_border: theme::hex(0xA9BACE),
            info_bg: theme::hex(0xFFFFFF),
            info_border: theme::hex(0xB8C2CC),
            crimson: theme::hex(0xC42760),
            past_pill_bg: theme::hex(0xC42760),
            done_btn_bg: theme::hex(0xF8FAFC),
            done_btn_hover_bg: theme::hex(0xFFFFFF),
            done_btn_border: theme::hex(0x8BA0B9),
            done_btn_hover_border: theme::hex(0x2A477F),
            action_icon_ink: theme::hex(0x436475),
            action_icon_hover_bg: theme::hex_alpha(0x2A477F, 0.12),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct TaskCardVisual {
    bg: Color,
    border: Color,
    divider: Color,
    done_btn_bg: Color,
    done_btn_hover_bg: Color,
    done_btn_border: Color,
    done_btn_hover_border: Color,
    done_btn_fg: Color,
    done_btn_radius: f32,
}

fn is_task_assigned_to_me(task: &TaskItem, my_id: u64) -> bool {
    if my_id == 0 {
        return false;
    }
    task.assignee_account_id == my_id
        || task
            .group_assignments
            .iter()
            .any(|m| m.account_id == my_id && m.status == TaskStatus::Open)
}

fn resolve_task_card_visual(
    web_ui: bool,
    p: &ChatworkPalette,
    wp: TaskWebPalette,
    is_done: bool,
    is_my_task: bool,
) -> TaskCardVisual {
    if web_ui {
        let rp = right_column_web_palette(p.is_dark);
        let (bg, border, divider) = if is_done {
            (rp.done_task_bg, rp.done_task_border, rp.done_task_border)
        } else if is_my_task {
            (rp.my_task_bg, rp.my_task_border, rp.my_task_divider)
        } else {
            (rp.card_bg, rp.card_border, rp.card_border)
        };
        TaskCardVisual {
            bg,
            border,
            divider,
            done_btn_bg: rp.done_btn_bg,
            done_btn_hover_bg: rp.done_btn_hover_bg,
            done_btn_border: rp.done_btn_border,
            done_btn_hover_border: rp.done_btn_hover_border,
            done_btn_fg: wp.text_ink,
            done_btn_radius: 2.0,
        }
    } else {
        TaskCardVisual {
            bg: wp.card_bg,
            border: wp.card_border,
            divider: wp.divider,
            done_btn_bg: wp.done_btn_bg,
            done_btn_hover_bg: wp.done_btn_hover_bg,
            done_btn_border: wp.done_btn_border,
            done_btn_hover_border: wp.done_btn_hover_border,
            done_btn_fg: wp.text_ink,
            done_btn_radius: 3.0,
        }
    }
}

fn task_web_palette(is_dark: bool) -> TaskWebPalette {
    if is_dark {
        TaskWebPalette {
            card_bg: theme::hex(0x1E252E),
            card_border: theme::hex(0x2D3746),
            divider: theme::hex(0x2D3746),
            add_bar_bg: theme::hex(0x1E252E),
            add_bar_border: theme::hex(0x2D3746),
            add_bar_hover_border: theme::hex(0x78A7FF),
            add_bar_ink: theme::hex(0x7AA9FF),
            text_ink: theme::hex(0xE6EDF3),
            label_ink: theme::hex(0xD0D7DE),
            meta_ink: theme::hex(0x8B949E),
            quote_rule: theme::hex(0x4C627D),
            link_ink: theme::hex(0x58A6FF),
            mint_bg: theme::hex(0x57CAB3),
            mint_fg: theme::hex(0x004235),
            rp_right_bg: theme::hex(0x252E3A),
            rp_right_border: theme::hex(0x4B5B70),
            info_bg: theme::hex(0x1A2029),
            info_border: theme::hex(0x3B4A5E),
            crimson: theme::hex(0xFB6A9F),
            past_pill_bg: theme::hex(0xC42760),
            done_btn_bg: theme::hex(0x252E3A),
            done_btn_hover_bg: theme::hex(0x2E3948),
            done_btn_border: theme::hex(0x4B5B70),
            done_btn_hover_border: theme::hex(0x637792),
            action_icon_ink: theme::hex(0x7AA9FF),
            action_icon_hover_bg: Color {
                r: 122.0 / 255.0,
                g: 169.0 / 255.0,
                b: 1.0,
                a: 0.16,
            },
        }
    } else {
        TaskWebPalette {
            card_bg: theme::hex(0xFFFFFF),
            card_border: theme::hex(0xD2DBE5),
            divider: theme::hex(0xD2DBE5),
            add_bar_bg: theme::hex(0xFFFFFF),
            add_bar_border: theme::hex(0xFFFFFF),
            add_bar_hover_border: theme::hex(0x78A7FF),
            add_bar_ink: theme::hex(0x2A477F),
            text_ink: theme::hex(0x242424),
            label_ink: theme::hex(0x242424),
            meta_ink: theme::hex(0x436475),
            quote_rule: theme::hex(0x436475),
            link_ink: theme::hex(0x1A50B7),
            mint_bg: theme::hex(0x57CAB3),
            mint_fg: theme::hex(0x004235),
            rp_right_bg: theme::hex(0xF8FAFC),
            rp_right_border: theme::hex(0xB6C5D6),
            info_bg: theme::hex(0xFFFFFF),
            info_border: Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.22,
            },
            crimson: theme::hex(0xC42760),
            past_pill_bg: theme::hex(0xC42760),
            done_btn_bg: theme::hex(0xF8FAFC),
            done_btn_hover_bg: theme::hex(0xFFFFFF),
            done_btn_border: theme::hex(0x899FB8),
            done_btn_hover_border: theme::hex(0xAABBCF),
            action_icon_ink: theme::hex(0x2A487E),
            action_icon_hover_bg: Color {
                r: 204.0 / 255.0,
                g: 223.0 / 255.0,
                b: 245.0 / 255.0,
                a: 0.50,
            },
        }
    }
}

fn is_same_local_date(ts_a: i64, ts_b: i64) -> bool {
    match (
        Local.timestamp_opt(ts_a, 0).single(),
        Local.timestamp_opt(ts_b, 0).single(),
    ) {
        (Some(a), Some(b)) => {
            a.year() == b.year() && a.month() == b.month() && a.day() == b.day()
        }
        _ => false,
    }
}

fn classify_task_due_style(task: &TaskItem, now_ts: i64) -> TaskDueStyle {
    if task.status == TaskStatus::Done {
        return TaskDueStyle::Done;
    }
    let Some(limit_ts) = task.limit_time.filter(|&ts| ts > 0) else {
        return TaskDueStyle::NotSet;
    };
    if limit_ts < now_ts {
        TaskDueStyle::Overdue
    } else if is_same_local_date(limit_ts, now_ts) {
        TaskDueStyle::DueToday
    } else {
        TaskDueStyle::Normal
    }
}

fn is_task_overdue(task: &TaskItem, now_ts: i64) -> bool {
    classify_task_due_style(task, now_ts) == TaskDueStyle::Overdue
}

fn char_display_units(ch: char) -> usize {
    let cp = ch as u32;
    if (0x1100..=0x115F).contains(&cp)
        || (0x2E80..=0xA4CF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFE10..=0xFE6F).contains(&cp)
        || (0xFF00..=0xFF60).contains(&cp)
        || (0x1F300..=0x1FAFF).contains(&cp)
    {
        2
    } else {
        1
    }
}

fn truncate_display_units(input: &str, max_units: usize) -> (String, bool) {
    if max_units == 0 {
        return (String::new(), !input.is_empty());
    }
    let total_units: usize = input.chars().map(char_display_units).sum();
    if total_units <= max_units {
        return (input.to_string(), false);
    }
    let budget = max_units.saturating_sub(1);
    let mut out = String::new();
    let mut used = 0usize;
    for ch in input.chars() {
        let w = char_display_units(ch);
        if used + w > budget {
            break;
        }
        out.push(ch);
        used += w;
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out.push('…');
    (out, true)
}

fn task_person_max_units(panel_w: f32, label: &str) -> usize {
    // Section padding (24) + card padding (24) + borders/scrollbar (~12) = 60px
    // Avatar (24) + 2 gaps (12) = 36px; label ~6.8px per char
    let label_px = (label.chars().count() as f32) * 6.8;
    let avail_px = (panel_w - 60.0 - label_px - 36.0).max(52.0);
    (avail_px / 7.8).floor().max(6.0) as usize
}

fn format_task_person_truncated(
    display_name: &str,
    organization_name: &str,
    max_units: usize,
) -> (String, Option<String>) {
    let (name_out, name_truncated) = truncate_display_units(display_name.trim(), max_units);
    if name_truncated || organization_name.trim().is_empty() {
        return (name_out, None);
    }
    let name_units: usize = name_out.chars().map(char_display_units).sum();
    let rem_units = max_units.saturating_sub(name_units + 1);
    if rem_units < 4 {
        return (name_out, None);
    }
    let (org_out, _) = truncate_display_units(organization_name.trim(), rem_units);
    (name_out, Some(org_out))
}

fn task_progress_counts(task: &TaskItem) -> (usize, usize) {
    if task.group_assignments.len() > 1 {
        let total = task.group_assignments.len();
        let done = task
            .group_assignments
            .iter()
            .filter(|m| m.status == TaskStatus::Done)
            .count();
        (done, total)
    } else {
        (usize::from(task.status == TaskStatus::Done), 1)
    }
}

fn format_task_progress_counts(done: usize, total: usize, lang: Language) -> String {
    match lang {
        Language::Vi => format!("{done}/{total} hoàn thành"),
        Language::Ja => format!("{done}/{total} 完了"),
        Language::En => format!("{done}/{total} completed"),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn format_task_progress(is_done: bool, lang: Language) -> &'static str {
    match (lang, is_done) {
        (Language::Vi, false) => "0/1 hoàn thành",
        (Language::Vi, true) => "1/1 hoàn thành",
        (Language::Ja, false) => "0/1 完了",
        (Language::Ja, true) => "1/1 完了",
        (Language::En, false) => "0/1 completed",
        (Language::En, true) => "1/1 completed",
    }
}

fn task_matches_filter(task: &TaskItem, filter: RoomTaskFilter, my_id: u64) -> bool {
    match filter {
        RoomTaskFilter::Open => task.status == TaskStatus::Open,
        RoomTaskFilter::Mine => {
            task.status == TaskStatus::Open && my_id != 0 && task.assignee_account_id == my_id
        }
        RoomTaskFilter::AssignedByMe => {
            task.status == TaskStatus::Open && my_id != 0 && task.assigned_by_account_id == my_id
        }
        RoomTaskFilter::Done => task.status == TaskStatus::Done,
    }
}

fn compute_room_task_counts(tasks: &[TaskItem], my_id: u64, now_ts: i64) -> RoomTaskCounts {
    let mut counts = RoomTaskCounts::default();
    for t in tasks {
        match t.status {
            TaskStatus::Open => {
                counts.open += 1;
                if my_id != 0 && t.assignee_account_id == my_id {
                    counts.mine += 1;
                }
                if my_id != 0 && t.assigned_by_account_id == my_id {
                    counts.assigned_by_me += 1;
                }
                if is_task_overdue(t, now_ts) {
                    counts.overdue += 1;
                }
            }
            TaskStatus::Done => {
                counts.done += 1;
            }
        }
    }
    counts
}

/// Sort tasks matching live Chatwork Web `#_roomTask`:
/// - Open views pin my tasks (`assignee_account_id == my_id`) above others' tasks (`ul[0] myTasks`
///   followed by `ul[1] assignTasks`), ordered overdue -> earliest due date -> newest task ID.
/// - Done view orders newest task ID first.
fn sort_room_tasks_for_display(
    filtered: &mut Vec<&TaskItem>,
    filter: RoomTaskFilter,
    my_id: u64,
    now_ts: i64,
) {
    if filter == RoomTaskFilter::Done {
        filtered.sort_by(|a, b| b.task_id.cmp(&a.task_id));
    } else {
        filtered.sort_by(|a, b| {
            let a_mine = my_id != 0 && a.assignee_account_id == my_id;
            let b_mine = my_id != 0 && b.assignee_account_id == my_id;
            let a_over = is_task_overdue(a, now_ts);
            let b_over = is_task_overdue(b, now_ts);
            b_mine
                .cmp(&a_mine)
                .then_with(|| b_over.cmp(&a_over))
                .then_with(|| {
                    let a_due = a.limit_time.filter(|&ts| ts > 0).unwrap_or(i64::MAX);
                    let b_due = b.limit_time.filter(|&ts| ts > 0).unwrap_or(i64::MAX);
                    a_due.cmp(&b_due)
                })
                .then_with(|| b.task_id.cmp(&a.task_id))
        });
    }
}

fn resolve_account_org(state: &NativeAppState, room_id: u64, account_id: u64) -> String {
    if account_id == 0 {
        return String::new();
    }
    if let Some(acc) = state.known_accounts.get(&account_id) {
        let org = acc.organization_name.trim();
        if !org.is_empty() {
            return org.to_string();
        }
    }
    if let Some(members) = state.room_members.get(&room_id) {
        if let Some(m) = members.iter().find(|m| m.account_id == account_id) {
            let org = m.organization_name.trim();
            if !org.is_empty() {
                return org.to_string();
            }
        }
    }
    if let Some(c) = state.contacts.iter().find(|c| c.account_id == account_id) {
        let org = c.organization_name.trim();
        if !org.is_empty() {
            return org.to_string();
        }
    }
    if let Some(me) = state.my_profile.as_ref() {
        if me.account_id == account_id {
            let org = me.organization_name.trim();
            if !org.is_empty() {
                return org.to_string();
            }
        }
    }
    String::new()
}

pub(crate) fn my_room_tasks_title(room: &RoomItem, lang: Language) -> String {
    let count = room.mytask_num;
    match lang {
        Language::Vi => format!("Công việc của tôi ({count})"),
        Language::Ja => format!("自分のタスク ({count})"),
        Language::En => format!("My tasks ({count})"),
    }
}

fn render_tasks_section<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    room: &'a RoomItem,
    web_ui: bool,
) -> Element<'a, UiMessage> {
    let wp = task_web_palette_for(p.is_dark, web_ui);
    let rp = right_column_web_palette(p.is_dark);
    let is_open = state.room_info.tasks_section_open;
    let tasks = state.tasks_for_room(room.room_id);
    let my_id = state.my_account_id();
    let now_ts = Local::now().timestamp();
    let counts = compute_room_task_counts(tasks, my_id, now_ts);
    let panel_w = state.effective_right_panel_width();

    let chevron = if is_open {
        icons::chevron_down()
    } else {
        icons::chevron_right()
    };

    // A. Section Header (`#_roomTaskHeader`): steel blue-gray 12px semibold in Web UI mode
    let header_title = my_room_tasks_title(room, lang);

    let header_title_ink = if web_ui {
        rp.section_header_ink
    } else {
        wp.text_ink
    };
    let header_icon_ink = if web_ui {
        rp.section_header_ink
    } else {
        wp.meta_ink
    };

    let toggle_header = button(
        row![
            icons::icon(chevron, 12.0, header_icon_ink),
            text(header_title)
                .size(if web_ui { 12.0 } else { 14.0 })
                .font(if web_ui {
                    theme::font_semibold()
                } else {
                    theme::font_bold()
                })
                .color(header_title_ink)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4.0)
        .align_y(alignment::Vertical::Center),
    )
    .padding([2, 2])
    .style(theme::ghost_button)
    .on_press(UiMessage::ToggleRoomSection {
        section: RoomInfoSection::Tasks,
    });

    let refresh_tip = match lang {
        Language::Vi => "Tải lại danh sách task",
        Language::Ja => "タスク一覧を再読み込み",
        Language::En => "Refresh tasks",
    };
    let refresh_size = if web_ui { 13.0 } else { 14.0 };
    let refresh_icon = if state.room_info.tasks_loading {
        icons::icon_rotated(
            icons::refresh(),
            refresh_size,
            wp.add_bar_ink,
            state.animation_spin_radians(),
        )
    } else {
        icons::icon(icons::refresh(), refresh_size, header_icon_ink)
    };
    let refresh_btn = button(refresh_icon)
        .padding([4, 5])
        .style(theme::ghost_button)
        .on_press(UiMessage::RefreshRoomTasks(room.room_id));

    let header_row = row![
        toggle_header,
        space::horizontal(),
        styled_tooltip(refresh_btn, refresh_tip, tooltip::Position::Left),
    ]
    .spacing(4.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    let mut col = column![header_row].spacing(10.0).width(Length::Fill);

    if is_open {
        // B. Full-Width White "Add Task" Bar (`#_taskAddArea`, height 42px, hover border #78A7FF)
        if !room.is_readonly() {
            let add_label = match lang {
                Language::Vi => "Thêm task",
                Language::Ja => "タスクを追加",
                Language::En => "Add Task",
            };
            let bar_bg = wp.add_bar_bg;
            let bar_border = wp.add_bar_border;
            let bar_hover_border = wp.add_bar_hover_border;
            let bar_ink = wp.add_bar_ink;
            let bar_radius = if web_ui { 2.0 } else { 3.0 };

            let add_bar = button(
                row![
                    icons::icon(icons::tasks(), 16.0, bar_ink),
                    text(add_label)
                        .size(13.0)
                        .font(theme::font_bold())
                        .color(bar_ink)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced),
                    space::horizontal(),
                    icons::icon(icons::plus(), 16.0, bar_ink),
                ]
                .spacing(7.0)
                .align_y(alignment::Vertical::Center)
                .width(Length::Fill)
                .height(Length::Fill),
            )
            .width(Length::Fill)
            .height(Length::Fixed(42.0))
            .padding([8, 10])
            .style(move |_theme: &Theme, status: button::Status| {
                let (b_color, b_width) = match status {
                    button::Status::Hovered | button::Status::Pressed => (bar_hover_border, 1.5),
                    _ => (bar_border, 1.0),
                };
                button::Style {
                    background: Some(Background::Color(bar_bg)),
                    text_color: bar_ink,
                    border: Border {
                        color: b_color,
                        width: b_width,
                        radius: bar_radius.into(),
                    },
                    ..button::Style::default()
                }
            })
            .on_press(UiMessage::OpenCreateTaskModal(room.room_id));

            col = col.push(add_bar);
        }

        // C. Authentic Filter Row (`#_myTaskSwitch` checkbox + subtle Open/Done switcher)
        let cur_filter = state.room_info.task_filter;
        let is_mine_only = cur_filter == RoomTaskFilter::Mine;
        let is_done_view = cur_filter == RoomTaskFilter::Done;

        let mine_checkbox_label = match lang {
            Language::Vi => "Chỉ hiện task giao cho tôi",
            Language::Ja => "自分のタスクのみ表示",
            Language::En => "Show tasks assigned to me",
        };
        let mine_switch = checkbox(is_mine_only)
            .label(mine_checkbox_label)
            .size(15.0)
            .spacing(6.0)
            .text_size(12.0)
            .text_shaping(text::Shaping::Advanced)
            .on_toggle(|checked| {
                UiMessage::SetRoomTaskFilter(if checked {
                    RoomTaskFilter::Mine
                } else {
                    RoomTaskFilter::Open
                })
            })
            .style(theme::chatwork_checkbox);

        let done_toggle_label = if is_done_view {
            match lang {
                Language::Vi => format!("Đang mở ({})", counts.open),
                Language::Ja => format!("未完了 ({})", counts.open),
                Language::En => format!("Open ({})", counts.open),
            }
        } else {
            match lang {
                Language::Vi => format!("Đã xong ({})", counts.done),
                Language::Ja => format!("完了 ({})", counts.done),
                Language::En => format!("Done ({})", counts.done),
            }
        };
        let done_next_filter = if is_done_view {
            RoomTaskFilter::Open
        } else {
            RoomTaskFilter::Done
        };
        let active_toggle_bg = if web_ui {
            p.accent_primary
        } else {
            wp.add_bar_ink
        };
        let toggle_bg = if is_done_view {
            active_toggle_bg
        } else {
            wp.done_btn_bg
        };
        let toggle_hover_bg = if is_done_view {
            active_toggle_bg
        } else {
            wp.done_btn_hover_bg
        };
        let toggle_fg = if is_done_view {
            theme::contrast_text_for(active_toggle_bg)
        } else {
            wp.meta_ink
        };
        let toggle_border = if is_done_view {
            active_toggle_bg
        } else if web_ui {
            rp.done_btn_border
        } else {
            wp.card_border
        };
        let toggle_radius = if web_ui { 4.0 } else { 3.0 };

        let done_toggle = button(
            text(done_toggle_label)
                .size(11.0)
                .font(theme::font_semibold())
                .color(toggle_fg)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        )
        .padding([2, 8])
        .style(move |_theme: &Theme, status: button::Status| {
            let bg = match status {
                button::Status::Hovered | button::Status::Pressed => toggle_hover_bg,
                _ => toggle_bg,
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: toggle_fg,
                border: Border {
                    color: toggle_border,
                    width: 1.0,
                    radius: toggle_radius.into(),
                },
                ..button::Style::default()
            }
        })
        .on_press(UiMessage::SetRoomTaskFilter(done_next_filter));

        let filter_controls: Element<'a, UiMessage> = if panel_w >= 265.0 {
            row![mine_switch, space::horizontal(), done_toggle]
                .spacing(6.0)
                .align_y(alignment::Vertical::Center)
                .width(Length::Fill)
                .into()
        } else {
            column![
                mine_switch,
                row![space::horizontal(), done_toggle].width(Length::Fill),
            ]
            .spacing(6.0)
            .width(Length::Fill)
            .into()
        };
        col = col.push(filter_controls);

        // D. Filter & Sort (`myTasks` pinned above `assignTasks`, overdue -> earliest due -> newest ID)
        let mut filtered: Vec<&TaskItem> = tasks
            .iter()
            .filter(|t| task_matches_filter(t, cur_filter, my_id))
            .collect();
        sort_room_tasks_for_display(&mut filtered, cur_filter, my_id, now_ts);

        if state.room_info.tasks_loading && tasks.is_empty() {
            let loading_label = match lang {
                Language::Vi => "Đang tải danh sách task…",
                Language::Ja => "タスクを読み込み中…",
                Language::En => "Loading tasks…",
            };
            let loading_card = container(
                row![
                    icons::icon_rotated(
                        icons::refresh(),
                        14.0,
                        wp.add_bar_ink,
                        state.animation_spin_radians(),
                    ),
                    text(loading_label)
                        .size(12.0)
                        .line_height(1.45)
                        .color(wp.meta_ink)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(8.0)
                .align_y(alignment::Vertical::Center)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding([12, 12])
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(wp.card_bg)),
                text_color: Some(wp.meta_ink),
                border: Border {
                    color: wp.card_border,
                    width: 1.0,
                    radius: 4.0.into(),
                },
                ..container::Style::default()
            });
            col = col.push(loading_card);
        } else if filtered.is_empty() {
            let empty_msg = match (lang, cur_filter) {
                (Language::Vi, RoomTaskFilter::Open) => "Chưa có task đang mở trong nhóm này.",
                (Language::Vi, RoomTaskFilter::Mine) => "Không có task nào được giao cho bạn.",
                (Language::Vi, RoomTaskFilter::AssignedByMe) => "Bạn chưa giao task đang mở nào.",
                (Language::Vi, RoomTaskFilter::Done) => "Chưa có task nào được hoàn thành.",
                (Language::Ja, RoomTaskFilter::Open) => "このグループに未完了のタスクはありません。",
                (Language::Ja, RoomTaskFilter::Mine) => "自分に割り当てられた未完了タスクはありません。",
                (Language::Ja, RoomTaskFilter::AssignedByMe) => "自分が依頼した未完了タスクはありません。",
                (Language::Ja, RoomTaskFilter::Done) => "完了済みのタスクはまだありません。",
                (Language::En, RoomTaskFilter::Open) => "No open tasks in this room.",
                (Language::En, RoomTaskFilter::Mine) => "No tasks assigned to you.",
                (Language::En, RoomTaskFilter::AssignedByMe) => "No open tasks created by you.",
                (Language::En, RoomTaskFilter::Done) => "No completed tasks yet.",
            };
            col = col.push(render_web_task_notice_card(wp, empty_msg));
        } else {
            // Paginated slice (default 20 tasks, +20 on click) so large rooms stay silky 60fps
            let visible_limit = state.room_info.tasks_visible_limit.max(20);
            let remaining = filtered.len().saturating_sub(visible_limit);

            let mut list = column![].spacing(10.0).width(Length::Fill);
            for task in filtered.into_iter().take(visible_limit) {
                list = list.push(render_task_card(
                    state, p, wp, lang, room, task, my_id, now_ts, panel_w, web_ui,
                ));
            }
            if remaining > 0 {
                let more_label = match lang {
                    Language::Vi => format!("Xem thêm {remaining} task…"),
                    Language::Ja => format!("さらに {remaining} 件のタスクを表示…"),
                    Language::En => format!("Show {remaining} more tasks…"),
                };
                list = list.push(
                    button(
                        container(
                            text(more_label)
                                .size(12.0)
                                .font(theme::font_semibold())
                                .color(wp.add_bar_ink)
                                .shaping(text::Shaping::Advanced),
                        )
                        .width(Length::Fill)
                        .center_x(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([7, 10])
                    .style(move |_theme: &Theme, status: button::Status| {
                        let bg = match status {
                            button::Status::Hovered | button::Status::Pressed => wp.done_btn_hover_bg,
                            _ => wp.card_bg,
                        };
                        button::Style {
                            background: Some(Background::Color(bg)),
                            text_color: wp.add_bar_ink,
                            border: Border {
                                color: wp.card_border,
                                width: 1.0,
                                radius: 4.0.into(),
                            },
                            ..button::Style::default()
                        }
                    })
                    .on_press(UiMessage::ShowMoreRoomTasks),
                );
            }
            col = col.push(list);
        }
    }

    container(col).width(Length::Fill).padding([12, 12]).into()
}

fn render_web_task_notice_card<'a>(
    wp: TaskWebPalette,
    message: &'static str,
) -> Element<'a, UiMessage> {
    container(
        text(message)
            .size(12.0)
            .line_height(1.45)
            .color(wp.meta_ink)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    )
    .width(Length::Fill)
    .padding([12, 12])
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(wp.card_bg)),
        text_color: Some(wp.meta_ink),
        border: Border {
            color: wp.card_border,
            width: 1.0,
            radius: 4.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

#[derive(Debug, Clone)]
enum TaskBodyLink {
    Url(String),
}

fn task_body_is_block_node(node: &BbNode) -> bool {
    matches!(
        node,
        BbNode::Code { .. }
            | BbNode::Info { .. }
            | BbNode::Quote { .. }
            | BbNode::Task { .. }
            | BbNode::Hr
            | BbNode::Download { .. }
            | BbNode::Preview { .. }
    )
}

fn task_body_is_inline_widget_node(node: &BbNode) -> bool {
    matches!(
        node,
        BbNode::To { .. } | BbNode::ToAll | BbNode::Reply { .. } | BbNode::Picon { .. }
    )
}

fn task_next_node_supplies_name(
    next_node: Option<&BbNode>,
    target_account_id: u64,
    resolved_name: &str,
) -> bool {
    match next_node {
        Some(BbNode::Pname { account_id }) if *account_id == target_account_id => true,
        Some(BbNode::Picon {
            account_id,
            with_name: true,
        }) if *account_id == target_account_id => true,
        Some(BbNode::Text(next_text)) => {
            let name_trimmed = resolved_name.trim();
            if name_trimmed.is_empty() || name_trimmed.starts_with("User #") {
                return false;
            }
            let next_trimmed = next_text.trim_start();
            !next_trimmed.is_empty()
                && next_trimmed
                    .to_lowercase()
                    .starts_with(&name_trimmed.to_lowercase())
        }
        _ => false,
    }
}

/// 1:1 Live Chatwork Web Task BBCode Renderer reading pre-parsed `&task.parsed_nodes` directly
/// (ZERO `parse_bbcode` in `view()`!):
/// - `[qt]` with `“` mark + `22px` author avatar + name + `M/D/YYYY HH:MM` + `1px solid #436475` rule
/// - `[To:id]` / `[toall]` mint-green `#57CAB3` / `#004235` pills (`20px` avatar + user name)
/// - `[rp]` split `↩ RE | Replied to` badge + `20px` avatar + clickable jump
/// - `[info]` crisp white bordered box (`1px solid rgba(0,0,0,0.22)`)
/// - `#1A50B7` (Dark `#58A6FF`) clickable URLs
/// - `[pname:id]` bold resolved user name; `[picon:id]` / `[piconname:id]` `20px` avatar (+ name)
fn render_task_body_compact<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    wp: TaskWebPalette,
    lang: Language,
    nodes: &[BbNode],
    room_id: u64,
    is_done: bool,
) -> Element<'a, UiMessage> {
    let mut blocks: Vec<Element<'a, UiMessage>> = Vec::new();
    let mut inline_start: Option<usize> = None;

    let flush_inline_slice = |start_opt: &mut Option<usize>,
                              end_idx: usize,
                              out: &mut Vec<Element<'a, UiMessage>>| {
        if let Some(start_idx) = start_opt.take() {
            if start_idx < end_idx {
                if let Some(el) = render_task_inline_run(
                    state,
                    wp,
                    lang,
                    &nodes[start_idx..end_idx],
                    room_id,
                    is_done,
                ) {
                    out.push(el);
                }
            }
        }
    };

    for (idx, node) in nodes.iter().enumerate() {
        if !task_body_is_block_node(node) {
            if inline_start.is_none() {
                inline_start = Some(idx);
            }
            continue;
        }

        flush_inline_slice(&mut inline_start, idx, &mut blocks);

        match node {
            BbNode::Code { content } => {
                let code_fg = if is_done { wp.meta_ink } else { wp.text_ink };
                blocks.push(
                    container(
                        text(content.clone())
                            .font(theme::font_mono())
                            .size(12.0)
                            .line_height(1.4)
                            .color(code_fg)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .shaping(text::Shaping::Advanced),
                    )
                    .width(Length::Fill)
                    .padding([6, 8])
                    .style(theme::code_block)
                    .into(),
                );
            }
            BbNode::Info { title, body } => {
                let mut info_col = column![].spacing(4.0).width(Length::Fill);
                if let Some(title_nodes) = title {
                    let title_el = render_task_body_compact(
                        state,
                        p,
                        wp,
                        lang,
                        title_nodes,
                        room_id,
                        is_done,
                    );
                    info_col = info_col.push(
                        container(title_el)
                            .width(Length::Fill)
                            .padding([4, 8])
                            .style(theme::info_title_bar),
                    );
                }
                if !body.is_empty() {
                    let body_el =
                        render_task_body_compact(state, p, wp, lang, body, room_id, is_done);
                    info_col = info_col.push(
                        container(body_el)
                            .width(Length::Fill)
                            .padding([8, 10]),
                    );
                }
                let info_bg = wp.info_bg;
                let info_border = wp.info_border;
                let info_fg = wp.text_ink;
                blocks.push(
                    container(info_col)
                        .width(Length::Fill)
                        .style(move |_theme: &Theme| container::Style {
                            background: Some(Background::Color(info_bg)),
                            text_color: Some(info_fg),
                            border: Border {
                                color: info_border,
                                width: 1.0,
                                radius: 4.0.into(),
                            },
                            ..container::Style::default()
                        })
                        .into(),
                );
            }
            BbNode::Quote {
                author_id,
                timestamp,
                body,
            } => {
                let mut quote_col = column![].spacing(4.0).width(Length::Fill);

                let quote_author = author_id.filter(|&id| id > 0);
                let quote_ts = timestamp.filter(|&ts| ts > 0);
                let has_header = quote_author.is_some() || quote_ts.is_some();
                if has_header {
                    let mut hdr = row![
                        text("“")
                            .size(20.0)
                            .font(theme::font_bold())
                            .color(wp.meta_ink)
                            .line_height(1.0)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(6.0)
                    .align_y(alignment::Vertical::Center);

                    if let Some(aid) = quote_author {
                        let author_name = state.resolve_account_name(aid);
                        let author_av = state.resolve_account_avatar_url(aid);
                        let author_btn = button(
                            row![
                                render_avatar(state, &author_av, aid, &author_name, 22.0),
                                text(author_name)
                                    .size(12.0)
                                    .color(wp.meta_ink)
                                    .wrapping(text::Wrapping::None)
                                    .shaping(text::Shaping::Advanced),
                            ]
                            .spacing(5.0)
                            .align_y(alignment::Vertical::Center),
                        )
                        .padding([1, 3])
                        .style(theme::ghost_button)
                        .on_press(UiMessage::OpenMemberActionModal {
                            account_id: aid,
                            room_id: Some(room_id),
                        });
                        hdr = hdr.push(author_btn);
                    }
                    if let Some(ts) = quote_ts {
                        let ts_str = format_quote_timestamp(ts);
                        if !ts_str.is_empty() {
                            hdr = hdr.push(
                                text(ts_str)
                                    .size(11.0)
                                    .color(wp.meta_ink)
                                    .wrapping(text::Wrapping::None),
                            );
                        }
                    }

                    quote_col = quote_col.push(hdr.wrap().vertical_spacing(2.0));
                }

                let inner_el =
                    render_task_body_compact(state, p, wp, lang, body, room_id, is_done);
                let rule_color = wp.quote_rule;
                let padded_body = container(inner_el)
                    .width(Length::Fill)
                    .padding(Padding {
                        top: 2.0,
                        right: 0.0,
                        bottom: 2.0,
                        left: 10.0,
                    });
                let left_rule = container(space().width(Length::Fixed(1.0)).height(Length::Fill))
                    .width(Length::Fixed(1.0))
                    .height(Length::Fill)
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(rule_color)),
                        ..container::Style::default()
                    });

                quote_col = quote_col.push(
                    container(stack![padded_body, left_rule])
                        .width(Length::Fill)
                        .padding(Padding {
                            top: 0.0,
                            right: 0.0,
                            bottom: 0.0,
                            left: if has_header { 10.0 } else { 0.0 },
                        }),
                );

                blocks.push(quote_col.into());
            }
            BbNode::Task { body, .. } => {
                let inner_el =
                    render_task_body_compact(state, p, wp, lang, body, room_id, is_done);
                let rule_color = wp.quote_rule;
                let padded_body = container(inner_el)
                    .width(Length::Fill)
                    .padding(Padding {
                        top: 2.0,
                        right: 0.0,
                        bottom: 2.0,
                        left: 10.0,
                    });
                let left_rule = container(space().width(Length::Fixed(1.0)).height(Length::Fill))
                    .width(Length::Fixed(1.0))
                    .height(Length::Fill)
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(rule_color)),
                        ..container::Style::default()
                    });
                blocks.push(stack![padded_body, left_rule].into());
            }
            BbNode::Hr => {
                blocks.push(
                    container(rule::horizontal(1).style(theme::hr_rule))
                        .width(Length::Fill)
                        .padding([2, 0])
                        .into(),
                );
            }
            BbNode::Download { file_id, filename } => {
                let label = if filename.trim().is_empty() {
                    format!("file_{file_id}")
                } else {
                    filename.clone()
                };
                blocks.push(render_compact_file_chip(p, room_id, *file_id, label, false));
            }
            BbNode::Preview { file_id, .. } => {
                let label = state
                    .files_for_room(room_id)
                    .iter()
                    .find(|f| f.file_id == *file_id)
                    .map(|f| f.filename.clone())
                    .unwrap_or_else(|| format!("image_{file_id}"));
                blocks.push(render_compact_file_chip(p, room_id, *file_id, label, true));
            }
            _ => {}
        }
    }

    flush_inline_slice(&mut inline_start, nodes.len(), &mut blocks);

    if blocks.is_empty() {
        space().height(Length::Fixed(0.0)).into()
    } else if blocks.len() == 1 {
        blocks.pop().unwrap()
    } else {
        column(blocks).spacing(6.0).width(Length::Fill).into()
    }
}

fn render_task_inline_run<'a>(
    state: &'a NativeAppState,
    wp: TaskWebPalette,
    lang: Language,
    nodes: &[BbNode],
    room_id: u64,
    is_done: bool,
) -> Option<Element<'a, UiMessage>> {
    let mut start = 0;
    let mut end = nodes.len();
    while start < end && matches!(nodes[start], BbNode::LineBreak) {
        start += 1;
    }
    while end > start && matches!(nodes[end - 1], BbNode::LineBreak) {
        end -= 1;
    }
    if start >= end {
        return None;
    }
    let trimmed = &nodes[start..end];

    if !trimmed.iter().any(task_body_is_inline_widget_node) {
        let spans = build_task_rich_spans(state, wp, lang, trimmed, is_done);
        if spans.is_empty() {
            return None;
        }
        return Some(make_task_rich_text(spans, wp, is_done));
    }

    let mut out_blocks: Vec<Element<'a, UiMessage>> = Vec::new();
    let mut plain_start: Option<usize> = None;
    let mut plain_end: usize = 0;

    let flush_plain = |ps_opt: &mut Option<usize>,
                       pe: usize,
                       out: &mut Vec<Element<'a, UiMessage>>| {
        if let Some(ps) = ps_opt.take() {
            let mut s_i = ps;
            let mut e_i = pe;
            while s_i < e_i && matches!(trimmed[s_i], BbNode::LineBreak) {
                s_i += 1;
            }
            while e_i > s_i && matches!(trimmed[e_i - 1], BbNode::LineBreak) {
                e_i -= 1;
            }
            if s_i < e_i {
                let spans = build_task_rich_spans(state, wp, lang, &trimmed[s_i..e_i], is_done);
                if !spans.is_empty() {
                    out.push(make_task_rich_text(spans, wp, is_done));
                }
            }
        }
    };

    let mut line_start = 0;
    for idx in 0..=trimmed.len() {
        let is_break = idx == trimmed.len() || matches!(trimmed[idx], BbNode::LineBreak);
        if is_break {
            let line_slice = &trimmed[line_start..idx];
            if line_slice.iter().any(task_body_is_inline_widget_node) {
                flush_plain(&mut plain_start, plain_end, &mut out_blocks);
                out_blocks.push(render_task_inline_line_with_widgets(
                    state, wp, lang, line_slice, room_id, is_done,
                ));
            } else if !line_slice.is_empty() || plain_start.is_some() {
                if plain_start.is_none() {
                    plain_start = Some(line_start);
                }
                plain_end = idx;
            }
            line_start = idx + 1;
        }
    }
    flush_plain(&mut plain_start, plain_end, &mut out_blocks);

    if out_blocks.is_empty() {
        None
    } else if out_blocks.len() == 1 {
        out_blocks.pop()
    } else {
        Some(column(out_blocks).spacing(4.0).width(Length::Fill).into())
    }
}

fn render_task_inline_line_with_widgets<'a>(
    state: &'a NativeAppState,
    wp: TaskWebPalette,
    lang: Language,
    line_nodes: &[BbNode],
    room_id: u64,
    is_done: bool,
) -> Element<'a, UiMessage> {
    let mut items: Vec<Element<'a, UiMessage>> = Vec::new();
    let mut seg_start = 0;
    let body_fg = if is_done { wp.meta_ink } else { wp.text_ink };

    let push_text_seg = |seg: &[BbNode],
                         after_widget: bool,
                         before_widget: bool,
                         items: &mut Vec<Element<'a, UiMessage>>| {
        if seg.is_empty() {
            return;
        }
        if seg.iter().all(|n| match n {
            BbNode::Text(t) => t.trim().is_empty(),
            _ => false,
        }) {
            return;
        }
        let owned_nodes: Vec<BbNode>;
        let effective_seg: &[BbNode] = if after_widget || before_widget {
            let mut v = seg.to_vec();
            if after_widget {
                if let Some(BbNode::Text(first)) = v.first_mut() {
                    *first = first.trim_start_matches([' ', '\t']).to_string();
                }
            }
            if before_widget {
                if let Some(BbNode::Text(last)) = v.last_mut() {
                    *last = last.trim_end_matches([' ', '\t']).to_string();
                }
            }
            owned_nodes = v;
            &owned_nodes
        } else {
            seg
        };
        let spans = build_task_rich_spans(state, wp, lang, effective_seg, is_done);
        if !spans.is_empty() {
            items.push(make_task_rich_text(spans, wp, is_done));
        }
    };

    for (idx, node) in line_nodes.iter().enumerate() {
        if !task_body_is_inline_widget_node(node) {
            continue;
        }
        if idx > seg_start {
            push_text_seg(&line_nodes[seg_start..idx], seg_start > 0, true, &mut items);
        }

        match node {
            BbNode::ToAll => {
                let bg = wp.mint_bg;
                let fg = wp.mint_fg;
                items.push(
                    container(
                        text("TO ALL")
                            .size(11.0)
                            .font(theme::font_bold())
                            .color(fg),
                    )
                    .padding([1, 5])
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(bg)),
                        text_color: Some(fg),
                        border: Border {
                            color: Color::TRANSPARENT,
                            width: 0.0,
                            radius: 2.0.into(),
                        },
                        ..container::Style::default()
                    })
                    .into(),
                );
            }
            BbNode::To { account_id } => {
                let name = state.resolve_account_name(*account_id);
                let av_url = state.resolve_account_avatar_url(*account_id);
                let show_name =
                    !task_next_node_supplies_name(line_nodes.get(idx + 1), *account_id, &name);
                let bg = wp.mint_bg;
                let fg = wp.mint_fg;

                let to_pill = container(
                    text("TO")
                        .size(11.0)
                        .font(theme::font_bold())
                        .color(fg),
                )
                .padding([1, 5])
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(bg)),
                    text_color: Some(fg),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: 2.0.into(),
                    },
                    ..container::Style::default()
                });

                let mut chip = row![
                    to_pill,
                    render_avatar(state, &av_url, *account_id, &name, 20.0),
                ]
                .spacing(5.0)
                .align_y(alignment::Vertical::Center);

                if show_name {
                    chip = chip.push(
                        text(name)
                            .size(13.0)
                            .color(body_fg)
                            .shaping(text::Shaping::Advanced),
                    );
                }
                if *account_id > 0 {
                    items.push(
                        button(chip)
                            .padding([1, 2])
                            .style(theme::ghost_button)
                            .on_press(UiMessage::OpenMemberActionModal {
                                account_id: *account_id,
                                room_id: Some(room_id),
                            })
                            .into(),
                    );
                } else {
                    items.push(chip.into());
                }
            }
            BbNode::Reply {
                account_id,
                room_id: target_rid,
                message_id,
            } => {
                let name = state.resolve_account_name(*account_id);
                let av_url = state.resolve_account_avatar_url(*account_id);
                let show_name =
                    !task_next_node_supplies_name(line_nodes.get(idx + 1), *account_id, &name);
                let mint_bg = wp.mint_bg;
                let mint_fg = wp.mint_fg;
                let rp_bg = wp.rp_right_bg;
                let rp_border = wp.rp_right_border;
                let rp_fg = wp.text_ink;

                let left_half = container(
                    text("↩ RE")
                        .size(10.5)
                        .font(theme::font_bold())
                        .color(mint_fg)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([1, 5])
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(mint_bg)),
                    text_color: Some(mint_fg),
                    border: Border {
                        color: mint_bg,
                        width: 1.0,
                        radius: border::left(2.0),
                    },
                    ..container::Style::default()
                });

                let right_half = container(
                    text("Replied to")
                        .size(10.5)
                        .color(rp_fg)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([1, 5])
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(rp_bg)),
                    text_color: Some(rp_fg),
                    border: Border {
                        color: rp_border,
                        width: 1.0,
                        radius: border::right(2.0),
                    },
                    ..container::Style::default()
                });

                let split_badge = row![left_half, right_half]
                    .spacing(0.0)
                    .align_y(alignment::Vertical::Center);

                let mut chip = row![
                    split_badge,
                    render_avatar(state, &av_url, *account_id, &name, 20.0),
                ]
                .spacing(5.0)
                .align_y(alignment::Vertical::Center);

                if show_name {
                    chip = chip.push(
                        text(name)
                            .size(13.0)
                            .color(body_fg)
                            .shaping(text::Shaping::Advanced),
                    );
                }

                items.push(
                    button(chip)
                        .padding([0, 0])
                        .style(theme::ghost_button)
                        .on_press(UiMessage::JumpToMessage {
                            room_id: *target_rid,
                            message_id: message_id.clone(),
                        })
                        .into(),
                );
            }
            BbNode::Picon {
                account_id,
                with_name,
            } => {
                let name = state.resolve_account_name(*account_id);
                let av_url = state.resolve_account_avatar_url(*account_id);
                let av = render_avatar(state, &av_url, *account_id, &name, 20.0);
                let picon_el: Element<'a, UiMessage> = if *with_name {
                    row![
                        av,
                        text(name)
                            .size(13.0)
                            .font(theme::font_semibold())
                            .color(body_fg)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(5.0)
                    .align_y(alignment::Vertical::Center)
                    .into()
                } else {
                    av
                };
                if *account_id > 0 {
                    items.push(
                        button(picon_el)
                            .padding([1, 2])
                            .style(theme::ghost_button)
                            .on_press(UiMessage::OpenMemberActionModal {
                                account_id: *account_id,
                                room_id: Some(room_id),
                            })
                            .into(),
                    );
                } else {
                    items.push(picon_el);
                }
            }
            _ => {}
        }

        seg_start = idx + 1;
    }

    if seg_start < line_nodes.len() {
        push_text_seg(&line_nodes[seg_start..], seg_start > 0, false, &mut items);
    }

    row(items)
        .spacing(5.0)
        .align_y(alignment::Vertical::Center)
        .wrap()
        .vertical_spacing(3.0)
        .into()
}

fn build_task_rich_spans<'a>(
    state: &'a NativeAppState,
    wp: TaskWebPalette,
    lang: Language,
    nodes: &[BbNode],
    is_done: bool,
) -> Vec<text::Span<'a, TaskBodyLink, Font>> {
    let text_color = if is_done { wp.meta_ink } else { wp.text_ink };
    let link_color = if is_done { wp.meta_ink } else { wp.link_ink };
    let mut spans: Vec<text::Span<'a, TaskBodyLink, Font>> = Vec::with_capacity(nodes.len());

    for node in nodes {
        match node {
            BbNode::Text(t) => {
                if !t.is_empty() {
                    spans.push(span(t.clone()).color(text_color));
                }
            }
            BbNode::LineBreak => {
                if !spans.is_empty() {
                    spans.push(span("\n".to_string()));
                }
            }
            BbNode::Link { url } => {
                spans.push(
                    span(url.clone())
                        .color(link_color)
                        .link(TaskBodyLink::Url(url.clone())),
                );
            }
            BbNode::Pname { account_id } => {
                let name = state.resolve_account_name(*account_id);
                spans.push(
                    span(name)
                        .font(theme::font_bold())
                        .color(text_color),
                );
            }
            BbNode::Emoticon { emoji, .. } => {
                spans.push(span((*emoji).to_string()).size(14.0));
            }
            BbNode::SystemText { key } => {
                spans.push(span(lookup_dtext(key, lang.code())).color(wp.meta_ink));
            }
            BbNode::Deleted => {
                spans.push(span(strings(lang).deleted_message.to_string()).color(wp.meta_ink));
            }
            _ => {}
        }
    }

    spans
}

fn make_task_rich_text<'a>(
    spans: Vec<text::Span<'a, TaskBodyLink, Font>>,
    wp: TaskWebPalette,
    is_done: bool,
) -> Element<'a, UiMessage> {
    let text_color = if is_done { wp.meta_ink } else { wp.text_ink };
    rich_text(spans)
        .size(13.0)
        .line_height(1.5)
        .color(text_color)
        .wrapping(text::Wrapping::WordOrGlyph)
        .on_link_click(|link| match link {
            TaskBodyLink::Url(url) => UiMessage::OpenExternalUrl(url),
        })
        .into()
}

fn render_compact_file_chip<'a>(
    p: &ChatworkPalette,
    room_id: u64,
    file_id: u64,
    label: String,
    is_image: bool,
) -> Element<'a, UiMessage> {
    let icon_h = if is_image {
        icons::image_file()
    } else {
        icons::files()
    };
    let chip_row = row![
        icons::icon(icon_h, 12.0, p.accent_primary),
        container(
            text(label)
                .size(12.0)
                .font(theme::font_semibold())
                .color(p.accent_primary)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill)
        .clip(true),
    ]
    .spacing(5.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    button(chip_row)
        .width(Length::Fill)
        .padding([4, 7])
        .style(theme::secondary_button)
        .on_press(UiMessage::OpenInlineFilePreview { room_id, file_id })
        .into()
}

/// Exact 1:1 Live Chatwork Web Task Card (`li > div._taskList`):
/// 1. Task content / BBCode body (`13px`, `line-height: 1.5`, pre-parsed `&task.parsed_nodes`)
/// 2. Inner hairline divider (`#D2DBE5` / Dark `#2D3746`)
/// 3. Requester row (`24px` circular avatar + Name + muted Organization suffix)
/// 4. Assignee row (`24px` circular avatar + Name + muted Organization suffix)
/// 5. Progress row (`0/1 hoàn thành` / `1/1 hoàn thành`)
/// 6. Footer row (`16px` calendar icon + `M/D/YYYY` due date + crimson `Past` pill + rectangular
///    `Hoàn thành` / `Mở lại` button + navy Jump / Delete icon actions)
#[allow(clippy::too_many_arguments)]
fn render_task_card<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    wp: TaskWebPalette,
    lang: Language,
    room: &'a RoomItem,
    task: &'a TaskItem,
    my_id: u64,
    now_ts: i64,
    panel_w: f32,
    web_ui: bool,
) -> Element<'a, UiMessage> {
    let is_done = task.status == TaskStatus::Done;
    let is_my_task = is_task_assigned_to_me(task, my_id);
    let card_visual = resolve_task_card_visual(web_ui, p, wp, is_done, is_my_task);
    let due_style = classify_task_due_style(task, now_ts);
    let room_id = task.room_id;
    let task_id = task.task_id;

    // 1. Task Content / Body (TOP, full width, 13px, line-height 1.5, ZERO parse_bbcode!)
    let body_el: Element<'a, UiMessage> = if !task.parsed_nodes.is_empty() {
        render_task_body_compact(state, p, wp, lang, &task.parsed_nodes, room_id, is_done)
    } else {
        text(task.body.clone())
            .size(13.0)
            .line_height(1.5)
            .color(if is_done { wp.meta_ink } else { wp.text_ink })
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced)
            .into()
    };

    // 2. Inner Horizontal Hairline Divider (`#D2DBE5` / `#203650`, or teal-tinted on my tasks)
    let div_color = card_visual.divider;
    let divider = rule::horizontal(1).style(move |_theme: &Theme| rule::Style {
        color: div_color,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    });

    // 3. Requester Row (`Người tạo :` / `Requester :` / `依頼者 :`)
    let (lbl_requester, lbl_assignee, lbl_progress) = match lang {
        Language::Vi => ("Người tạo :", "Giao cho :", "Trạng thái :"),
        Language::Ja => ("依頼者 :", "担当者 :", "進捗 :"),
        Language::En => ("Requester :", "Assignee :", "Progress :"),
    };
    let meta_label_size = if web_ui { 12.0 } else { 13.0 };

    let requester_row = if task.assigned_by_account_id > 0 {
        let name = resolve_best_sender_name(
            state,
            task.assigned_by_account_id,
            &task.assigned_by_name,
        );
        let av_url = state.resolve_account_avatar_url(task.assigned_by_account_id);
        let org = resolve_account_org(state, room_id, task.assigned_by_account_id);
        render_web_task_person_row(
            state,
            wp,
            room_id,
            lbl_requester,
            task.assigned_by_account_id,
            &av_url,
            name,
            org,
            panel_w,
            web_ui,
        )
    } else {
        row![
            text(lbl_requester)
                .size(meta_label_size)
                .color(wp.label_ink)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
            text("—")
                .size(13.0)
                .color(wp.meta_ink)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6.0)
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill)
        .into()
    };

    // 4. Assignee Row (`Giao cho :` / `Assignee :` / `担当者 :`)
    let assignee_name =
        resolve_best_sender_name(state, task.assignee_account_id, &task.assignee_name);
    let resolved_assignee_av = state.resolve_account_avatar_url(task.assignee_account_id);
    let assignee_avatar_url = if !task.assignee_avatar_url.trim().is_empty() {
        task.assignee_avatar_url.as_str()
    } else {
        resolved_assignee_av.as_str()
    };
    let assignee_org = resolve_account_org(state, room_id, task.assignee_account_id);
    let assignee_row = render_web_task_person_row(
        state,
        wp,
        room_id,
        lbl_assignee,
        task.assignee_account_id,
        assignee_avatar_url,
        assignee_name,
        assignee_org,
        panel_w,
        web_ui,
    );

    // 5. Progress / Status Row (`Trạng thái : X/Y hoàn thành` + multi-assignee accordion)
    let (done_cnt, total_cnt) = task_progress_counts(task);
    let progress_text = format_task_progress_counts(done_cnt, total_cnt, lang);
    let progress_value_color = if web_ui {
        if is_done {
            wp.meta_ink
        } else {
            wp.text_ink
        }
    } else {
        wp.label_ink
    };
    let mut progress_col = column![
        row![
            text(lbl_progress)
                .size(meta_label_size)
                .color(wp.label_ink)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
            text(progress_text)
                .size(if web_ui { 12.0 } else { 13.0 })
                .color(progress_value_color)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6.0)
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill),
    ]
    .spacing(5.0)
    .width(Length::Fill);

    if task.group_assignments.len() > 1 {
        let is_expanded = state.room_info.expanded_task_group_ids.contains(&task_id);
        let group_chevron = if is_expanded {
            icons::chevron_down()
        } else {
            icons::chevron_right()
        };
        let toggle_label = match lang {
            Language::Vi => format!("Danh sách người nhận ({total_cnt})"),
            Language::Ja => format!("担当者一覧 ({total_cnt})"),
            Language::En => format!("Assignees ({total_cnt})"),
        };
        progress_col = progress_col.push(
            button(
                row![
                    icons::icon(group_chevron, 11.0, wp.add_bar_ink),
                    text(toggle_label)
                        .size(12.0)
                        .font(theme::font_semibold())
                        .color(wp.add_bar_ink)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(4.0)
                .align_y(alignment::Vertical::Center),
            )
            .padding([2, 4])
            .style(theme::ghost_button)
            .on_press(UiMessage::ToggleTaskAssigneeList(task_id)),
        );

        if is_expanded {
            let member_max_units = ((panel_w - 116.0).max(60.0) / 7.2).floor().max(8.0) as usize;
            let mut members_col = column![].spacing(4.5).width(Length::Fill);
            for member in &task.group_assignments {
                members_col = members_col.push(render_task_group_member_row(
                    state,
                    p,
                    wp,
                    room_id,
                    member,
                    member_max_units,
                ));
            }
            let list_border = card_visual.divider;
            let list_bg = if web_ui {
                if !is_done && is_my_task {
                    if p.is_dark {
                        theme::hex(0x06292B)
                    } else {
                        theme::hex(0xF3FBF9)
                    }
                } else if p.is_dark {
                    theme::hex(0x13202F)
                } else {
                    theme::hex(0xF8FAFC)
                }
            } else if p.is_dark {
                theme::hex(0x161C24)
            } else {
                theme::hex(0xF8FAFC)
            };
            progress_col = progress_col.push(
                container(members_col)
                    .width(Length::Fill)
                    .padding([6, 8])
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(list_bg)),
                        text_color: Some(wp.text_ink),
                        border: Border {
                            color: list_border,
                            width: 1.0,
                            radius: 4.0.into(),
                        },
                        ..container::Style::default()
                    }),
            );
        }
    }

    // 6. Footer Row: Calendar icon + M/D/YYYY (+ crimson Past pill) | Done/Reopen + Jump/Delete
    let due_str = match task.limit_time.filter(|&ts| ts > 0) {
        Some(ts) => format_task_due(ts, task.limit_type),
        None => match lang {
            Language::Vi => "Chưa đặt".to_string(),
            Language::Ja => "未設定".to_string(),
            Language::En => "Not set".to_string(),
        },
    };
    let (due_color, due_font) = match due_style {
        TaskDueStyle::Overdue | TaskDueStyle::DueToday => (wp.crimson, theme::font_bold()),
        TaskDueStyle::NotSet => (wp.meta_ink, theme::active_ui_font()),
        TaskDueStyle::Normal | TaskDueStyle::Done => (wp.text_ink, theme::active_ui_font()),
    };

    let mut due_left = row![
        icons::icon(icons::leave(), if web_ui { 15.0 } else { 16.0 }, wp.label_ink),
        text(due_str)
            .size(if web_ui { 12.0 } else { 13.0 })
            .font(due_font)
            .color(due_color)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(5.0)
    .align_y(alignment::Vertical::Center);

    if due_style == TaskDueStyle::Overdue {
        let past_label = match lang {
            Language::Vi => "Quá hạn",
            Language::Ja => "期限切れ",
            Language::En => "Past",
        };
        let pill_bg = wp.past_pill_bg;
        let pill_fg = theme::contrast_text_for(pill_bg);
        due_left = due_left.push(
            container(
                text(past_label)
                    .size(11.0)
                    .font(theme::font_semibold())
                    .color(pill_fg)
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([2, 7])
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(pill_bg)),
                text_color: Some(pill_fg),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: if web_ui { 4.0.into() } else { 6.0.into() },
                },
                ..container::Style::default()
            }),
        );
    }

    // Rectangular Complete / Reopen Button (matching Chatwork Web button, NOT checkbox)
    let done_btn_label = match (lang, is_done) {
        (Language::Vi, false) => "Hoàn thành",
        (Language::Vi, true) => "Mở lại",
        (Language::Ja, false) => "完了",
        (Language::Ja, true) => "未完了に戻す",
        (Language::En, false) => "Done",
        (Language::En, true) => "Reopen",
    };
    let db_bg = card_visual.done_btn_bg;
    let db_hover_bg = card_visual.done_btn_hover_bg;
    let db_border = card_visual.done_btn_border;
    let db_hover_border = card_visual.done_btn_hover_border;
    let db_fg = card_visual.done_btn_fg;
    let db_radius = card_visual.done_btn_radius;

    let done_btn = button(
        text(done_btn_label)
            .size(12.0)
            .font(theme::font_semibold())
            .color(db_fg)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
    )
    .padding([3, 9])
    .style(move |_theme: &Theme, status: button::Status| {
        let (bg, border_c) = match status {
            button::Status::Hovered | button::Status::Pressed => (db_hover_bg, db_hover_border),
            _ => (db_bg, db_border),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: db_fg,
            border: Border {
                color: border_c,
                width: 1.0,
                radius: db_radius.into(),
            },
            snap: true,
            ..button::Style::default()
        }
    })
    .on_press(UiMessage::ToggleTaskDone {
        room_id,
        task_id,
        done: !is_done,
    });

    let mut actions_right = row![done_btn]
        .spacing(4.0)
        .align_y(alignment::Vertical::Center);

    let icon_ink = wp.action_icon_ink;
    let icon_hover_bg = wp.action_icon_hover_bg;

    if !task.message_id.trim().is_empty() {
        let jump_tip = match lang {
            Language::Vi => "Xem tin nhắn gốc",
            Language::Ja => "元のメッセージを表示",
            Language::En => "Jump to message",
        };
        let jump_btn = button(icons::icon(icons::external_link(), 15.0, icon_ink))
            .padding([4, 4])
            .style(move |_theme: &Theme, status: button::Status| button::Style {
                background: match status {
                    button::Status::Hovered | button::Status::Pressed => {
                        Some(Background::Color(icon_hover_bg))
                    }
                    _ => None,
                },
                text_color: icon_ink,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 4.0.into(),
                },
                ..button::Style::default()
            })
            .on_press(UiMessage::JumpToMessage {
                room_id,
                message_id: task.message_id.clone(),
            });
        actions_right =
            actions_right.push(styled_tooltip(jump_btn, jump_tip, tooltip::Position::Left));
    }

    let can_edit =
        !room.is_readonly() && (my_id == 0 || task.assigned_by_account_id == my_id);
    if can_edit {
        let edit_tip = match lang {
            Language::Vi => "Sửa task",
            Language::Ja => "タスクを編集",
            Language::En => "Edit task",
        };
        let edit_btn = button(icons::icon(icons::edit_pencil(), 15.0, icon_ink))
            .padding([4, 4])
            .style(move |_theme: &Theme, status: button::Status| button::Style {
                background: match status {
                    button::Status::Hovered | button::Status::Pressed => {
                        Some(Background::Color(icon_hover_bg))
                    }
                    _ => None,
                },
                text_color: icon_ink,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 4.0.into(),
                },
                ..button::Style::default()
            })
            .on_press(UiMessage::OpenEditTaskModal { room_id, task_id });
        actions_right =
            actions_right.push(styled_tooltip(edit_btn, edit_tip, tooltip::Position::Left));
    }

    let can_delete = !room.is_readonly()
        && (my_id == 0
            || task.assigned_by_account_id == my_id
            || task.assignee_account_id == my_id);
    if can_delete {
        let del_tip = match lang {
            Language::Vi => "Xóa task",
            Language::Ja => "タスクを削除",
            Language::En => "Delete task",
        };
        let del_btn = button(icons::icon(icons::trash(), 15.0, icon_ink))
            .padding([4, 4])
            .style(move |_theme: &Theme, status: button::Status| button::Style {
                background: match status {
                    button::Status::Hovered | button::Status::Pressed => {
                        Some(Background::Color(icon_hover_bg))
                    }
                    _ => None,
                },
                text_color: icon_ink,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 4.0.into(),
                },
                ..button::Style::default()
            })
            .on_press(UiMessage::DeleteTask { room_id, task_id });
        actions_right =
            actions_right.push(styled_tooltip(del_btn, del_tip, tooltip::Position::Left));
    }

    let footer: Element<'a, UiMessage> = if panel_w >= 335.0 {
        container(
            row![due_left, space::horizontal(), actions_right]
                .spacing(6.0)
                .align_y(alignment::Vertical::Center)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .padding(Padding {
            top: 2.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        })
        .into()
    } else {
        column![
            due_left,
            row![space::horizontal(), actions_right]
                .align_y(alignment::Vertical::Center)
                .width(Length::Fill),
        ]
        .spacing(6.0)
        .width(Length::Fill)
        .into()
    };

    let card_bg = card_visual.bg;
    let card_border = card_visual.border;
    let card_fg = wp.text_ink;

    container(
        column![
            body_el,
            divider,
            requester_row,
            assignee_row,
            progress_col,
            footer,
        ]
        .spacing(8.0)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(12)
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(card_bg)),
        text_color: Some(card_fg),
        border: Border {
            color: card_border,
            width: 1.0,
            radius: 4.0.into(),
        },
        snap: true,
        ..container::Style::default()
    })
    .into()
}

fn render_task_group_member_row<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    wp: TaskWebPalette,
    room_id: u64,
    member: &'a TaskGroupMember,
    max_units: usize,
) -> Element<'a, UiMessage> {
    let full_name = resolve_best_sender_name(state, member.account_id, &member.name);
    let resolved_av = state.resolve_account_avatar_url(member.account_id);
    let av_url = if !member.avatar_url.trim().is_empty() {
        member.avatar_url.as_str()
    } else {
        resolved_av.as_str()
    };
    let (short_name, _) = truncate_display_units(&full_name, max_units);
    let member_done = member.status == TaskStatus::Done;

    let name_el = styled_tooltip(
        container(
            text(short_name)
                .size(12.0)
                .color(if member_done { wp.meta_ink } else { wp.text_ink })
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill)
        .clip(true),
        full_name.clone(),
        tooltip::Position::Top,
    );

    let status_badge = if member_done {
        text("✓")
            .size(12.0)
            .font(theme::font_bold())
            .color(p.success)
            .shaping(text::Shaping::Advanced)
    } else {
        text("○")
            .size(12.0)
            .color(wp.meta_ink)
            .shaping(text::Shaping::Advanced)
    };

    let row_el = row![
        render_avatar(state, av_url, member.account_id, &full_name, 18.0),
        name_el,
        status_badge,
    ]
    .spacing(6.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    if member.account_id > 0 {
        button(row_el)
            .width(Length::Fill)
            .padding([2, 3])
            .style(theme::ghost_button)
            .on_press(UiMessage::OpenMemberActionModal {
                account_id: member.account_id,
                room_id: Some(room_id),
            })
            .into()
    } else {
        row_el.into()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_web_task_person_row<'a>(
    state: &'a NativeAppState,
    wp: TaskWebPalette,
    room_id: u64,
    label: &'static str,
    account_id: u64,
    avatar_url: &str,
    display_name: String,
    organization_name: String,
    panel_w: f32,
    web_ui: bool,
) -> Element<'a, UiMessage> {
    let tip_text = if organization_name.trim().is_empty() {
        display_name.clone()
    } else {
        format!("{display_name} ({})", organization_name.trim())
    };

    let max_units = task_person_max_units(panel_w, label);
    let (short_name, short_org) =
        format_task_person_truncated(&display_name, &organization_name, max_units);

    let mut name_spans: Vec<text::Span<'a, (), Font>> =
        vec![span(short_name).size(13.0).color(wp.text_ink)];
    if let Some(org_str) = short_org {
        name_spans.push(span(format!(" {org_str}")).size(11.0).color(wp.meta_ink));
    }

    let name_clipped = container(styled_tooltip(
        container(
            rich_text(name_spans)
                .size(13.0)
                .color(wp.text_ink)
                .wrapping(text::Wrapping::None),
        )
        .width(Length::Fill)
        .clip(true),
        tip_text,
        tooltip::Position::Top,
    ))
    .width(Length::Fill)
    .clip(true);

    let person_content = row![
        render_avatar(state, avatar_url, account_id, &display_name, 24.0),
        name_clipped,
    ]
    .spacing(6.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    let person_el: Element<'a, UiMessage> = if account_id > 0 {
        button(person_content)
            .width(Length::Fill)
            .padding([2, 3])
            .style(theme::ghost_button)
            .on_press(UiMessage::OpenMemberActionModal {
                account_id,
                room_id: Some(room_id),
            })
            .into()
    } else {
        person_content.into()
    };

    row![
        text(label)
            .size(if web_ui { 12.0 } else { 13.0 })
            .color(wp.label_ink)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
        person_el,
    ]
    .spacing(4.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill)
    .into()
}

fn format_task_due(ts: i64, limit_type: TaskLimitType) -> String {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| match limit_type {
            TaskLimitType::Time => format!(
                "{}/{}/{} {:02}:{:02}",
                dt.month(),
                dt.day(),
                dt.year(),
                dt.hour(),
                dt.minute()
            ),
            TaskLimitType::Date | TaskLimitType::None => {
                format!("{}/{}/{}", dt.month(), dt.day(), dt.year())
            }
        })
        .unwrap_or_default()
}

fn format_quote_timestamp(ts: i64) -> String {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| {
            format!(
                "{}/{}/{} {:02}:{:02}",
                dt.month(),
                dt.day(),
                dt.year(),
                dt.hour(),
                dt.minute()
            )
        })
        .unwrap_or_default()
}

// =============================================================================
// 4. Quick Files Section + "Mở Quản lý file"
// =============================================================================

fn render_files_section<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    room: &'a RoomItem,
    web_ui: bool,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let rp = right_column_web_palette(p.is_dark);
    let is_open = state.room_info.files_section_open;
    let files = state.files_for_room(room.room_id);
    let count = files.len().max(room.file_num as usize);

    let chevron = if is_open {
        icons::chevron_down()
    } else {
        icons::chevron_right()
    };

    let header_icon_ink = if web_ui {
        rp.section_header_ink
    } else {
        p.text_secondary
    };
    let header_text_ink = if web_ui {
        rp.section_header_ink
    } else {
        p.text_primary
    };
    let count_badge: Element<'a, UiMessage> = if web_ui {
        container(
            text(count.to_string())
                .size(10.0)
                .font(theme::font_semibold())
                .color(rp.section_header_ink),
        )
        .padding([1, 6])
        .style(web_count_badge_style(rp))
        .into()
    } else {
        container(
            text(count.to_string())
                .size(10.5)
                .font(theme::font_semibold())
                .color(p.text_secondary),
        )
        .padding([1, 6])
        .style(theme::muted_badge)
        .into()
    };

    let toggle_header = button(
        row![
            icons::icon(chevron, if web_ui { 12.0 } else { 14.0 }, header_icon_ink),
            icons::icon(icons::files(), if web_ui { 13.0 } else { 14.0 }, header_icon_ink),
            text(s.room_files)
                .size(if web_ui { 12.0 } else { 13.0 })
                .font(if web_ui {
                    theme::font_semibold()
                } else {
                    theme::font_bold()
                })
                .color(header_text_ink)
                .shaping(text::Shaping::Advanced),
            count_badge,
            space::horizontal(),
        ]
        .spacing(6.0)
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([3, 4])
    .style(theme::ghost_button)
    .on_press(UiMessage::ToggleRoomSection {
        section: RoomInfoSection::Files,
    });

    let mut col = column![toggle_header].spacing(8.0).width(Length::Fill);

    if is_open {
        if files.is_empty() {
            if web_ui {
                col = col.push(
                    container(
                        text(s.files_empty)
                            .size(12.0)
                            .color(rp.section_header_ink)
                            .shaping(text::Shaping::Advanced),
                    )
                    .width(Length::Fill)
                    .padding([10, 12])
                    .style(web_framed_card_style(rp, p.text_primary)),
                );
            } else {
                col = col.push(
                    text(s.files_empty)
                        .size(12.0)
                        .color(p.text_muted)
                        .shaping(text::Shaping::Advanced),
                );
            }
        } else {
            let mut list = column![].spacing(5.0).width(Length::Fill);
            for file in files.iter().take(6) {
                list = list.push(render_quick_file_row(state, p, lang, file, web_ui));
            }
            col = col.push(list);
        }

        // Prominent "Mở Quản lý file" button
        let open_mgr_content = row![
            icons::icon(icons::files(), 14.0, p.accent_primary),
            text(s.open_file_manager)
                .size(12.0)
                .font(theme::font_semibold())
                .color(p.accent_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6.0)
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill);

        let open_mgr_btn: Element<'a, UiMessage> = if web_ui {
            button(open_mgr_content)
                .width(Length::Fill)
                .padding([6, 10])
                .style(web_bordered_action_button_style(rp, p.accent_primary))
                .on_press(UiMessage::OpenFileManager(room.room_id))
                .into()
        } else {
            button(open_mgr_content)
                .width(Length::Fill)
                .padding([6, 10])
                .style(theme::secondary_button)
                .on_press(UiMessage::OpenFileManager(room.room_id))
                .into()
        };

        col = col.push(open_mgr_btn);
    }

    container(col).width(Length::Fill).padding([10, 12]).into()
}

fn render_quick_file_row<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    file: &'a FileItem,
    web_ui: bool,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let rp = right_column_web_palette(p.is_dark);
    let thumb_handle = state.file_preview_handle(file.file_id, file.room_id);

    let icon_box: Element<'a, UiMessage> = if let Some(handle) = thumb_handle {
        image(handle.clone())
            .width(Length::Fixed(28.0))
            .height(Length::Fixed(28.0))
            .content_fit(ContentFit::Cover)
            .filter_method(image::FilterMethod::Linear)
            .border_radius(4.0)
            .into()
    } else {
        let icon_handle = if file.category == FileCategory::Images {
            icons::image_file()
        } else {
            icons::files()
        };
        container(icons::icon(icon_handle, 14.0, p.accent_primary))
            .width(Length::Fixed(28.0))
            .height(Length::Fixed(28.0))
            .center_x(Length::Fixed(28.0))
            .center_y(Length::Fixed(28.0))
            .style(theme::subtle_card)
            .into()
    };

    let mut meta_parts = Vec::new();
    if file.filesize > 0 {
        meta_parts.push(format_file_size(file.filesize));
    }
    if !file.uploader_name.is_empty() {
        meta_parts.push(file.uploader_name.clone());
    }
    let meta_text = meta_parts.join(" · ");

    let name_btn = button(
        text(file.filename.clone())
            .size(12.0)
            .font(theme::font_semibold())
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    )
    .padding(0)
    .style(theme::link_button)
    .on_press(UiMessage::OpenInlineFilePreview {
        room_id: file.room_id,
        file_id: file.file_id,
    });

    let dl_ink = if web_ui {
        rp.section_header_ink
    } else {
        p.text_secondary
    };
    let dl_btn = button(icons::icon(icons::download(), 13.0, dl_ink))
        .padding([4, 5])
        .style(theme::ghost_button)
        .on_press(UiMessage::DownloadFile {
            room_id: file.room_id,
            file_id: file.file_id,
            filename: file.filename.clone(),
        });

    let row_el = row![
        icon_box,
        column![
            name_btn,
            text(meta_text)
                .size(if web_ui { 11.0 } else { 10.5 })
                .color(if web_ui {
                    rp.section_header_ink
                } else {
                    p.text_muted
                })
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(1.0)
        .width(Length::Fill),
        styled_tooltip(dl_btn, s.download, tooltip::Position::Left),
    ]
    .spacing(8.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    if web_ui {
        container(row_el)
            .width(Length::Fill)
            .padding([6, 8])
            .style(web_framed_card_style(rp, p.text_primary))
            .into()
    } else {
        container(row_el)
            .width(Length::Fill)
            .padding([5, 6])
            .style(theme::card)
            .into()
    }
}

// =============================================================================
// 5. Room Members Section
// =============================================================================

fn render_members_section<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    room: &'a RoomItem,
    web_ui: bool,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let rp = right_column_web_palette(p.is_dark);
    let is_open = state.room_info.members_section_open;
    let members = state.members_for_room(room.room_id);
    let total_count = members
        .len()
        .max(room.member_ids.len())
        .max(room.member_roles.len());

    let chevron = if is_open {
        icons::chevron_down()
    } else {
        icons::chevron_right()
    };

    let header_icon_ink = if web_ui {
        rp.section_header_ink
    } else {
        p.text_secondary
    };
    let header_text_ink = if web_ui {
        rp.section_header_ink
    } else {
        p.text_primary
    };
    let count_badge: Element<'a, UiMessage> = if web_ui {
        container(
            text(total_count.to_string())
                .size(10.0)
                .font(theme::font_semibold())
                .color(rp.section_header_ink),
        )
        .padding([1, 6])
        .style(web_count_badge_style(rp))
        .into()
    } else {
        container(
            text(total_count.to_string())
                .size(10.5)
                .font(theme::font_semibold())
                .color(p.text_secondary),
        )
        .padding([1, 6])
        .style(theme::muted_badge)
        .into()
    };

    let toggle_header = button(
        row![
            icons::icon(chevron, if web_ui { 12.0 } else { 14.0 }, header_icon_ink),
            icons::icon(icons::group(), if web_ui { 13.0 } else { 14.0 }, header_icon_ink),
            text(s.room_members)
                .size(if web_ui { 12.0 } else { 13.0 })
                .font(if web_ui {
                    theme::font_semibold()
                } else {
                    theme::font_bold()
                })
                .color(header_text_ink)
                .shaping(text::Shaping::Advanced),
            count_badge,
            space::horizontal(),
        ]
        .spacing(6.0)
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([3, 4])
    .style(theme::ghost_button)
    .on_press(UiMessage::ToggleRoomSection {
        section: RoomInfoSection::Members,
    });

    let mut col = column![toggle_header].spacing(8.0).width(Length::Fill);

    if is_open {
        let search = text_input(s.search, &state.room_info.member_search)
            .on_input(UiMessage::RoomMemberSearchChanged)
            .size(12.0)
            .padding([5, 8])
            .width(Length::Fill)
            .style(theme::search_input);
        col = col.push(search);

        let norm_query = normalize_search(state.room_info.member_search.trim());
        let query_tokens: Vec<&str> = norm_query.split_whitespace().collect();
        let mut sorted_members: Vec<&RoomMember> = members
            .iter()
            .filter(|m| {
                if query_tokens.is_empty() {
                    return true;
                }
                let hay = normalize_search(&format!(
                    "{} {} {} {}",
                    m.name, m.chatwork_id, m.organization_name, m.department
                ));
                query_tokens.iter().all(|tok| hay.contains(tok))
            })
            .collect();

        sorted_members.sort_by(|a, b| {
            role_sort_key(a.role)
                .cmp(&role_sort_key(b.role))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        let mut list = column![]
            .spacing(if web_ui { 0.0 } else { 3.0 })
            .width(Length::Fill);
        let mut rendered_count = 0usize;
        let hairline_color = rp.row_hairline;

        for member in sorted_members {
            if web_ui && rendered_count > 0 {
                list = list.push(rule::horizontal(1).style(move |_theme: &Theme| rule::Style {
                    color: hairline_color,
                    radius: 0.0.into(),
                    fill_mode: rule::FillMode::Full,
                    snap: true,
                }));
            }
            list = list.push(render_member_row(
                state,
                p,
                lang,
                room.room_id,
                member,
                web_ui,
            ));
            rendered_count += 1;
        }

        if members.is_empty() && (!room.member_ids.is_empty() || !room.member_roles.is_empty()) {
            let mut seen = std::collections::HashSet::new();
            let mut fallbacks: Vec<RoomMember> = Vec::new();
            for &aid in room.member_ids.iter().chain(room.member_roles.keys()) {
                if aid == 0 || !seen.insert(aid) {
                    continue;
                }
                let known = state.known_accounts.get(&aid);
                let name = state.resolve_account_name(aid);
                let chatwork_id = known.map(|k| k.chatwork_id.clone()).unwrap_or_default();
                let organization_name = known
                    .map(|k| k.organization_name.clone())
                    .unwrap_or_default();
                let department = known.map(|k| k.department.clone()).unwrap_or_default();
                let avatar_url = state.resolve_account_avatar_url(aid);
                let role = room
                    .member_roles
                    .get(&aid)
                    .copied()
                    .unwrap_or(RoomRole::Member);

                if !query_tokens.is_empty() {
                    let hay = normalize_search(&format!(
                        "{name} {chatwork_id} {organization_name} {department}"
                    ));
                    if !query_tokens.iter().all(|tok| hay.contains(tok)) {
                        continue;
                    }
                }
                fallbacks.push(RoomMember {
                    account_id: aid,
                    name,
                    chatwork_id,
                    organization_name,
                    department,
                    avatar_url,
                    role,
                });
            }
            fallbacks.sort_by(|a, b| {
                role_sort_key(a.role)
                    .cmp(&role_sort_key(b.role))
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });
            for fallback in &fallbacks {
                if web_ui && rendered_count > 0 {
                    list = list.push(rule::horizontal(1).style(move |_theme: &Theme| rule::Style {
                        color: hairline_color,
                        radius: 0.0.into(),
                        fill_mode: rule::FillMode::Full,
                        snap: true,
                    }));
                }
                list = list.push(render_member_row(
                    state,
                    p,
                    lang,
                    room.room_id,
                    fallback,
                    web_ui,
                ));
                rendered_count += 1;
            }
        }

        if web_ui && rendered_count > 0 {
            col = col.push(
                container(list)
                    .width(Length::Fill)
                    .padding([4, 4])
                    .style(web_framed_card_style(rp, p.text_primary)),
            );
        } else {
            col = col.push(list);
        }
    }

    container(col).width(Length::Fill).padding([10, 12]).into()
}

fn role_sort_key(role: RoomRole) -> u8 {
    match role {
        RoomRole::Admin => 0,
        RoomRole::Member => 1,
        RoomRole::Readonly => 2,
    }
}

fn render_member_row<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    room_id: u64,
    member: &RoomMember,
    web_ui: bool,
) -> Element<'a, UiMessage> {
    let rp = right_column_web_palette(p.is_dark);
    let display_name = resolve_best_sender_name(state, member.account_id, &member.name);
    let resolved_av = state.resolve_account_avatar_url(member.account_id);
    let avatar_url = if !member.avatar_url.trim().is_empty() {
        member.avatar_url.as_str()
    } else {
        resolved_av.as_str()
    };

    let mut info_col = column![
        text(display_name.clone())
            .size(13.0)
            .font(if member.role == RoomRole::Admin {
                theme::font_semibold()
            } else {
                theme::active_ui_font()
            })
            .color(p.text_primary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(1.0)
    .width(Length::Fill);

    let sub = if !member.department.is_empty() {
        member.department.as_str()
    } else {
        member.organization_name.as_str()
    };
    if !sub.is_empty() {
        info_col = info_col.push(
            text(sub.to_string())
                .size(11.0)
                .color(if web_ui {
                    rp.section_header_ink
                } else {
                    p.text_muted
                })
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        );
    }

    let role_badge = render_role_badge(p, lang, member.role, web_ui);

    let content = row![
        render_avatar(state, avatar_url, member.account_id, &display_name, 26.0),
        info_col,
        role_badge,
    ]
    .spacing(8.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    if member.account_id == 0 {
        return container(content)
            .width(Length::Fill)
            .padding([5, 6])
            .into();
    }

    button(content)
        .width(Length::Fill)
        .padding([5, 6])
        .style(theme::ghost_button)
        .on_press(UiMessage::OpenMemberActionModal {
            account_id: member.account_id,
            room_id: Some(room_id),
        })
        .into()
}

fn render_role_badge<'a>(
    p: &ChatworkPalette,
    lang: Language,
    role: RoomRole,
    web_ui: bool,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let rp = right_column_web_palette(p.is_dark);
    let (label, bg, fg, border_c) = match role {
        RoomRole::Admin => (s.role_admin, p.accent_soft, p.accent_primary, p.accent_primary),
        RoomRole::Member => {
            if web_ui {
                (
                    s.role_member,
                    p.surface_subtle,
                    rp.section_header_ink,
                    rp.card_border,
                )
            } else {
                (s.role_member, p.surface_subtle, p.text_secondary, p.border_subtle)
            }
        }
        RoomRole::Readonly => (s.role_readonly, p.edit_banner_bg, p.warning, p.warning),
    };
    let badge_radius = if web_ui { 4.0 } else { 8.0 };

    container(
        text(label)
            .size(if web_ui { 10.0 } else { 9.5 })
            .font(theme::font_semibold())
            .color(fg)
            .shaping(text::Shaping::Advanced),
    )
    .padding([2, 6])
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(fg),
        border: Border {
            color: border_c,
            width: 1.0,
            radius: badge_radius.into(),
        },
        snap: true,
        ..container::Style::default()
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_task(
        id: u64,
        assignee: u64,
        assigner: u64,
        status: TaskStatus,
        limit: Option<i64>,
    ) -> TaskItem {
        TaskItem {
            task_id: id,
            room_id: 100,
            room_name: "Dev Group".to_string(),
            assigned_by_account_id: assigner,
            assigned_by_name: format!("Assigner {assigner}"),
            assignee_account_id: assignee,
            assignee_name: format!("Assignee {assignee}"),
            assignee_avatar_url: String::new(),
            message_id: format!("m{id}"),
            body: format!("Task #{id}"),
            parsed_nodes: parse_bbcode(&format!("Task #{id}")),
            limit_time: limit,
            limit_type: TaskLimitType::Date,
            status,
            group_key: String::new(),
            group_assignments: Vec::new(),
        }
    }

    #[test]
    fn sidebar_task_title_shows_personal_open_tasks_even_when_the_room_has_more() {
        let mut room = RoomItem {
            mytask_num: 2,
            task_num: 7,
            ..RoomItem::default()
        };
        assert_eq!(my_room_tasks_title(&room, Language::Vi), "Công việc của tôi (2)");

        room.mytask_num = 0;
        assert_eq!(my_room_tasks_title(&room, Language::Vi), "Công việc của tôi (0)");
    }

    #[test]
    fn room_task_filter_counts_and_overdue_logic_work_accurately() {
        let now_ts = 1_700_000_000;
        let my_id = 42;
        let tasks = vec![
            // Overdue task assigned to me by someone else
            sample_task(1, my_id, 99, TaskStatus::Open, Some(now_ts - 3600)),
            // Future open task assigned by me to someone else
            sample_task(2, 77, my_id, TaskStatus::Open, Some(now_ts + 86_400)),
            // Open task assigned by me to me (no due date)
            sample_task(3, my_id, my_id, TaskStatus::Open, None),
            // Done task with past due date (must NOT count as overdue!)
            sample_task(4, my_id, my_id, TaskStatus::Done, Some(now_ts - 7200)),
        ];

        let counts = compute_room_task_counts(&tasks, my_id, now_ts);
        assert_eq!(counts.open, 3);
        assert_eq!(counts.mine, 2);
        assert_eq!(counts.assigned_by_me, 2);
        assert_eq!(counts.done, 1);
        assert_eq!(counts.overdue, 1);

        assert!(is_task_overdue(&tasks[0], now_ts));
        assert!(!is_task_overdue(&tasks[1], now_ts));
        assert!(!is_task_overdue(&tasks[2], now_ts));
        assert!(!is_task_overdue(&tasks[3], now_ts));

        assert!(task_matches_filter(&tasks[0], RoomTaskFilter::Open, my_id));
        assert!(task_matches_filter(&tasks[0], RoomTaskFilter::Mine, my_id));
        assert!(!task_matches_filter(
            &tasks[0],
            RoomTaskFilter::AssignedByMe,
            my_id
        ));
        assert!(task_matches_filter(
            &tasks[1],
            RoomTaskFilter::AssignedByMe,
            my_id
        ));
        assert!(!task_matches_filter(&tasks[1], RoomTaskFilter::Mine, my_id));
        assert!(task_matches_filter(&tasks[3], RoomTaskFilter::Done, my_id));
        assert!(!task_matches_filter(&tasks[3], RoomTaskFilter::Open, my_id));
    }

    #[test]
    fn classifies_web_task_due_style_and_formats_mdy_and_progress() {
        // Construct local midday timestamp so +2h is guaranteed same local calendar day
        let today_midday = Local
            .with_ymd_and_hms(2026, 12, 16, 12, 0, 0)
            .single()
            .expect("valid local date")
            .timestamp();
        let today_evening = today_midday + 2 * 3600;
        let yesterday = today_midday - 86_400;
        let tomorrow = today_midday + 86_400;

        // Open + past => Overdue (crimson bold + Past pill)
        let overdue = sample_task(1, 10, 20, TaskStatus::Open, Some(yesterday));
        assert_eq!(
            classify_task_due_style(&overdue, today_midday),
            TaskDueStyle::Overdue
        );

        // Open + same calendar day & >= now => DueToday (crimson bold, no Past pill)
        let due_today = sample_task(2, 10, 20, TaskStatus::Open, Some(today_evening));
        assert_eq!(
            classify_task_due_style(&due_today, today_midday),
            TaskDueStyle::DueToday
        );

        // Open + future date => Normal
        let future = sample_task(3, 10, 20, TaskStatus::Open, Some(tomorrow));
        assert_eq!(
            classify_task_due_style(&future, today_midday),
            TaskDueStyle::Normal
        );

        // Open + no limit / zero => NotSet
        let no_due = sample_task(4, 10, 20, TaskStatus::Open, None);
        let zero_due = sample_task(5, 10, 20, TaskStatus::Open, Some(0));
        assert_eq!(
            classify_task_due_style(&no_due, today_midday),
            TaskDueStyle::NotSet
        );
        assert_eq!(
            classify_task_due_style(&zero_due, today_midday),
            TaskDueStyle::NotSet
        );

        // Done MUST remain Done even when past due (preserves date, no Past pill)
        let done_past = sample_task(6, 10, 20, TaskStatus::Done, Some(yesterday));
        assert_eq!(
            classify_task_due_style(&done_past, today_midday),
            TaskDueStyle::Done
        );
        assert!(!is_task_overdue(&done_past, today_midday));

        // M/D/YYYY and M/D/YYYY HH:MM formatting matching live Chatwork Web
        let oct_dt = Local
            .with_ymd_and_hms(2026, 5, 7, 9, 23, 0)
            .single()
            .expect("valid local date")
            .timestamp();
        assert_eq!(format_task_due(oct_dt, TaskLimitType::Date), "5/7/2026");
        assert_eq!(
            format_task_due(oct_dt, TaskLimitType::Time),
            "5/7/2026 09:23"
        );
        assert_eq!(format_quote_timestamp(oct_dt), "5/7/2026 09:23");

        // Progress text (`0/1` vs `1/1`) across Vi / En / Ja
        assert_eq!(format_task_progress(false, Language::Vi), "0/1 hoàn thành");
        assert_eq!(format_task_progress(true, Language::Vi), "1/1 hoàn thành");
        assert_eq!(format_task_progress(false, Language::En), "0/1 completed");
        assert_eq!(format_task_progress(true, Language::En), "1/1 completed");
        assert_eq!(format_task_progress(false, Language::Ja), "0/1 完了");
        assert_eq!(format_task_progress(true, Language::Ja), "1/1 完了");
    }

    #[test]
    fn sorts_open_tasks_with_my_tasks_first_then_overdue_and_earliest_due() {
        let now_ts = 1_700_000_000;
        let my_id = 42;
        let tasks = vec![
            // Other user's overdue task (must come AFTER my tasks!)
            sample_task(10, 99, 1, TaskStatus::Open, Some(now_ts - 86_400)),
            // My future task
            sample_task(11, my_id, 1, TaskStatus::Open, Some(now_ts + 86_400)),
            // My overdue task (must be FIRST!)
            sample_task(12, my_id, 1, TaskStatus::Open, Some(now_ts - 3600)),
            // My task without due date (after my dated tasks, before other users' tasks)
            sample_task(13, my_id, 1, TaskStatus::Open, None),
            // Other user's future task (LAST)
            sample_task(14, 77, 1, TaskStatus::Open, Some(now_ts + 7200)),
        ];

        let mut refs: Vec<&TaskItem> = tasks.iter().collect();
        sort_room_tasks_for_display(&mut refs, RoomTaskFilter::Open, my_id, now_ts);
        let ordered_ids: Vec<u64> = refs.iter().map(|t| t.task_id).collect();
        assert_eq!(ordered_ids, vec![12, 11, 13, 10, 14]);

        // Done view sorts newest task_id first regardless of assignee
        let mut done_refs: Vec<&TaskItem> = tasks.iter().collect();
        sort_room_tasks_for_display(&mut done_refs, RoomTaskFilter::Done, my_id, now_ts);
        let done_ids: Vec<u64> = done_refs.iter().map(|t| t.task_id).collect();
        assert_eq!(done_ids, vec![14, 13, 12, 11, 10]);
    }

    #[test]
    fn truncates_task_person_name_and_org_cleanly_for_300px_panel_and_counts_multi_assignees() {
        let max_u = task_person_max_units(300.0, "Giao cho :");
        assert!(max_u >= 10 && max_u <= 22);

        // Long CJK + org name must truncate cleanly with '…' and drop overflow org
        let (short_name, short_org) = format_task_person_truncated(
            "Vu Manh Duc (ドゥック)",
            "THK HOLDINGS VIETNAM CO.LTD",
            max_u,
        );
        assert!(short_name.ends_with('…'));
        assert!(short_org.is_none());

        // Short name leaves room for truncated org suffix
        let (name2, org2) = format_task_person_truncated("Bui Lam", "THK HOLDINGS VIETNAM", 18);
        assert_eq!(name2, "Bui Lam");
        assert!(org2.as_deref().is_some_and(|o| o.ends_with('…')));

        // Multi-assignee progress counts
        let mut grouped = sample_task(99, 1, 2, TaskStatus::Open, None);
        grouped.group_key = "grp-1".to_string();
        grouped.group_assignments = vec![
            TaskGroupMember {
                task_id: 99,
                account_id: 1,
                name: "Alice".to_string(),
                avatar_url: String::new(),
                status: TaskStatus::Done,
            },
            TaskGroupMember {
                task_id: 100,
                account_id: 3,
                name: "Bob".to_string(),
                avatar_url: String::new(),
                status: TaskStatus::Open,
            },
            TaskGroupMember {
                task_id: 101,
                account_id: 4,
                name: "Carol".to_string(),
                avatar_url: String::new(),
                status: TaskStatus::Done,
            },
        ];
        assert_eq!(task_progress_counts(&grouped), (2, 3));
        assert_eq!(
            format_task_progress_counts(2, 3, Language::Vi),
            "2/3 hoàn thành"
        );
    }

    #[test]
    fn formats_ai_header_badge_and_unconfigured_notice_for_cli_mcp_and_http() {
        // 1. CLI provider without model override shows concise CLI label
        let mut cfg = AiConfig::default();
        cfg.select_provider(AiProviderKind::AgyCli);
        let (lbl, tip) = format_ai_header_badge(&cfg);
        assert_eq!(lbl, "agy CLI");
        assert!(tip.contains("Antigravity CLI"));

        // CLI provider WITH model override shows model name
        cfg.model = "gemini-2.5-pro".to_string();
        let (lbl2, tip2) = format_ai_header_badge(&cfg);
        assert_eq!(lbl2, "gemini-2.5-pro");
        assert!(tip2.contains("gemini-2.5-pro"));

        // Custom CLI unconfigured notice
        let mut cli_cfg = AiConfig::default();
        cli_cfg.select_provider(AiProviderKind::CustomCli);
        let cli_notice = format_ai_unconfigured_notice(&cli_cfg, Language::Vi);
        assert!(cli_notice.contains("Custom CLI"));

        // 2. MCP provider with and without tool name
        cfg.select_provider(AiProviderKind::McpHttp);
        let (mcp_empty, _) = format_ai_header_badge(&cfg);
        assert_eq!(mcp_empty, "MCP");

        cfg.mcp_tool_name = "chat_summarize".to_string();
        let (mcp_tool, mcp_tip) = format_ai_header_badge(&cfg);
        assert_eq!(mcp_tool, "MCP · chat_summarize");
        assert!(mcp_tip.contains("chat_summarize"));

        let mcp_notice = format_ai_unconfigured_notice(&cfg, Language::Vi);
        assert!(mcp_notice.contains("MCP"));

        // 3. HTTP provider keeps default model badge & API key notice
        cfg.select_provider(AiProviderKind::OpenAi);
        let (http_lbl, _) = format_ai_header_badge(&cfg);
        assert_eq!(http_lbl, "gpt-4o-mini");
        let http_notice = format_ai_unconfigured_notice(&cfg, Language::Vi);
        assert!(http_notice.contains("API Key"));

        // 4. Cloudflare Workers AI tailored notices (Account ID missing vs API Token missing)
        cfg.select_provider(AiProviderKind::Cloudflare);
        let cf_no_account = format_ai_unconfigured_notice(&cfg, Language::Vi);
        assert!(cf_no_account.contains("Account ID"));
        cfg.cloudflare_account_id = "0123456789abcdef0123456789abcdef".to_string();
        let cf_no_token = format_ai_unconfigured_notice(&cfg, Language::Vi);
        assert!(cf_no_token.contains("Cloudflare API Token"));

        // 5. Gemini Web (Cookie) header badge + tooltip + unconfigured notice
        cfg.select_provider(AiProviderKind::GeminiWeb);
        let (gw_lbl, gw_tip) = format_ai_header_badge(&cfg);
        assert_eq!(gw_lbl, "gemini-3.6-flash");
        assert_eq!(gw_tip, "Gemini Web (Cookie) · gemini-3.6-flash");
        cfg.model = "gemini-3.1-pro@think=2".to_string();
        let (gw_custom, gw_custom_tip) = format_ai_header_badge(&cfg);
        assert_eq!(gw_custom, "gemini-3.1-pro@think=2");
        assert_eq!(gw_custom_tip, "Gemini Web (Cookie) · gemini-3.1-pro@think=2");
        let gw_notice = format_ai_unconfigured_notice(&cfg, Language::Vi);
        assert!(gw_notice.contains("Gemini Web") && gw_notice.contains("Cookie"));
    }

    #[test]
    fn chatwork_web_ui_mode_right_column_tokens_and_task_card_states_match_maruni_and_wcag_aa() {
        use crate::domain::themes::contrast_ratio;

        let (_, light_pal) = theme::resolve_builtin_palette("chatwork-web-100").unwrap();
        let (_, dark_pal) = theme::resolve_builtin_palette("chatwork-web-dark-100").unwrap();

        // 1. Light Web UI mode column, headers, cards & task states
        let rp_light = right_column_web_palette(false);
        assert_eq!(rp_light.column_bg, theme::hex(0xEBEFF4));
        assert_eq!(rp_light.section_header_ink, theme::hex(0x436475));
        assert_eq!(rp_light.card_bg, theme::hex(0xFFFFFF));
        assert_eq!(rp_light.card_border, theme::hex(0xD2DBE5));

        let wp_light = task_web_palette_for(false, true);
        assert_eq!(wp_light.label_ink, theme::hex(0x436475));
        assert_eq!(wp_light.meta_ink, theme::hex(0x436475));
        assert_eq!(wp_light.add_bar_bg, theme::hex(0xFFFFFF));
        assert_eq!(wp_light.add_bar_ink, theme::hex(0x2A477F));

        let open_light = resolve_task_card_visual(true, &light_pal, wp_light, false, false);
        assert_eq!(open_light.bg, theme::hex(0xFFFFFF));
        assert_eq!(open_light.border, theme::hex(0xD2DBE5));
        assert_eq!(open_light.done_btn_bg, theme::hex(0xF8FAFC));
        assert_eq!(open_light.done_btn_border, theme::hex(0x8BA0B9));
        assert_eq!(open_light.done_btn_fg, theme::hex(0x242424));
        assert_eq!(open_light.done_btn_radius, 2.0);

        let mine_light = resolve_task_card_visual(true, &light_pal, wp_light, false, true);
        assert_eq!(mine_light.bg, theme::hex(0xE4F6F3));
        assert_eq!(mine_light.border, theme::hex(0x57CAB3));

        let done_light = resolve_task_card_visual(true, &light_pal, wp_light, true, true);
        assert_eq!(done_light.bg, theme::hex(0xEBEFF4));
        assert_eq!(done_light.border, theme::hex(0xD2DBE5));

        // 2. Dark Web UI mode column, headers, cards & task states
        let rp_dark = right_column_web_palette(true);
        assert_eq!(rp_dark.column_bg, theme::hex(0x0D1723));
        assert_eq!(rp_dark.section_header_ink, theme::hex(0x86A9BB));
        assert_eq!(rp_dark.card_bg, theme::hex(0x182D46));
        assert_eq!(rp_dark.card_border, theme::hex(0x203650));

        let wp_dark = task_web_palette_for(true, true);
        assert_eq!(wp_dark.label_ink, theme::hex(0x86A9BB));
        assert_eq!(wp_dark.meta_ink, theme::hex(0x86A9BB));
        assert_eq!(wp_dark.add_bar_bg, theme::hex(0x182D46));
        assert_eq!(wp_dark.add_bar_ink, theme::hex(0x78A7FF));

        let open_dark = resolve_task_card_visual(true, &dark_pal, wp_dark, false, false);
        assert_eq!(open_dark.bg, theme::hex(0x182D46));
        assert_eq!(open_dark.border, theme::hex(0x203650));
        assert_eq!(open_dark.done_btn_bg, theme::hex(0x182D46));
        assert_eq!(open_dark.done_btn_border, theme::hex(0x36506E));
        assert_eq!(open_dark.done_btn_fg, theme::hex(0xDCE0E5));
        assert_eq!(open_dark.done_btn_radius, 2.0);

        let mine_dark = resolve_task_card_visual(true, &dark_pal, wp_dark, false, true);
        assert_eq!(mine_dark.bg, theme::hex(0x013738));
        assert_eq!(mine_dark.border, theme::hex(0x00856A));

        let done_dark = resolve_task_card_visual(true, &dark_pal, wp_dark, true, true);
        assert_eq!(done_dark.bg, theme::hex(0x111F30));
        assert_eq!(done_dark.border, theme::hex(0x203650));

        // 3. Multi-assignee my-task detection
        let mut grouped = sample_task(50, 99, 1, TaskStatus::Open, None);
        grouped.group_assignments = vec![
            TaskGroupMember {
                task_id: 50,
                account_id: 99,
                name: "Other".to_string(),
                avatar_url: String::new(),
                status: TaskStatus::Open,
            },
            TaskGroupMember {
                task_id: 51,
                account_id: 42,
                name: "Me".to_string(),
                avatar_url: String::new(),
                status: TaskStatus::Open,
            },
        ];
        assert!(is_task_assigned_to_me(&grouped, 42));
        assert!(!is_task_assigned_to_me(&grouped, 77));
        assert!(!is_task_assigned_to_me(&grouped, 0));

        // 4. Non-Web UI mode preserves classic TaskWebPalette unchanged
        let wp_classic = task_web_palette_for(false, false);
        let classic_mine = resolve_task_card_visual(false, &theme::LIGHT, wp_classic, false, true);
        assert_eq!(classic_mine.bg, wp_classic.card_bg);
        assert_eq!(classic_mine.done_btn_radius, 3.0);

        // 5. WCAG AA (>= 4.5:1) contrast check for all Web UI right-column text/surface pairs
        let pairs: &[(&str, Color, Color)] = &[
            ("light header on column_bg", rp_light.section_header_ink, rp_light.column_bg),
            ("light label on card_bg", wp_light.label_ink, open_light.bg),
            ("light label on my_task_bg", wp_light.label_ink, mine_light.bg),
            ("light text on my_task_bg", wp_light.text_ink, mine_light.bg),
            ("light meta on done_task_bg", wp_light.meta_ink, done_light.bg),
            ("light done_btn_fg on done_btn_bg", open_light.done_btn_fg, open_light.done_btn_bg),
            ("dark header on column_bg", rp_dark.section_header_ink, rp_dark.column_bg),
            ("dark label on card_bg", wp_dark.label_ink, open_dark.bg),
            ("dark label on my_task_bg", wp_dark.label_ink, mine_dark.bg),
            ("dark text on my_task_bg", wp_dark.text_ink, mine_dark.bg),
            ("dark meta on done_task_bg", wp_dark.meta_ink, done_dark.bg),
            ("dark done_btn_fg on done_btn_bg", open_dark.done_btn_fg, open_dark.done_btn_bg),
        ];
        for &(label, fg, bg) in pairs {
            let ratio = contrast_ratio(theme::color_to_rgba(fg), theme::color_to_rgba(bg));
            assert!(
                ratio >= 4.5,
                "room_info Web UI pair '{label}' failed WCAG AA ({ratio:.2} < 4.5)"
            );
        }
    }
}
