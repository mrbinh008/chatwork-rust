//! 100% Original Chatwork Web (`www.chatwork.com` Maruni UI) Right Panel.
//!
//! Single continuous scrollable `#EBEFF4` (Light) / `#0D1723` (Dark) column — ZERO tab bar,
//! ZERO hard left vertical border (clean tonal separation from `#F8FAFC` / `#13202F` timeline):
//! 1. Collapsible top `Chatwork AI` lavender-periwinkle band (`#DFE4FA` / `#1B2444`) with
//!    `AI Summary` & `AI Draft` white bordered cards, inline draft composer, latest result card,
//!    and `Recent results` accordion with Clear All & per-item delete controls.
//! 2. Transparent `Description` section directly on `#EBEFF4` / `#0D1723` (with inline edit mode).
//! 3. `1px #D2DBE5` / `#203650` divider + `Tasks (N)` section with full-width `2px`-radius white
//!    `Add Task` bar, `Show tasks assigned to me` checkbox + `Done` toggle, and live Maruni task
//!    cards (normal white, `#E4F6F3`/`#013738` teal my-task tint, muted completed surface,
//!    pre-parsed BBCode body, `22px` requester/assignee rows, crimson `Past` pill, `2px` `Done`
//!    button, and Jump/Edit/Delete actions).

use chrono::{Datelike, Local, TimeZone, Timelike};
use iced::alignment;
use iced::border::{self, Border};
use iced::widget::{
    button, checkbox, column, container, rich_text, row, rule, scrollable, space, span, stack,
    text, text_editor, text_input, tooltip,
};
use iced::{Background, Color, Element, Font, Length, Padding, Theme};

use crate::config::{AiConfig, AiProviderKind, ToolbarButtonKind};
use crate::domain::bbcode::{lookup_dtext, parse_bbcode, BbNode};
use crate::domain::i18n::{strings, Language};
use crate::domain::shortcuts::{ShortcutAction, ShortcutMap};
use crate::ui::composer::format_tool_tooltip;
use crate::ui::icons;
use crate::ui::message_card::{
    render_avatar, resolve_best_sender_name, resolved_lang, styled_tooltip,
};
use crate::ui::state::{
    AiDraftTone, NativeAppState, PreviewTarget, RoomItem, RoomTaskFilter, SettingsTab,
    TaskGroupMember, TaskItem, TaskLimitType, TaskStatus, UiMessage,
};
use crate::ui::theme::{self, ChatworkPalette};

/// Authentic live Chatwork Web (`www.chatwork.com` Maruni Light & Dark) palette for the Right Panel.
#[derive(Debug, Clone, Copy, PartialEq)]
struct WebRightPalette {
    column_bg: Color,
    divider: Color,
    ai_band_bg: Color,
    ai_band_border: Color,
    ai_badge_bg: Color,
    ai_badge_fg: Color,
    ai_btn_bg: Color,
    ai_btn_hover_bg: Color,
    ai_btn_border: Color,
    ai_btn_hover_border: Color,
    ai_btn_ink: Color,
    ai_header_action_ink: Color,
    card_bg: Color,
    card_border: Color,
    my_task_bg: Color,
    my_task_border: Color,
    my_task_divider: Color,
    done_task_bg: Color,
    done_task_border: Color,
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

fn web_right_palette(is_dark: bool) -> WebRightPalette {
    if is_dark {
        WebRightPalette {
            column_bg: theme::hex(0x0D1723),
            divider: theme::hex(0x203650),
            ai_band_bg: theme::hex(0x1B2444),
            ai_band_border: theme::hex(0x2A3660),
            ai_badge_bg: theme::hex(0x6D5CE7),
            ai_badge_fg: theme::hex(0xFFFFFF),
            ai_btn_bg: theme::hex(0x182D46),
            ai_btn_hover_bg: theme::hex(0x1F3552),
            ai_btn_border: theme::hex(0x36506E),
            ai_btn_hover_border: theme::hex(0x78A7FF),
            ai_btn_ink: theme::hex(0xDCE0E5),
            ai_header_action_ink: theme::hex(0x86A9BB),
            card_bg: theme::hex(0x182D46),
            card_border: theme::hex(0x203650),
            my_task_bg: theme::hex(0x013738),
            my_task_border: theme::hex(0x00856A),
            my_task_divider: theme::hex(0x0E524F),
            done_task_bg: theme::hex(0x111F30),
            done_task_border: theme::hex(0x203650),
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
            past_pill_bg: theme::hex(0xC42760),
            done_btn_bg: theme::hex(0x182D46),
            done_btn_hover_bg: theme::hex(0x1F3552),
            done_btn_border: theme::hex(0x36506E),
            done_btn_hover_border: theme::hex(0x78A7FF),
            action_icon_ink: theme::hex(0x86A9BB),
            action_icon_hover_bg: theme::hex_alpha(0x78A7FF, 0.16),
        }
    } else {
        WebRightPalette {
            column_bg: theme::hex(0xEBEFF4),
            divider: theme::hex(0xD2DBE5),
            ai_band_bg: theme::hex(0xDFE4FA),
            ai_band_border: theme::hex(0xC5CFE8),
            ai_badge_bg: theme::hex(0x5B4BE8),
            ai_badge_fg: theme::hex(0xFFFFFF),
            ai_btn_bg: theme::hex(0xFFFFFF),
            ai_btn_hover_bg: theme::hex(0xF6F8FF),
            ai_btn_border: theme::hex(0xC5CFE8),
            ai_btn_hover_border: theme::hex(0x2A477F),
            ai_btn_ink: theme::hex(0x2A477F),
            ai_header_action_ink: theme::hex(0x2A477F),
            card_bg: theme::hex(0xFFFFFF),
            card_border: theme::hex(0xD2DBE5),
            my_task_bg: theme::hex(0xE4F6F3),
            my_task_border: theme::hex(0x57CAB3),
            my_task_divider: theme::hex(0xB8E4DC),
            done_task_bg: theme::hex(0xEBEFF4),
            done_task_border: theme::hex(0xD2DBE5),
            add_bar_bg: theme::hex(0xFFFFFF),
            add_bar_border: theme::hex(0xFFFFFF),
            add_bar_hover_border: theme::hex(0x78A7FF),
            add_bar_ink: theme::hex(0x2A477F),
            text_ink: theme::hex(0x242424),
            label_ink: theme::hex(0x436475),
            meta_ink: theme::hex(0x436475),
            quote_rule: theme::hex(0x436475),
            link_ink: theme::hex(0x1A50B7),
            mint_bg: theme::hex(0x57CAB3),
            mint_fg: theme::hex(0x004235),
            rp_right_bg: theme::hex(0xF8FAFC),
            rp_right_border: theme::hex(0x899FB8),
            info_bg: theme::hex(0xFFFFFF),
            info_border: theme::hex(0xB8C2CC),
            crimson: theme::hex(0xC42760),
            past_pill_bg: theme::hex(0xC42760),
            done_btn_bg: theme::hex(0xF8FAFC),
            done_btn_hover_bg: theme::hex(0xFFFFFF),
            done_btn_border: theme::hex(0x8BA0B9),
            done_btn_hover_border: theme::hex(0x2A477F),
            action_icon_ink: theme::hex(0x2A477F),
            action_icon_hover_bg: theme::hex_alpha(0xCCDFF5, 0.50),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct TaskCardSurface {
    bg: Color,
    border: Color,
    divider: Color,
}

fn resolve_task_card_surface(
    wp: WebRightPalette,
    is_done: bool,
    is_my_task: bool,
) -> TaskCardSurface {
    if is_done {
        TaskCardSurface {
            bg: wp.done_task_bg,
            border: wp.done_task_border,
            divider: wp.done_task_border,
        }
    } else if is_my_task {
        TaskCardSurface {
            bg: wp.my_task_bg,
            border: wp.my_task_border,
            divider: wp.my_task_divider,
        }
    } else {
        TaskCardSurface {
            bg: wp.card_bg,
            border: wp.card_border,
            divider: wp.divider,
        }
    }
}

fn web_column_container<'a>(
    content: Element<'a, UiMessage>,
    panel_width: f32,
    wp: WebRightPalette,
) -> Element<'a, UiMessage> {
    container(content)
        .width(Length::Fixed(panel_width))
        .height(Length::Fill)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(wp.column_bg)),
            text_color: Some(wp.text_ink),
            border: Border::default(),
            snap: true,
            ..container::Style::default()
        })
        .into()
}

fn horizontal_divider<'a>(color: Color) -> Element<'a, UiMessage> {
    rule::horizontal(1)
        .style(move |_theme: &Theme| rule::Style {
            color,
            radius: 0.0.into(),
            fill_mode: rule::FillMode::Full,
            snap: true,
        })
        .into()
}

/// Render the 100% live Chatwork Web single-flow Right Panel (`Chatwork AI` + `Description` + `Tasks`).
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let wp = web_right_palette(p.is_dark);
    let lang = resolved_lang(state);
    let s = strings(lang);
    let panel_width = state.effective_right_panel_width().max(210.0);

    let Some(room) = state.active_room() else {
        let empty = container(
            text(s.select_room_prompt)
                .size(13.0)
                .font(theme::active_ui_font())
                .color(wp.meta_ink)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .padding(16)
        .into();
        return web_column_container(empty, panel_width, wp);
    };

    let mut flow = column![].spacing(0.0).width(Length::Fill);

    // 1. Top Collapsible `Chatwork AI` Lavender-Periwinkle Band (when AI is enabled)
    if state.config.ai.enabled {
        flow = flow
            .push(render_chatwork_ai_band(state, &p, wp, lang))
            .push(horizontal_divider(wp.ai_band_border));
    }

    // 2. Transparent `Description` Section directly on `#EBEFF4` / `#0D1723`
    flow = flow
        .push(render_description_section(state, &p, wp, lang, room))
        .push(horizontal_divider(wp.divider));

    // 3. `Tasks (N)` Section with Add Task bar, filter row & live Maruni task cards
    flow = flow.push(render_tasks_section(state, &p, wp, lang, room));

    let padded_flow = container(flow)
        .width(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: 0.0,
            bottom: 14.0,
            left: 0.0,
        });

    let body = scrollable(padded_flow)
        .width(Length::Fill)
        .height(Length::Fill)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .into();

    web_column_container(body, panel_width, wp)
}

// =============================================================================
// 1. Top Collapsible `Chatwork AI` Panel (`#DFE4FA` Light / `#1B2444` Dark)
// =============================================================================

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
                "Chưa nhập lệnh CLI cho Custom CLI. Mở Cài đặt để nhập lệnh CLI và sử dụng Chatwork AI."
                    .to_string()
            }
            Language::Ja => {
                "Custom CLI のコマンドが未設定です。設定からコマンドを入力すると Chatwork AI を使用できます。"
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
                "Chưa cấu hình MCP URL hoặc chưa chọn Tool MCP. Mở Cài đặt để kết nối MCP Server."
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
                "Chưa cấu hình API Key cho {provider_name}. Thêm API Key trong Cài đặt để dùng Chatwork AI."
            ),
            Language::Ja => format!(
                "{provider_name} の API キーが未設定です。設定から API キーを追加すると Chatwork AI が使えます。"
            ),
            Language::En => format!(
                "API key is not configured for {provider_name}. Add an API key in Settings to use Chatwork AI."
            ),
        }
    }
}

fn ai_card_style(wp: WebRightPalette) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(wp.ai_btn_bg)),
        text_color: Some(wp.text_ink),
        border: Border {
            color: wp.ai_btn_border,
            width: 1.0,
            radius: 4.0.into(),
        },
        snap: true,
        ..container::Style::default()
    }
}

fn render_chatwork_ai_band<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    wp: WebRightPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let is_collapsed = state.web_ai_panel_collapsed;
    let collapse_icon = if is_collapsed {
        icons::chevron_down()
    } else {
        icons::chevron_up()
    };

    let sparkle_badge = container(icons::icon(icons::sparkles(), 12.0, wp.ai_badge_fg))
        .width(Length::Fixed(20.0))
        .height(Length::Fixed(20.0))
        .center_x(Length::Fixed(20.0))
        .center_y(Length::Fixed(20.0))
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(wp.ai_badge_bg)),
            text_color: Some(wp.ai_badge_fg),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 999.0.into(),
            },
            snap: true,
            ..container::Style::default()
        });

    let toggle_title_btn = button(
        row![
            icons::icon(collapse_icon, 12.0, wp.ai_header_action_ink),
            sparkle_badge,
            text("Chatwork AI")
                .size(13.0)
                .font(theme::font_bold())
                .color(wp.text_ink)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6.0)
        .align_y(alignment::Vertical::Center),
    )
    .padding([2, 2])
    .style(theme::ghost_button)
    .on_press(UiMessage::WebToggleAiPanelCollapsed);

    let recent_count = state.ai.recent_results.len();
    let recent_label = match lang {
        Language::Vi => {
            if recent_count > 0 {
                format!("Gần đây ({recent_count})")
            } else {
                "Kết quả gần đây".to_string()
            }
        }
        Language::Ja => {
            if recent_count > 0 {
                format!("最近の結果 ({recent_count})")
            } else {
                "最近の結果".to_string()
            }
        }
        Language::En => {
            if recent_count > 0 {
                format!("Recent results ({recent_count})")
            } else {
                "Recent results".to_string()
            }
        }
    };

    let recent_btn = button(
        row![
            icons::icon(icons::clock(), 12.0, wp.ai_header_action_ink),
            text(recent_label)
                .size(12.0)
                .font(theme::font_semibold())
                .color(wp.ai_header_action_ink)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4.0)
        .align_y(alignment::Vertical::Center),
    )
    .padding([2, 4])
    .style(theme::ghost_button)
    .on_press(UiMessage::AiToggleRecentResults);

    let mut header_row = row![toggle_title_btn, space::horizontal(), recent_btn]
        .spacing(4.0)
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill);

    if recent_count > 0 {
        let clear_tip = match lang {
            Language::Vi => "Xóa lịch sử kết quả AI",
            Language::Ja => "AIの結果履歴をすべて削除",
            Language::En => "Clear AI result history",
        };
        let clear_btn = button(icons::icon(icons::trash(), 12.0, p.danger))
            .padding([3, 4])
            .style(theme::ghost_button)
            .on_press(UiMessage::AiClearRecentResults);
        header_row = header_row.push(styled_tooltip(clear_btn, clear_tip, tooltip::Position::Left));
    }

    let mut col = column![header_row].spacing(8.0).width(Length::Fill);

    if !is_collapsed {
        if !state.ai_has_credentials() {
            let notice = format_ai_unconfigured_notice(&state.config.ai, lang);
            let provider = state.config.ai.provider;
            let cfg_icon = if provider.is_cli() {
                icons::terminal()
            } else if provider.is_gemini_web() {
                icons::translate()
            } else if provider.is_mcp() {
                icons::plug()
            } else {
                icons::key()
            };
            let cfg_label = match lang {
                Language::Vi => "Cấu hình AI Provider",
                Language::Ja => "AIプロバイダーを設定",
                Language::En => "Configure AI Provider",
            };
            col = col.push(
                container(
                    column![
                        text(notice)
                            .size(12.0)
                            .font(theme::active_ui_font())
                            .line_height(1.42)
                            .color(wp.meta_ink)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .shaping(text::Shaping::Advanced),
                        button(
                            row![
                                icons::icon(cfg_icon, 13.0, p.text_on_accent),
                                text(cfg_label)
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
                    .width(Length::Fill),
                )
                .width(Length::Fill)
                .padding([10, 10])
                .style(ai_card_style(wp)),
            );
        } else {
            // Two equal-width crisp white bordered action cards (`height: 52px`) matching live Web
            let sum_label = match lang {
                Language::Vi => "Tóm tắt AI",
                Language::Ja => "AI要約",
                Language::En => "AI Summary",
            };
            let draft_label = match lang {
                Language::Vi => "Soạn tin AI",
                Language::Ja => "AI下書き",
                Language::En => "AI Draft",
            };

            let mut sum_btn = button(
                container(
                    column![
                        icons::icon(icons::list(), 16.0, wp.ai_btn_ink),
                        text(sum_label)
                            .size(12.0)
                            .font(theme::font_bold())
                            .color(wp.ai_btn_ink)
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(4.0)
                    .align_x(alignment::Horizontal::Center),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .clip(true),
            )
            .width(Length::FillPortion(1))
            .height(Length::Fixed(52.0))
            .padding([6, 6])
            .style(move |_theme: &Theme, status: button::Status| {
                let (bg, border_c) = match status {
                    button::Status::Hovered | button::Status::Pressed => {
                        (wp.ai_btn_hover_bg, wp.ai_btn_hover_border)
                    }
                    _ => (wp.ai_btn_bg, wp.ai_btn_border),
                };
                button::Style {
                    background: Some(Background::Color(bg)),
                    text_color: wp.ai_btn_ink,
                    border: Border {
                        color: border_c,
                        width: 1.0,
                        radius: 4.0.into(),
                    },
                    snap: true,
                    ..button::Style::default()
                }
            });

            if !state.ai.loading {
                sum_btn = sum_btn.on_press(UiMessage::AiSummarizeActiveRoom);
            }

            let draft_open = state.room_info.ai_show_draft_box;
            let draft_btn = button(
                container(
                    column![
                        icons::icon(icons::edit_pencil(), 16.0, wp.ai_btn_ink),
                        text(draft_label)
                            .size(12.0)
                            .font(theme::font_bold())
                            .color(wp.ai_btn_ink)
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(4.0)
                    .align_x(alignment::Horizontal::Center),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .clip(true),
            )
            .width(Length::FillPortion(1))
            .height(Length::Fixed(52.0))
            .padding([6, 6])
            .style(move |_theme: &Theme, status: button::Status| {
                let (bg, border_c, border_w) = if draft_open {
                    (wp.ai_btn_hover_bg, wp.ai_btn_hover_border, 1.5)
                } else {
                    match status {
                        button::Status::Hovered | button::Status::Pressed => {
                            (wp.ai_btn_hover_bg, wp.ai_btn_hover_border, 1.0)
                        }
                        _ => (wp.ai_btn_bg, wp.ai_btn_border, 1.0),
                    }
                };
                button::Style {
                    background: Some(Background::Color(bg)),
                    text_color: wp.ai_btn_ink,
                    border: Border {
                        color: border_c,
                        width: border_w,
                        radius: 4.0.into(),
                    },
                    snap: true,
                    ..button::Style::default()
                }
            })
            .on_press(UiMessage::AiToggleDraftBox);

            col = col.push(
                row![sum_btn, draft_btn]
                    .spacing(8.0)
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
                                .size(11.0)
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
                let prompt_input =
                    text_input(prompt_placeholder, &state.room_info.ai_draft_prompt)
                        .on_input(UiMessage::AiDraftPromptChanged)
                        .on_submit(UiMessage::AiRunDraftMessage)
                        .font(theme::active_ui_font())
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

                col = col.push(
                    container(
                        column![
                            row(tone_chips)
                                .spacing(4.0)
                                .wrap()
                                .vertical_spacing(4.0),
                            prompt_input,
                            gen_btn,
                        ]
                        .spacing(7.0)
                        .width(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([8, 9])
                    .style(ai_card_style(wp)),
                );
            }

            // Loading spinner banner
            if state.ai.loading {
                let loading_text = if state.ai.active_label.trim().is_empty() {
                    match lang {
                        Language::Vi => "Đang xử lý với Chatwork AI…",
                        Language::Ja => "Chatwork AI が処理中…",
                        Language::En => "Working with Chatwork AI…",
                    }
                    .to_string()
                } else {
                    state.ai.active_label.clone()
                };
                col = col.push(
                    container(
                        row![
                            icons::icon_rotated(
                                icons::refresh(),
                                14.0,
                                wp.ai_badge_bg,
                                state.animation_spin_radians(),
                            ),
                            text(loading_text)
                                .size(12.0)
                                .font(theme::font_semibold())
                                .color(wp.ai_btn_ink)
                                .wrapping(text::Wrapping::WordOrGlyph)
                                .shaping(text::Shaping::Advanced),
                        ]
                        .spacing(6.0)
                        .align_y(alignment::Vertical::Center)
                        .width(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([7, 9])
                    .style(ai_card_style(wp)),
                );
            }

            // Error banner
            if let Some(err) = &state.ai.error {
                let err_bg = p.danger_soft;
                let err_fg = p.danger;
                let err_border = Color { a: 0.35, ..p.danger };
                let settings_label = match lang {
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
                                    .font(theme::active_ui_font())
                                    .line_height(1.4)
                                    .color(err_fg)
                                    .wrapping(text::Wrapping::WordOrGlyph)
                                    .shaping(text::Shaping::Advanced),
                            ]
                            .spacing(5.0)
                            .align_y(alignment::Vertical::Top)
                            .width(Length::Fill),
                            button(
                                text(settings_label)
                                    .size(11.0)
                                    .font(theme::font_semibold())
                                    .color(wp.ai_btn_ink)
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
                            radius: 4.0.into(),
                        },
                        snap: true,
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
                let close_btn = button(icons::icon(icons::close(), 12.0, wp.meta_ink))
                    .padding([2, 4])
                    .style(theme::ghost_button)
                    .on_press(UiMessage::AiClearResult);

                let res_header = row![
                    text(res.title.clone())
                        .size(12.0)
                        .font(theme::font_bold())
                        .color(wp.text_ink)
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
                            icons::icon(icons::copy(), 12.0, wp.meta_ink),
                            text(copy_label)
                                .size(11.0)
                                .font(theme::font_semibold())
                                .color(wp.text_ink)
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

                col = col.push(
                    container(
                        column![
                            res_header,
                            text(meta_line)
                                .size(11.0)
                                .font(theme::active_ui_font())
                                .color(wp.meta_ink)
                                .wrapping(text::Wrapping::WordOrGlyph)
                                .shaping(text::Shaping::Advanced),
                            horizontal_divider(wp.divider),
                            text(res.content.clone())
                                .size(13.0)
                                .font(theme::active_ui_font())
                                .line_height(1.45)
                                .color(wp.text_ink)
                                .wrapping(text::Wrapping::WordOrGlyph)
                                .shaping(text::Shaping::Advanced),
                            row(action_btns)
                                .spacing(6.0)
                                .align_y(alignment::Vertical::Center)
                                .wrap()
                                .vertical_spacing(5.0),
                        ]
                        .spacing(6.0)
                        .width(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([10, 11])
                    .style(ai_card_style(wp)),
                );
            }

            // Collapsible Recent Results Accordion (with Clear History + Per-Item Delete)
            if state.room_info.ai_show_recent {
                if state.ai.recent_results.is_empty() {
                    let empty_recent = match lang {
                        Language::Vi => "Chưa có kết quả AI gần đây.",
                        Language::Ja => "最近のAI結果はありません。",
                        Language::En => "No recent AI results yet.",
                    };
                    col = col.push(
                        container(
                            text(empty_recent)
                                .size(12.0)
                                .font(theme::active_ui_font())
                                .color(wp.meta_ink)
                                .shaping(text::Shaping::Advanced),
                        )
                        .width(Length::Fill)
                        .padding([8, 10])
                        .style(ai_card_style(wp)),
                    );
                } else {
                    let clear_history_label = match lang {
                        Language::Vi => "Xóa lịch sử",
                        Language::Ja => "履歴を削除",
                        Language::En => "Clear history",
                    };
                    let delete_item_tip = match lang {
                        Language::Vi => "Xóa mục này",
                        Language::Ja => "この履歴を削除",
                        Language::En => "Delete item",
                    };
                    let active_id = state.ai.latest_result.as_ref().map(|r| r.id);

                    let mut rec_list = column![
                        row![
                            text(match lang {
                                Language::Vi => format!("Lịch sử AI ({recent_count})"),
                                Language::Ja => format!("AI履歴 ({recent_count})"),
                                Language::En => format!("AI history ({recent_count})"),
                            })
                            .size(11.0)
                            .font(theme::font_semibold())
                            .color(wp.meta_ink)
                            .shaping(text::Shaping::Advanced),
                            space::horizontal(),
                            button(
                                row![
                                    icons::icon(icons::trash(), 11.0, p.danger),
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
                            .padding([2, 5])
                            .style(theme::ghost_button)
                            .on_press(UiMessage::AiClearRecentResults),
                        ]
                        .spacing(6.0)
                        .align_y(alignment::Vertical::Center)
                        .width(Length::Fill),
                    ]
                    .spacing(5.0)
                    .width(Length::Fill);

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
                                            wp.link_ink
                                        } else {
                                            wp.text_ink
                                        })
                                        .wrapping(text::Wrapping::None)
                                        .shaping(text::Shaping::Advanced),
                                )
                                .width(Length::Fill)
                                .clip(true),
                                container(
                                    text(sub_short)
                                        .size(11.0)
                                        .font(theme::active_ui_font())
                                        .color(wp.meta_ink)
                                        .wrapping(text::Wrapping::None)
                                        .shaping(text::Shaping::Advanced),
                                )
                                .width(Length::Fill)
                                .clip(true),
                            ]
                            .spacing(2.0)
                            .width(Length::Fill),
                        )
                        .width(Length::Fill)
                        .padding([5, 8])
                        .style(move |_theme: &Theme, status: button::Status| {
                            let (bg, border_c) = if is_selected {
                                (wp.ai_btn_hover_bg, wp.ai_btn_hover_border)
                            } else {
                                match status {
                                    button::Status::Hovered | button::Status::Pressed => {
                                        (wp.ai_btn_hover_bg, wp.ai_btn_hover_border)
                                    }
                                    _ => (wp.ai_btn_bg, wp.ai_btn_border),
                                }
                            };
                            button::Style {
                                background: Some(Background::Color(bg)),
                                text_color: wp.text_ink,
                                border: Border {
                                    color: border_c,
                                    width: 1.0,
                                    radius: 4.0.into(),
                                },
                                snap: true,
                                ..button::Style::default()
                            }
                        })
                        .on_press(UiMessage::AiSelectRecentResult(entry.id));

                        let del_item_btn = styled_tooltip(
                            button(icons::icon(icons::trash(), 12.0, wp.meta_ink))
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

    container(col)
        .width(Length::Fill)
        .padding([10, 12])
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(wp.ai_band_bg)),
            text_color: Some(wp.text_ink),
            border: Border::default(),
            snap: true,
            ..container::Style::default()
        })
        .into()
}

// =============================================================================
// 2. Transparent `Description` Section directly on `#EBEFF4` / `#0D1723`
// =============================================================================

fn render_description_section<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    wp: WebRightPalette,
    lang: Language,
    room: &'a RoomItem,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let editing = state.room_info.editing_description;

    let desc_title = match lang {
        Language::Vi => "Mô tả",
        Language::Ja => "概要",
        Language::En => "Description",
    };

    let mut header = row![
        text(desc_title)
            .size(14.0)
            .font(theme::font_bold())
            .color(wp.text_ink)
            .shaping(text::Shaping::Advanced),
        space::horizontal(),
    ]
    .spacing(6.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    if !editing && !room.is_readonly() {
        let edit_btn = button(icons::icon(icons::edit_pencil(), 14.0, wp.action_icon_ink))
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
            let btn = button(icons::icon(handle.clone(), 15.0, wp.action_icon_ink))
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
        let preview_btn = button(icons::icon(icons::preview(), 15.0, wp.link_ink))
            .padding([4, 5])
            .style(theme::toolbar_button(false))
            .on_press(UiMessage::OpenMessagePreview(PreviewTarget::RoomDescription));
        tb = tb.push(styled_tooltip(preview_btn, preview_tip, tooltip::Position::Top));

        let editor = text_editor(&state.room_info.description_editor)
            .placeholder(desc_title)
            .on_action(UiMessage::RoomDescriptionAction)
            .height(Length::Fixed(130.0))
            .padding([6, 8])
            .font(theme::active_ui_font())
            .size(13.0)
            .wrapping(text::Wrapping::WordOrGlyph)
            .style(theme::description_editor);

        let cancel_btn = button(
            text(s.cancel)
                .size(12.0)
                .font(theme::active_ui_font())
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

        content_col = content_col.push(
            container(
                column![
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
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding([10, 10])
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(wp.card_bg)),
                text_color: Some(wp.text_ink),
                border: Border {
                    color: wp.card_border,
                    width: 1.0,
                    radius: 4.0.into(),
                },
                snap: true,
                ..container::Style::default()
            }),
        );
    } else if room.description.trim().is_empty() {
        content_col = content_col.push(
            text(s.no_description)
                .size(13.0)
                .font(theme::active_ui_font())
                .line_height(1.45)
                .color(wp.meta_ink)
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
        // Live www.chatwork.com renders description directly on `#EBEFF4` / `#0D1723` (ZERO card wrapper!)
        content_col = content_col.push(render_web_bbcode_body(
            state,
            p,
            wp,
            lang,
            &nodes,
            room.room_id,
            false,
        ));

        if is_long {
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
            content_col = content_col.push(
                button(
                    text(toggle_label)
                        .size(12.0)
                        .font(theme::font_semibold())
                        .color(wp.link_ink)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([2, 0])
                .style(theme::link_button)
                .on_press(UiMessage::ToggleRoomDescriptionExpanded),
            );
        }
    }

    container(content_col)
        .width(Length::Fill)
        .padding([12, 12])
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
// 3. Live Chatwork Web `Tasks (N)` Section (`#_roomTask`)
// =============================================================================

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct TaskCounts {
    open: usize,
    done: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskDueStyle {
    Overdue,
    DueToday,
    Normal,
    Done,
    NotSet,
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

fn task_matches_filter(task: &TaskItem, filter: RoomTaskFilter, my_id: u64) -> bool {
    match filter {
        RoomTaskFilter::Open => task.status == TaskStatus::Open,
        RoomTaskFilter::Mine => task.status == TaskStatus::Open && is_task_assigned_to_me(task, my_id),
        RoomTaskFilter::AssignedByMe => {
            task.status == TaskStatus::Open && my_id != 0 && task.assigned_by_account_id == my_id
        }
        RoomTaskFilter::Done => task.status == TaskStatus::Done,
    }
}

fn compute_task_counts(tasks: &[TaskItem]) -> TaskCounts {
    let mut counts = TaskCounts::default();
    for t in tasks {
        match t.status {
            TaskStatus::Open => counts.open += 1,
            TaskStatus::Done => counts.done += 1,
        }
    }
    counts
}

fn sort_tasks_for_web(
    filtered: &mut Vec<&TaskItem>,
    filter: RoomTaskFilter,
    my_id: u64,
    now_ts: i64,
) {
    if filter == RoomTaskFilter::Done {
        filtered.sort_by(|a, b| b.task_id.cmp(&a.task_id));
    } else {
        filtered.sort_by(|a, b| {
            let a_mine = is_task_assigned_to_me(a, my_id);
            let b_mine = is_task_assigned_to_me(b, my_id);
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
    let label_px = (label.chars().count() as f32) * 6.5;
    let avail_px = (panel_w - 60.0 - label_px - 34.0).max(52.0);
    (avail_px / 7.5).floor().max(6.0) as usize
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

fn render_tasks_section<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    wp: WebRightPalette,
    lang: Language,
    room: &'a RoomItem,
) -> Element<'a, UiMessage> {
    let tasks = state.tasks_for_room(room.room_id);
    let my_id = state.my_account_id();
    let now_ts = Local::now().timestamp();
    let counts = compute_task_counts(tasks);
    let open_count = if tasks.is_empty() {
        (room.task_num as usize).max(room.mytask_num as usize)
    } else {
        counts.open
    };
    let panel_w = state.effective_right_panel_width();

    // A. Bold `14px` `Tasks (N)` header
    let header_title = match lang {
        Language::Vi => format!("Nhiệm vụ ({open_count})"),
        Language::Ja => format!("タスク ({open_count})"),
        Language::En => format!("Tasks ({open_count})"),
    };

    let refresh_tip = match lang {
        Language::Vi => "Tải lại danh sách nhiệm vụ",
        Language::Ja => "タスク一覧を再読み込み",
        Language::En => "Refresh tasks",
    };
    let refresh_icon = if state.room_info.tasks_loading {
        icons::icon_rotated(
            icons::refresh(),
            14.0,
            wp.add_bar_ink,
            state.animation_spin_radians(),
        )
    } else {
        icons::icon(icons::refresh(), 14.0, wp.meta_ink)
    };
    let refresh_btn = button(refresh_icon)
        .padding([3, 5])
        .style(theme::ghost_button)
        .on_press(UiMessage::RefreshRoomTasks(room.room_id));

    let header_row = row![
        text(header_title)
            .size(14.0)
            .font(theme::font_bold())
            .color(wp.text_ink)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
        space::horizontal(),
        styled_tooltip(refresh_btn, refresh_tip, tooltip::Position::Left),
    ]
    .spacing(4.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    let mut col = column![header_row].spacing(10.0).width(Length::Fill);

    // B. Full-width `42px` `#FFFFFF` (`#182D46` dark) `2px`-radius `Add Task` bar
    if !room.is_readonly() {
        let add_label = match lang {
            Language::Vi => "Thêm nhiệm vụ",
            Language::Ja => "タスクを追加",
            Language::En => "Add Task",
        };
        let add_bar = button(
            row![
                icons::icon(icons::tasks(), 16.0, wp.add_bar_ink),
                text(add_label)
                    .size(13.0)
                    .font(theme::font_bold())
                    .color(wp.add_bar_ink)
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced),
                space::horizontal(),
                icons::icon(icons::plus(), 16.0, wp.add_bar_ink),
            ]
            .spacing(8.0)
            .align_y(alignment::Vertical::Center)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fixed(42.0))
        .padding([8, 12])
        .style(move |_theme: &Theme, status: button::Status| {
            let (b_color, b_width) = match status {
                button::Status::Hovered | button::Status::Pressed => {
                    (wp.add_bar_hover_border, 1.5)
                }
                _ => (wp.add_bar_border, 1.0),
            };
            button::Style {
                background: Some(Background::Color(wp.add_bar_bg)),
                text_color: wp.add_bar_ink,
                border: Border {
                    color: b_color,
                    width: b_width,
                    radius: 2.0.into(),
                },
                snap: true,
                ..button::Style::default()
            }
        })
        .on_press(UiMessage::OpenCreateTaskModal(room.room_id));

        col = col.push(add_bar);
    }

    // C. Filter Row (`Show tasks assigned to me` checkbox + compact `Đã hoàn thành` toggle)
    let cur_filter = state.room_info.task_filter;
    let is_mine_only = cur_filter == RoomTaskFilter::Mine;
    let is_done_view = cur_filter == RoomTaskFilter::Done;

    let mine_label = match lang {
        Language::Vi => "Chỉ hiện task giao cho tôi",
        Language::Ja => "自分のタスクのみ表示",
        Language::En => "Show tasks assigned to me",
    };
    let mine_checkbox = checkbox(is_mine_only)
        .label(mine_label)
        .size(15.0)
        .spacing(6.0)
        .font(theme::active_ui_font())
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
            Language::Vi => format!("Đã hoàn thành ({})", counts.done),
            Language::Ja => format!("完了 ({})", counts.done),
            Language::En => format!("Done ({})", counts.done),
        }
    };
    let done_next_filter = if is_done_view {
        RoomTaskFilter::Open
    } else {
        RoomTaskFilter::Done
    };
    let active_bg = p.accent_primary;
    let toggle_bg = if is_done_view {
        active_bg
    } else {
        wp.done_btn_bg
    };
    let toggle_hover_bg = if is_done_view {
        active_bg
    } else {
        wp.done_btn_hover_bg
    };
    let toggle_fg = if is_done_view {
        theme::contrast_text_for(active_bg)
    } else {
        wp.meta_ink
    };
    let toggle_border = if is_done_view {
        active_bg
    } else {
        wp.done_btn_border
    };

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
                radius: 2.0.into(),
            },
            snap: true,
            ..button::Style::default()
        }
    })
    .on_press(UiMessage::SetRoomTaskFilter(done_next_filter));

    let filter_controls: Element<'a, UiMessage> = if panel_w >= 275.0 {
        row![mine_checkbox, space::horizontal(), done_toggle]
            .spacing(6.0)
            .align_y(alignment::Vertical::Center)
            .width(Length::Fill)
            .into()
    } else {
        column![
            mine_checkbox,
            row![space::horizontal(), done_toggle].width(Length::Fill),
        ]
        .spacing(6.0)
        .width(Length::Fill)
        .into()
    };
    col = col.push(filter_controls);

    // D. Filter, Sort & Render Task Cards
    let mut filtered: Vec<&TaskItem> = tasks
        .iter()
        .filter(|t| task_matches_filter(t, cur_filter, my_id))
        .collect();
    sort_tasks_for_web(&mut filtered, cur_filter, my_id, now_ts);

    if state.room_info.tasks_loading && tasks.is_empty() {
        let loading_label = match lang {
            Language::Vi => "Đang tải danh sách nhiệm vụ…",
            Language::Ja => "タスクを読み込み中…",
            Language::En => "Loading tasks…",
        };
        col = col.push(
            container(
                row![
                    icons::icon_rotated(
                        icons::refresh(),
                        14.0,
                        wp.add_bar_ink,
                        state.animation_spin_radians(),
                    ),
                    text(loading_label)
                        .size(12.0)
                        .font(theme::active_ui_font())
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
                snap: true,
                ..container::Style::default()
            }),
        );
    } else if filtered.is_empty() {
        let empty_msg = match (lang, cur_filter) {
            (Language::Vi, RoomTaskFilter::Open) => "Chưa có nhiệm vụ đang mở trong nhóm này.",
            (Language::Vi, RoomTaskFilter::Mine) => "Không có nhiệm vụ nào được giao cho bạn.",
            (Language::Vi, RoomTaskFilter::AssignedByMe) => "Bạn chưa giao nhiệm vụ đang mở nào.",
            (Language::Vi, RoomTaskFilter::Done) => "Chưa có nhiệm vụ nào được hoàn thành.",
            (Language::Ja, RoomTaskFilter::Open) => "このグループに未完了のタスクはありません。",
            (Language::Ja, RoomTaskFilter::Mine) => "自分に割り当てられた未完了タスクはありません。",
            (Language::Ja, RoomTaskFilter::AssignedByMe) => "自分が依頼した未完了タスクはありません。",
            (Language::Ja, RoomTaskFilter::Done) => "完了済みのタスクはまだありません。",
            (Language::En, RoomTaskFilter::Open) => "No open tasks in this room.",
            (Language::En, RoomTaskFilter::Mine) => "No tasks assigned to you.",
            (Language::En, RoomTaskFilter::AssignedByMe) => "No open tasks created by you.",
            (Language::En, RoomTaskFilter::Done) => "No completed tasks yet.",
        };
        col = col.push(
            container(
                text(empty_msg)
                    .size(12.0)
                    .font(theme::active_ui_font())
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
                snap: true,
                ..container::Style::default()
            }),
        );
    } else {
        let visible_limit = state.room_info.tasks_visible_limit.max(20);
        let remaining = filtered.len().saturating_sub(visible_limit);

        let mut list = column![].spacing(10.0).width(Length::Fill);
        for task in filtered.into_iter().take(visible_limit) {
            list = list.push(render_task_card(
                state, p, wp, lang, room, task, my_id, now_ts, panel_w,
            ));
        }

        if remaining > 0 {
            let more_label = match lang {
                Language::Vi => format!("Xem thêm {remaining} nhiệm vụ…"),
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
                        snap: true,
                        ..button::Style::default()
                    }
                })
                .on_press(UiMessage::ShowMoreRoomTasks),
            );
        }

        col = col.push(list);
    }

    container(col).width(Length::Fill).padding([12, 12]).into()
}

#[allow(clippy::too_many_arguments)]
fn render_task_card<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    wp: WebRightPalette,
    lang: Language,
    room: &'a RoomItem,
    task: &'a TaskItem,
    my_id: u64,
    now_ts: i64,
    panel_w: f32,
) -> Element<'a, UiMessage> {
    let is_done = task.status == TaskStatus::Done;
    let is_my_task = is_task_assigned_to_me(task, my_id);
    let surface = resolve_task_card_surface(wp, is_done, is_my_task);
    let due_style = classify_task_due_style(task, now_ts);
    let room_id = task.room_id;
    let task_id = task.task_id;

    // 1. Task BBCode Body (pre-parsed `&task.parsed_nodes` — ZERO `parse_bbcode` in `view()`!)
    let body_el: Element<'a, UiMessage> = if !task.parsed_nodes.is_empty() {
        render_web_bbcode_body(state, p, wp, lang, &task.parsed_nodes, room_id, is_done)
    } else {
        text(task.body.clone())
            .size(13.0)
            .font(theme::active_ui_font())
            .line_height(1.5)
            .color(if is_done { wp.meta_ink } else { wp.text_ink })
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced)
            .into()
    };

    // 2. Internal 1px Divider
    let divider = horizontal_divider(surface.divider);

    // 3. Requester & Assignee rows (`22px` circular avatar + clickable name + `11px` org)
    let (lbl_requester, lbl_assignee, lbl_progress) = match lang {
        Language::Vi => ("Người tạo :", "Giao cho :", "Trạng thái :"),
        Language::Ja => ("依頼者 :", "担当者 :", "進捗 :"),
        Language::En => ("Requester :", "Assignee :", "Progress :"),
    };

    let requester_row = if task.assigned_by_account_id > 0 {
        let name = resolve_best_sender_name(
            state,
            task.assigned_by_account_id,
            &task.assigned_by_name,
        );
        let av_url = state.resolve_account_avatar_url(task.assigned_by_account_id);
        let org = resolve_account_org(state, room_id, task.assigned_by_account_id);
        render_task_person_row(
            state,
            wp,
            room_id,
            lbl_requester,
            task.assigned_by_account_id,
            &av_url,
            name,
            org,
            panel_w,
        )
    } else {
        row![
            text(lbl_requester)
                .size(12.0)
                .font(theme::active_ui_font())
                .color(wp.label_ink)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
            text("—")
                .size(12.0)
                .font(theme::active_ui_font())
                .color(wp.meta_ink)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6.0)
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill)
        .into()
    };

    let assignee_name =
        resolve_best_sender_name(state, task.assignee_account_id, &task.assignee_name);
    let resolved_assignee_av = state.resolve_account_avatar_url(task.assignee_account_id);
    let assignee_avatar_url = if !task.assignee_avatar_url.trim().is_empty() {
        task.assignee_avatar_url.as_str()
    } else {
        resolved_assignee_av.as_str()
    };
    let assignee_org = resolve_account_org(state, room_id, task.assignee_account_id);
    let assignee_row = render_task_person_row(
        state,
        wp,
        room_id,
        lbl_assignee,
        task.assignee_account_id,
        assignee_avatar_url,
        assignee_name,
        assignee_org,
        panel_w,
    );

    // 4. Progress row (`0/1 completed` + expandable multi-assignee list)
    let (done_cnt, total_cnt) = task_progress_counts(task);
    let progress_text = format_task_progress_counts(done_cnt, total_cnt, lang);
    let mut progress_col = column![
        row![
            text(lbl_progress)
                .size(12.0)
                .font(theme::active_ui_font())
                .color(wp.label_ink)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
            text(progress_text)
                .size(12.0)
                .font(theme::active_ui_font())
                .color(if is_done { wp.meta_ink } else { wp.text_ink })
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
            let mut members_col = column![].spacing(4.0).width(Length::Fill);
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
            let list_bg = if !is_done && is_my_task {
                if p.is_dark {
                    theme::hex(0x06292B)
                } else {
                    theme::hex(0xF3FBF9)
                }
            } else if p.is_dark {
                theme::hex(0x13202F)
            } else {
                theme::hex(0xF8FAFC)
            };
            let list_border = surface.divider;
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
                        snap: true,
                        ..container::Style::default()
                    }),
            );
        }
    }

    // 5. Bottom Footer: calendar icon + due date (+ crimson Past pill) | Done/Reopen + Jump/Edit/Delete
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
        icons::icon(icons::calendar(), 15.0, wp.label_ink),
        text(due_str)
            .size(12.0)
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
                    radius: 4.0.into(),
                },
                snap: true,
                ..container::Style::default()
            }),
        );
    }

    // Crisp live Chatwork Web `Done` / `Reopen` button (`#F8FAFC`/`#182D46`, `1px #8BA0B9`/`#36506E`, `2px` radius)
    let done_btn_label = match (lang, is_done) {
        (Language::Vi, false) => "Hoàn thành",
        (Language::Vi, true) => "Mở lại",
        (Language::Ja, false) => "完了",
        (Language::Ja, true) => "未完了に戻す",
        (Language::En, false) => "Done",
        (Language::En, true) => "Reopen",
    };

    let done_btn = button(
        text(done_btn_label)
            .size(12.0)
            .font(theme::font_semibold())
            .color(wp.text_ink)
            .wrapping(text::Wrapping::None)
            .shaping(text::Shaping::Advanced),
    )
    .padding([3, 9])
    .style(move |_theme: &Theme, status: button::Status| {
        let (bg, border_c) = match status {
            button::Status::Hovered | button::Status::Pressed => {
                (wp.done_btn_hover_bg, wp.done_btn_hover_border)
            }
            _ => (wp.done_btn_bg, wp.done_btn_border),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: wp.text_ink,
            border: Border {
                color: border_c,
                width: 1.0,
                radius: 2.0.into(),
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
        let jump_btn = button(icons::icon(icons::external_link(), 14.0, icon_ink))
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

    let can_edit = !room.is_readonly() && (my_id == 0 || task.assigned_by_account_id == my_id);
    if can_edit {
        let edit_tip = match lang {
            Language::Vi => "Sửa nhiệm vụ",
            Language::Ja => "タスクを編集",
            Language::En => "Edit task",
        };
        let edit_btn = button(icons::icon(icons::edit_pencil(), 14.0, icon_ink))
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
            Language::Vi => "Xóa nhiệm vụ",
            Language::Ja => "タスクを削除",
            Language::En => "Delete task",
        };
        let del_btn = button(icons::icon(icons::trash(), 14.0, icon_ink))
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
        background: Some(Background::Color(surface.bg)),
        text_color: Some(wp.text_ink),
        border: Border {
            color: surface.border,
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
    wp: WebRightPalette,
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
                .font(theme::active_ui_font())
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
            .font(theme::active_ui_font())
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
fn render_task_person_row<'a>(
    state: &'a NativeAppState,
    wp: WebRightPalette,
    room_id: u64,
    label: &'static str,
    account_id: u64,
    avatar_url: &str,
    display_name: String,
    organization_name: String,
    panel_w: f32,
) -> Element<'a, UiMessage> {
    let tip_text = if organization_name.trim().is_empty() {
        display_name.clone()
    } else {
        format!("{display_name} ({})", organization_name.trim())
    };

    let max_units = task_person_max_units(panel_w, label);
    let (short_name, short_org) =
        format_task_person_truncated(&display_name, &organization_name, max_units);

    let ui_font = theme::active_ui_font();
    let mut name_spans: Vec<text::Span<'a, (), Font>> =
        vec![span(short_name).size(13.0).font(ui_font).color(wp.text_ink)];
    if let Some(org_str) = short_org {
        name_spans.push(
            span(format!(" {org_str}"))
                .size(11.0)
                .font(ui_font)
                .color(wp.meta_ink),
        );
    }

    let name_clipped = container(styled_tooltip(
        container(
            rich_text(name_spans)
                .size(13.0)
                .font(ui_font)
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
        render_avatar(state, avatar_url, account_id, &display_name, 22.0),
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
            .size(12.0)
            .font(ui_font)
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
// Compact 13px Chatwork Web BBCode Renderer (shared by Description & Task cards)
// =============================================================================

#[derive(Debug, Clone)]
enum WebBodyLink {
    Url(String),
}

fn is_block_node(node: &BbNode) -> bool {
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

fn is_inline_widget_node(node: &BbNode) -> bool {
    matches!(
        node,
        BbNode::To { .. } | BbNode::ToAll | BbNode::Reply { .. } | BbNode::Picon { .. }
    )
}

fn next_node_supplies_name(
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

fn render_web_bbcode_body<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    wp: WebRightPalette,
    lang: Language,
    nodes: &[BbNode],
    room_id: u64,
    is_done: bool,
) -> Element<'a, UiMessage> {
    let mut blocks: Vec<Element<'a, UiMessage>> = Vec::new();
    let mut inline_start: Option<usize> = None;

    let flush_inline = |start_opt: &mut Option<usize>,
                        end_idx: usize,
                        out: &mut Vec<Element<'a, UiMessage>>| {
        if let Some(start_idx) = start_opt.take() {
            if start_idx < end_idx {
                if let Some(el) = render_inline_run(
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
        if !is_block_node(node) {
            if inline_start.is_none() {
                inline_start = Some(idx);
            }
            continue;
        }

        flush_inline(&mut inline_start, idx, &mut blocks);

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
                    let title_el = render_web_bbcode_body(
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
                        render_web_bbcode_body(state, p, wp, lang, body, room_id, is_done);
                    info_col = info_col.push(
                        container(body_el)
                            .width(Length::Fill)
                            .padding([8, 10]),
                    );
                }
                blocks.push(
                    container(info_col)
                        .width(Length::Fill)
                        .style(move |_theme: &Theme| container::Style {
                            background: Some(Background::Color(wp.info_bg)),
                            text_color: Some(wp.text_ink),
                            border: Border {
                                color: wp.info_border,
                                width: 1.0,
                                radius: 4.0.into(),
                            },
                            snap: true,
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
                                    .font(theme::active_ui_font())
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
                                    .font(theme::active_ui_font())
                                    .color(wp.meta_ink)
                                    .wrapping(text::Wrapping::None),
                            );
                        }
                    }

                    quote_col = quote_col.push(hdr.wrap().vertical_spacing(2.0));
                }

                let inner_el =
                    render_web_bbcode_body(state, p, wp, lang, body, room_id, is_done);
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
                        background: Some(Background::Color(wp.quote_rule)),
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
                    render_web_bbcode_body(state, p, wp, lang, body, room_id, is_done);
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
                        background: Some(Background::Color(wp.quote_rule)),
                        ..container::Style::default()
                    });
                blocks.push(stack![padded_body, left_rule].into());
            }
            BbNode::Hr => {
                blocks.push(
                    container(horizontal_divider(wp.divider))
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
                blocks.push(render_compact_file_chip(wp, room_id, *file_id, label, false));
            }
            BbNode::Preview { file_id, .. } => {
                let label = state
                    .files_for_room(room_id)
                    .iter()
                    .find(|f| f.file_id == *file_id)
                    .map(|f| f.filename.clone())
                    .unwrap_or_else(|| format!("image_{file_id}"));
                blocks.push(render_compact_file_chip(wp, room_id, *file_id, label, true));
            }
            _ => {}
        }
    }

    flush_inline(&mut inline_start, nodes.len(), &mut blocks);

    if blocks.is_empty() {
        space().height(Length::Fixed(0.0)).into()
    } else if blocks.len() == 1 {
        blocks.pop().unwrap()
    } else {
        column(blocks).spacing(6.0).width(Length::Fill).into()
    }
}

fn render_inline_run<'a>(
    state: &'a NativeAppState,
    wp: WebRightPalette,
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

    if !trimmed.iter().any(is_inline_widget_node) {
        let spans = build_rich_spans(state, wp, lang, trimmed, is_done);
        if spans.is_empty() {
            return None;
        }
        return Some(make_rich_text(spans, wp, is_done));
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
                let spans = build_rich_spans(state, wp, lang, &trimmed[s_i..e_i], is_done);
                if !spans.is_empty() {
                    out.push(make_rich_text(spans, wp, is_done));
                }
            }
        }
    };

    let mut line_start = 0;
    for idx in 0..=trimmed.len() {
        let is_break = idx == trimmed.len() || matches!(trimmed[idx], BbNode::LineBreak);
        if is_break {
            let line_slice = &trimmed[line_start..idx];
            if line_slice.iter().any(is_inline_widget_node) {
                flush_plain(&mut plain_start, plain_end, &mut out_blocks);
                out_blocks.push(render_inline_line_with_widgets(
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

fn render_inline_line_with_widgets<'a>(
    state: &'a NativeAppState,
    wp: WebRightPalette,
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
        let spans = build_rich_spans(state, wp, lang, effective_seg, is_done);
        if !spans.is_empty() {
            items.push(make_rich_text(spans, wp, is_done));
        }
    };

    for (idx, node) in line_nodes.iter().enumerate() {
        if !is_inline_widget_node(node) {
            continue;
        }
        if idx > seg_start {
            push_text_seg(&line_nodes[seg_start..idx], seg_start > 0, true, &mut items);
        }

        match node {
            BbNode::ToAll => {
                items.push(
                    container(
                        text("TO ALL")
                            .size(11.0)
                            .font(theme::font_bold())
                            .color(wp.mint_fg),
                    )
                    .padding([1, 5])
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(wp.mint_bg)),
                        text_color: Some(wp.mint_fg),
                        border: Border {
                            color: Color::TRANSPARENT,
                            width: 0.0,
                            radius: 2.0.into(),
                        },
                        snap: true,
                        ..container::Style::default()
                    })
                    .into(),
                );
            }
            BbNode::To { account_id } => {
                let name = state.resolve_account_name(*account_id);
                let av_url = state.resolve_account_avatar_url(*account_id);
                let show_name =
                    !next_node_supplies_name(line_nodes.get(idx + 1), *account_id, &name);

                let to_pill = container(
                    text("TO")
                        .size(11.0)
                        .font(theme::font_bold())
                        .color(wp.mint_fg),
                )
                .padding([1, 5])
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(wp.mint_bg)),
                    text_color: Some(wp.mint_fg),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: 2.0.into(),
                    },
                    snap: true,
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
                            .font(theme::active_ui_font())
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
                    !next_node_supplies_name(line_nodes.get(idx + 1), *account_id, &name);

                let left_half = container(
                    text("↩ RE")
                        .size(11.0)
                        .font(theme::font_bold())
                        .color(wp.mint_fg)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([1, 5])
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(wp.mint_bg)),
                    text_color: Some(wp.mint_fg),
                    border: Border {
                        color: wp.mint_bg,
                        width: 1.0,
                        radius: border::left(2.0),
                    },
                    snap: true,
                    ..container::Style::default()
                });

                let right_half = container(
                    text("Replied to")
                        .size(11.0)
                        .font(theme::active_ui_font())
                        .color(wp.text_ink)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([1, 5])
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(wp.rp_right_bg)),
                    text_color: Some(wp.text_ink),
                    border: Border {
                        color: wp.rp_right_border,
                        width: 1.0,
                        radius: border::right(2.0),
                    },
                    snap: true,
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
                            .font(theme::active_ui_font())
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

fn build_rich_spans<'a>(
    state: &'a NativeAppState,
    wp: WebRightPalette,
    lang: Language,
    nodes: &[BbNode],
    is_done: bool,
) -> Vec<text::Span<'a, WebBodyLink, Font>> {
    let text_color = if is_done { wp.meta_ink } else { wp.text_ink };
    let link_color = if is_done { wp.meta_ink } else { wp.link_ink };
    let ui_font = theme::active_ui_font();
    let mut spans: Vec<text::Span<'a, WebBodyLink, Font>> = Vec::with_capacity(nodes.len());

    for node in nodes {
        match node {
            BbNode::Text(t) => {
                if !t.is_empty() {
                    spans.push(span(t.clone()).font(ui_font).color(text_color));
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
                        .font(ui_font)
                        .color(link_color)
                        .link(WebBodyLink::Url(url.clone())),
                );
            }
            BbNode::Pname { account_id } => {
                let name = state.resolve_account_name(*account_id);
                spans.push(span(name).font(theme::font_bold()).color(text_color));
            }
            BbNode::Emoticon { emoji, .. } => {
                spans.push(span((*emoji).to_string()).size(14.0));
            }
            BbNode::SystemText { key } => {
                spans.push(
                    span(lookup_dtext(key, lang.code()))
                        .font(ui_font)
                        .color(wp.meta_ink),
                );
            }
            BbNode::Deleted => {
                spans.push(
                    span(strings(lang).deleted_message.to_string())
                        .font(ui_font)
                        .color(wp.meta_ink),
                );
            }
            _ => {}
        }
    }

    spans
}

fn make_rich_text<'a>(
    spans: Vec<text::Span<'a, WebBodyLink, Font>>,
    wp: WebRightPalette,
    is_done: bool,
) -> Element<'a, UiMessage> {
    let text_color = if is_done { wp.meta_ink } else { wp.text_ink };
    rich_text(spans)
        .size(13.0)
        .font(theme::active_ui_font())
        .line_height(1.5)
        .color(text_color)
        .wrapping(text::Wrapping::WordOrGlyph)
        .on_link_click(|link| match link {
            WebBodyLink::Url(url) => UiMessage::OpenExternalUrl(url),
        })
        .into()
}

fn render_compact_file_chip<'a>(
    wp: WebRightPalette,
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
        icons::icon(icon_h, 12.0, wp.link_ink),
        container(
            text(label)
                .size(12.0)
                .font(theme::font_semibold())
                .color(wp.link_ink)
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
            room_name: "Source Code Review".to_string(),
            assigned_by_account_id: assigner,
            assigned_by_name: format!("Requester {assigner}"),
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
    fn web_classic_right_panel_maruni_palette_task_surfaces_and_wcag_aa_match_live_chatwork() {
        use crate::domain::themes::contrast_ratio;

        // 1. Light Maruni tokens (1:1 chatwork_web_ref_main.png)
        let light = web_right_palette(false);
        assert_eq!(light.column_bg, theme::hex(0xEBEFF4));
        assert_eq!(light.ai_band_bg, theme::hex(0xDFE4FA));
        assert_eq!(light.ai_btn_bg, theme::hex(0xFFFFFF));
        assert_eq!(light.ai_btn_border, theme::hex(0xC5CFE8));
        assert_eq!(light.ai_btn_ink, theme::hex(0x2A477F));
        assert_eq!(light.add_bar_bg, theme::hex(0xFFFFFF));
        assert_eq!(light.add_bar_ink, theme::hex(0x2A477F));
        assert_eq!(light.done_btn_bg, theme::hex(0xF8FAFC));
        assert_eq!(light.done_btn_border, theme::hex(0x8BA0B9));
        assert_eq!(light.crimson, theme::hex(0xC42760));

        let open_l = resolve_task_card_surface(light, false, false);
        assert_eq!(open_l.bg, theme::hex(0xFFFFFF));
        assert_eq!(open_l.border, theme::hex(0xD2DBE5));

        let mine_l = resolve_task_card_surface(light, false, true);
        assert_eq!(mine_l.bg, theme::hex(0xE4F6F3));
        assert_eq!(mine_l.border, theme::hex(0x57CAB3));

        let done_l = resolve_task_card_surface(light, true, true);
        assert_eq!(done_l.bg, theme::hex(0xEBEFF4));
        assert_eq!(done_l.border, theme::hex(0xD2DBE5));

        // 2. Dark Maruni tokens
        let dark = web_right_palette(true);
        assert_eq!(dark.column_bg, theme::hex(0x0D1723));
        assert_eq!(dark.ai_band_bg, theme::hex(0x1B2444));
        assert_eq!(dark.ai_btn_bg, theme::hex(0x182D46));
        assert_eq!(dark.ai_btn_border, theme::hex(0x36506E));
        assert_eq!(dark.ai_btn_ink, theme::hex(0xDCE0E5));
        assert_eq!(dark.add_bar_bg, theme::hex(0x182D46));
        assert_eq!(dark.add_bar_ink, theme::hex(0x78A7FF));
        assert_eq!(dark.done_btn_bg, theme::hex(0x182D46));
        assert_eq!(dark.done_btn_border, theme::hex(0x36506E));

        let open_d = resolve_task_card_surface(dark, false, false);
        assert_eq!(open_d.bg, theme::hex(0x182D46));
        assert_eq!(open_d.border, theme::hex(0x203650));

        let mine_d = resolve_task_card_surface(dark, false, true);
        assert_eq!(mine_d.bg, theme::hex(0x013738));
        assert_eq!(mine_d.border, theme::hex(0x00856A));

        let done_d = resolve_task_card_surface(dark, true, true);
        assert_eq!(done_d.bg, theme::hex(0x111F30));
        assert_eq!(done_d.border, theme::hex(0x203650));

        // 3. WCAG AA (>= 4.5:1) contrast checks across Light & Dark pairs
        let pairs: &[(&str, Color, Color)] = &[
            ("light text on column_bg", light.text_ink, light.column_bg),
            ("light link on column_bg", light.link_ink, light.column_bg),
            ("light meta on column_bg", light.meta_ink, light.column_bg),
            ("light ai header on ai_band_bg", light.text_ink, light.ai_band_bg),
            ("light ai action on ai_band_bg", light.ai_header_action_ink, light.ai_band_bg),
            ("light ai btn ink on ai_btn_bg", light.ai_btn_ink, light.ai_btn_bg),
            ("light add bar ink on add_bar_bg", light.add_bar_ink, light.add_bar_bg),
            ("light label on card_bg", light.label_ink, open_l.bg),
            ("light label on my_task_bg", light.label_ink, mine_l.bg),
            ("light text on my_task_bg", light.text_ink, mine_l.bg),
            ("light crimson on my_task_bg", light.crimson, mine_l.bg),
            ("light meta on done_task_bg", light.meta_ink, done_l.bg),
            ("light done_btn text on done_btn_bg", light.text_ink, light.done_btn_bg),
            ("light past pill text on past_pill_bg", theme::contrast_text_for(light.past_pill_bg), light.past_pill_bg),
            ("dark text on column_bg", dark.text_ink, dark.column_bg),
            ("dark link on column_bg", dark.link_ink, dark.column_bg),
            ("dark meta on column_bg", dark.meta_ink, dark.column_bg),
            ("dark ai header on ai_band_bg", dark.text_ink, dark.ai_band_bg),
            ("dark ai action on ai_band_bg", dark.ai_header_action_ink, dark.ai_band_bg),
            ("dark ai btn ink on ai_btn_bg", dark.ai_btn_ink, dark.ai_btn_bg),
            ("dark add bar ink on add_bar_bg", dark.add_bar_ink, dark.add_bar_bg),
            ("dark label on card_bg", dark.label_ink, open_d.bg),
            ("dark label on my_task_bg", dark.label_ink, mine_d.bg),
            ("dark text on my_task_bg", dark.text_ink, mine_d.bg),
            ("dark crimson on my_task_bg", dark.crimson, mine_d.bg),
            ("dark meta on done_task_bg", dark.meta_ink, done_d.bg),
            ("dark done_btn text on done_btn_bg", dark.text_ink, dark.done_btn_bg),
            ("dark past pill text on past_pill_bg", theme::contrast_text_for(dark.past_pill_bg), dark.past_pill_bg),
        ];
        for &(label, fg, bg) in pairs {
            let ratio = contrast_ratio(theme::color_to_rgba(fg), theme::color_to_rgba(bg));
            assert!(
                ratio >= 4.5,
                "web_classic::right_panel '{label}' failed WCAG AA ({ratio:.2} < 4.5)"
            );
        }
    }

    #[test]
    fn web_classic_right_panel_sorts_my_tasks_first_and_detects_overdue_and_multi_assignee() {
        let now_ts = 1_700_000_000;
        let my_id = 42;
        let tasks = vec![
            sample_task(10, 99, 1, TaskStatus::Open, Some(now_ts - 86_400)),
            sample_task(11, my_id, 1, TaskStatus::Open, Some(now_ts + 86_400)),
            sample_task(12, my_id, 1, TaskStatus::Open, Some(now_ts - 3600)),
            sample_task(13, my_id, 1, TaskStatus::Done, Some(now_ts - 7200)),
        ];

        let counts = compute_task_counts(&tasks);
        assert_eq!(counts.open, 3);
        assert_eq!(counts.done, 1);

        let mut open_refs: Vec<&TaskItem> = tasks
            .iter()
            .filter(|t| task_matches_filter(t, RoomTaskFilter::Open, my_id))
            .collect();
        sort_tasks_for_web(&mut open_refs, RoomTaskFilter::Open, my_id, now_ts);
        let ids: Vec<u64> = open_refs.iter().map(|t| t.task_id).collect();
        assert_eq!(ids, vec![12, 11, 10]);

        assert_eq!(classify_task_due_style(&tasks[2], now_ts), TaskDueStyle::Overdue);
        assert_eq!(classify_task_due_style(&tasks[3], now_ts), TaskDueStyle::Done);

        let mut grouped = sample_task(50, 99, 1, TaskStatus::Open, None);
        grouped.group_assignments = vec![
            TaskGroupMember {
                task_id: 50,
                account_id: 99,
                name: "Other".to_string(),
                avatar_url: String::new(),
                status: TaskStatus::Done,
            },
            TaskGroupMember {
                task_id: 51,
                account_id: my_id,
                name: "Me".to_string(),
                avatar_url: String::new(),
                status: TaskStatus::Open,
            },
        ];
        assert!(is_task_assigned_to_me(&grouped, my_id));
        assert_eq!(task_progress_counts(&grouped), (1, 2));
        assert_eq!(format_task_progress_counts(1, 2, Language::En), "1/2 completed");
    }
}
