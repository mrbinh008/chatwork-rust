//! 100% Original Chatwork Web (`www.chatwork.com` Maruni UI) Message Composer.
//!
//! Separated cleanly inside `src/ui/web_classic/` so the dedicated Web Classic workspace
//! mirrors live Chatwork Web's 3-part bottom composer tray (`[|<] | [Toolbar + Textarea] | [>|]`)
//! while reusing 100% of composer logic (animated emoji picker, TO picker, attachments,
//! `@` mention autocomplete, Send-on-Enter, Edit/Scheduled banners, THK quick tools, Expand).

use iced::alignment;
use iced::border::Border;
use iced::widget::{button, checkbox, column, container, row, rule, space, text, text_editor, tooltip};
use iced::{Background, Color, Element, Length, Padding, Shadow, Theme};

use crate::config::ToolbarButtonKind;
use crate::domain::i18n::{strings, Language};
use crate::domain::shortcuts::{ShortcutAction, ShortcutMap};
use crate::ui::composer::{
    composer_editor_height_spec, format_tool_tooltip, handle_composer_key_binding,
    render_attachments_strip, render_edit_banner, render_emoji_picker, render_expanded_header_bar,
    render_scheduled_banner, render_to_picker, web_ui_composer_top_rule,
};
use crate::ui::icons;
use crate::ui::message_card::{resolved_lang, styled_tooltip};
use crate::ui::state::{NativeAppState, RoomItem, UiMessage};
use crate::ui::theme::{self, ChatworkPalette};

/// Render the 100% Chatwork Web Maruni 3-part composer (`[|<] | [Main Composer] | [>|]`).
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let Some(room) = state.active_room() else {
        return space().width(Length::Fill).height(Length::Fixed(0.0)).into();
    };

    if room.is_readonly() {
        return space().width(Length::Fill).height(Length::Fixed(0.0)).into();
    }

    let p = theme::palette(state.is_dark());
    let is_dark = p.is_dark;
    let lang = resolved_lang(state);

    let expanded = state.composer.expanded;
    let is_short_window = state.window_size.height < 720.0;
    let draft_text = state.composer.content.text();
    let char_count = draft_text.chars().count();
    let line_count = if draft_text.is_empty() {
        0
    } else {
        state.composer.content.line_count().max(1)
    };

    let empty_slot = || -> Element<'a, UiMessage> {
        container(space().height(Length::Fixed(0.0)))
            .width(Length::Fill)
            .height(Length::Fixed(0.0))
            .into()
    };

    let mention_open = state.composer.mention_query.is_some();
    let has_mention_candidates = !state.composer.mention_candidates.is_empty();

    // Fixed-index stack slots preserve `text_editor`'s widget tree position so focus
    // NEVER resets when popovers, banners, or attachments open/close!
    let emoji_slot: Element<'a, UiMessage> = if state.composer.show_emoji_picker {
        container(render_emoji_picker(state, &p, lang))
            .width(Length::Fill)
            .padding(Padding {
                top: 6.0,
                right: 0.0,
                bottom: 4.0,
                left: 0.0,
            })
            .into()
    } else {
        empty_slot()
    };

    let to_picker_slot: Element<'a, UiMessage> = if state.composer.show_to_picker {
        container(render_to_picker(state, &p, lang, room, &draft_text))
            .width(Length::Fill)
            .padding(Padding {
                top: 6.0,
                right: 0.0,
                bottom: 4.0,
                left: 0.0,
            })
            .into()
    } else {
        empty_slot()
    };

    let expanded_header_slot: Element<'a, UiMessage> = if expanded {
        container(render_expanded_header_bar(&p, lang, line_count, char_count))
            .width(Length::Fill)
            .padding(Padding {
                top: 6.0,
                right: 0.0,
                bottom: 4.0,
                left: 0.0,
            })
            .into()
    } else {
        empty_slot()
    };

    let pending_scheduled = state.pending_scheduled_count_for_room(room.room_id);
    let scheduled_banner_slot: Element<'a, UiMessage> = if pending_scheduled > 0 {
        container(render_scheduled_banner(&p, lang, pending_scheduled))
            .width(Length::Fill)
            .padding(Padding {
                top: 6.0,
                right: 0.0,
                bottom: 2.0,
                left: 0.0,
            })
            .into()
    } else {
        empty_slot()
    };

    let edit_banner_slot: Element<'a, UiMessage> = if state.composer.editing_message.is_some() {
        container(render_edit_banner(&p, lang))
            .width(Length::Fill)
            .padding(Padding {
                top: 6.0,
                right: 0.0,
                bottom: 2.0,
                left: 0.0,
            })
            .into()
    } else {
        empty_slot()
    };

    let attachments_slot: Element<'a, UiMessage> = if !state.composer.pending_attachments.is_empty()
    {
        container(render_attachments_strip(state, &p))
            .width(Length::Fill)
            .padding(Padding {
                top: 6.0,
                right: 0.0,
                bottom: 2.0,
                left: 0.0,
            })
            .into()
    } else {
        empty_slot()
    };

    let toolbar_slot: Element<'a, UiMessage> =
        render_web_toolbar(state, &p, lang, room, &draft_text);

    // Multiline `text_editor` permanently fixed at child index 7 of `center_col`
    let send_on_enter = state.config.send_on_enter;
    let ime_composing = state.ime_composing;
    let is_editing = state.composer.editing_message.is_some();
    let mention_idx = state.composer.mention_selected_index;
    let height_spec = composer_editor_height_spec(
        expanded,
        is_short_window,
        state.composer.editor_height,
    );

    let editor = text_editor(&state.composer.content)
        .id(state.composer.editor_id.clone())
        .placeholder(web_composer_placeholder(lang, send_on_enter))
        .on_action(UiMessage::ComposerAction)
        .height(height_spec.height)
        .min_height(height_spec.min_height)
        .max_height(height_spec.max_height)
        .padding(height_spec.padding)
        .font(theme::active_ui_font())
        .size(14.0)
        .wrapping(text::Wrapping::WordOrGlyph)
        .style(web_classic_editor_style)
        .key_binding(move |key_press| {
            handle_composer_key_binding(
                key_press,
                ime_composing,
                send_on_enter,
                mention_open,
                has_mention_candidates,
                mention_idx,
                is_editing,
                expanded,
            )
        });

    #[cfg(target_os = "macos")]
    let editor = crate::ui::macos_input::editor(
        editor,
        &state.composer.content,
        crate::ui::macos_input::Editor::Composer(room.room_id),
    );

    let editor_slot: Element<'a, UiMessage> = if expanded {
        container(editor)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        container(editor)
            .width(Length::Fill)
            .max_height(height_spec.outer_max_height)
            .into()
    };

    let center_col = column![
        emoji_slot,
        to_picker_slot,
        expanded_header_slot,
        scheduled_banner_slot,
        edit_banner_slot,
        attachments_slot,
        toolbar_slot,
        editor_slot,
    ]
    .spacing(0.0)
    .width(Length::Fill)
    .height(if expanded {
        Length::Fill
    } else {
        Length::Shrink
    });

    let center_panel = container(center_col)
        .width(Length::Fill)
        .height(if expanded {
            Length::Fill
        } else {
            Length::Shrink
        })
        .padding(Padding {
            top: 0.0,
            right: 6.0,
            bottom: height_spec.bottom_pad,
            left: 6.0,
        });

    let left_strip = render_collapse_strip(
        is_dark,
        lang,
        CollapseSide::Sidebar,
        state.web_sidebar_collapsed,
        UiMessage::WebToggleSidebarCollapsed,
    );
    let right_strip = render_collapse_strip(
        is_dark,
        lang,
        CollapseSide::RightPanel,
        !state.config.show_right_panel,
        UiMessage::ToggleRightPanel,
    );

    let tray_row = row![left_strip, center_panel, right_strip]
        .spacing(0.0)
        .align_y(alignment::Vertical::Top)
        .width(Length::Fill)
        .height(if expanded {
            Length::Fill
        } else {
            Length::Shrink
        });

    let tray_bg = web_composer_tray_bg(is_dark);
    container(
        column![
            rule::horizontal(1).style(web_ui_composer_top_rule),
            tray_row,
        ]
        .spacing(0.0)
        .width(Length::Fill)
        .height(if expanded {
            Length::Fill
        } else {
            Length::Shrink
        }),
    )
    .width(Length::Fill)
    .height(if expanded {
        Length::Fill
    } else {
        Length::Shrink
    })
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(tray_bg)),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
        ..container::Style::default()
    })
    .into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CollapseSide {
    Sidebar,
    RightPanel,
}

/// Crisp `24px` left/right panel collapse strip matching live Chatwork Web's `|<` and `>|` controls.
fn render_collapse_strip<'a>(
    is_dark: bool,
    lang: Language,
    side: CollapseSide,
    is_collapsed: bool,
    on_press: UiMessage,
) -> Element<'a, UiMessage> {
    let icon_color = web_maruni_icon_color(is_dark);
    let points_left = strip_points_left(side, is_collapsed);

    let bar_el = container(space().width(Length::Fixed(1.5)).height(Length::Fixed(12.0)))
        .width(Length::Fixed(1.5))
        .height(Length::Fixed(12.0))
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(icon_color)),
            ..container::Style::default()
        });

    let chevron_el = icons::icon(
        if points_left {
            icons::chevron_left()
        } else {
            icons::chevron_right()
        },
        13.0,
        icon_color,
    );

    let glyph: Element<'a, UiMessage> = if points_left {
        row![bar_el, chevron_el]
            .spacing(0.0)
            .align_y(alignment::Vertical::Center)
            .into()
    } else {
        row![chevron_el, bar_el]
            .spacing(0.0)
            .align_y(alignment::Vertical::Center)
            .into()
    };

    let tip = match (side, is_collapsed, lang) {
        (CollapseSide::Sidebar, false, Language::Vi) => "Thu gọn danh sách chat",
        (CollapseSide::Sidebar, true, Language::Vi) => "Mở rộng danh sách chat",
        (CollapseSide::Sidebar, false, Language::Ja) => "チャット一覧を折りたたむ",
        (CollapseSide::Sidebar, true, Language::Ja) => "チャット一覧を展開",
        (CollapseSide::Sidebar, false, Language::En) => "Collapse chat list",
        (CollapseSide::Sidebar, true, Language::En) => "Expand chat list",
        (CollapseSide::RightPanel, false, Language::Vi) => "Thu gọn bảng thông tin",
        (CollapseSide::RightPanel, true, Language::Vi) => "Mở rộng bảng thông tin",
        (CollapseSide::RightPanel, false, Language::Ja) => "右パネルを折りたたむ",
        (CollapseSide::RightPanel, true, Language::Ja) => "右パネルを展開",
        (CollapseSide::RightPanel, false, Language::En) => "Collapse right panel",
        (CollapseSide::RightPanel, true, Language::En) => "Expand right panel",
    };

    let btn = button(
        container(glyph)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(24.0))
    .height(Length::Fixed(32.0))
    .padding(0)
    .style(web_classic_tool_button(false))
    .on_press(on_press);

    container(styled_tooltip(btn, tip, tooltip::Position::Top))
        .width(Length::Fixed(24.0))
        .padding(Padding {
            top: 6.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        })
        .center_x(Length::Fixed(24.0))
        .into()
}

/// `44px` authentic Chatwork Web toolbar above the textarea (`Emoji`, `TO`, `Attach`, `Paste`,
/// `Live`, configured THK tools, `Schedule`, `Expand`, `Press Enter to send`, solid `#1A51B7` `Send`).
fn render_web_toolbar<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    room: &'a RoomItem,
    draft_text: &str,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let is_dark = p.is_dark;
    let icon_color = web_maruni_icon_color(is_dark);
    let active_icon_color = if is_dark {
        theme::hex(0x78A7FF)
    } else {
        theme::hex(0x1A51B7)
    };
    let vis = state.config.effective_toolbar(Some(room.room_id));
    let shortcuts = ShortcutMap::from_legacy_map(&state.config.custom_shortcuts);
    let has_override = state.config.has_room_toolbar_override(room.room_id);
    let expanded = state.composer.expanded;
    let is_editing = state.composer.editing_message.is_some();
    let center_w = state.effective_center_width();
    let is_narrow = center_w < 560.0;

    let mut left_items: Vec<Element<'a, UiMessage>> = Vec::with_capacity(18);

    // 1. Official Chatwork Web native compose icons (32x32 buttons, 16px icons, #2A477F / #86A9BB)
    let emoji_btn = button(
        container(icons::icon(
            icons::smile(),
            16.0,
            if state.composer.show_emoji_picker {
                active_icon_color
            } else {
                icon_color
            },
        ))
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(Length::Fixed(32.0))
    .height(Length::Fixed(32.0))
    .padding(0)
    .style(web_classic_tool_button(state.composer.show_emoji_picker))
    .on_press(UiMessage::ToggleEmojiPicker);
    left_items.push(styled_tooltip(
        emoji_btn,
        s.emoji_picker,
        tooltip::Position::Top,
    ));

    let to_btn = button(
        container(
            text("TO")
                .size(12.0)
                .font(theme::font_bold())
                .color(if state.composer.show_to_picker {
                    active_icon_color
                } else {
                    icon_color
                }),
        )
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(Length::Fixed(32.0))
    .height(Length::Fixed(32.0))
    .padding(0)
    .style(web_classic_tool_button(state.composer.show_to_picker))
    .on_press(UiMessage::ToggleToPicker);
    left_items.push(styled_tooltip(to_btn, "TO", tooltip::Position::Top));

    let attach_btn = button(
        container(icons::icon(icons::attach(), 16.0, icon_color))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(32.0))
    .height(Length::Fixed(32.0))
    .padding(0)
    .style(web_classic_tool_button(false))
    .on_press(UiMessage::PickFilesToAttach);
    left_items.push(styled_tooltip(
        attach_btn,
        s.attach_file,
        tooltip::Position::Top,
    ));

    let paste_img_label = match lang {
        Language::Vi => "Dán ảnh từ clipboard",
        Language::Ja => "クリップボードの画像を貼り付け",
        Language::En => "Paste image from clipboard",
    };
    let paste_btn = button(
        container(icons::icon(icons::image_file(), 16.0, icon_color))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(32.0))
    .height(Length::Fixed(32.0))
    .padding(0)
    .style(web_classic_tool_button(false))
    .on_press(UiMessage::PasteClipboardImage);
    left_items.push(styled_tooltip(
        paste_btn,
        paste_img_label,
        tooltip::Position::Top,
    ));

    let live_btn = button(
        container(icons::icon(icons::video(), 16.0, icon_color))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(32.0))
    .height(Length::Fixed(32.0))
    .padding(0)
    .style(web_classic_tool_button(false))
    .on_press(UiMessage::OpenChatworkLive(room.room_id));
    left_items.push(styled_tooltip(
        live_btn,
        s.chatwork_live,
        tooltip::Position::Top,
    ));

    // 2. Configured THK formatting & productivity tools behind a subtle hairline
    let thk_spec: &[(ToolbarButtonKind, ShortcutAction, iced::widget::svg::Handle, bool)] = &[
        (
            ToolbarButtonKind::Info,
            ShortcutAction::Info,
            icons::info_box(),
            false,
        ),
        (
            ToolbarButtonKind::Title,
            ShortcutAction::InfoTitle,
            icons::title_tag(),
            false,
        ),
        (
            ToolbarButtonKind::Code,
            ShortcutAction::Code,
            icons::code(),
            false,
        ),
        (
            ToolbarButtonKind::Hr,
            ShortcutAction::Hr,
            icons::hr_line(),
            false,
        ),
        (
            ToolbarButtonKind::Preview,
            ShortcutAction::Preview,
            icons::preview(),
            false,
        ),
        (
            ToolbarButtonKind::Pr,
            ShortcutAction::PullRequest,
            icons::pull_request(),
            false,
        ),
        (
            ToolbarButtonKind::QuickLeave,
            ShortcutAction::Leave,
            icons::leave(),
            false,
        ),
        (
            ToolbarButtonKind::Files,
            ShortcutAction::Files,
            icons::files(),
            false,
        ),
        (
            ToolbarButtonKind::Translate,
            ShortcutAction::TranslatePage,
            icons::translate(),
            state.full_page_translate.active,
        ),
    ];

    let mut thk_items: Vec<Element<'a, UiMessage>> = Vec::new();
    for &(kind, action, ref handle, is_active) in thk_spec {
        if !vis.is_visible(kind) {
            continue;
        }
        if kind == ToolbarButtonKind::QuickLeave && !room.is_attendance_room() && !has_override {
            continue;
        }
        let tip = format_tool_tooltip(state, &shortcuts, kind, action, lang);
        let btn = button(
            container(icons::icon(
                handle.clone(),
                16.0,
                if is_active {
                    active_icon_color
                } else {
                    icon_color
                },
            ))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .width(Length::Fixed(30.0))
        .height(Length::Fixed(32.0))
        .padding(0)
        .style(web_classic_tool_button(is_active))
        .on_press(UiMessage::ApplyToolbarTool(kind));
        thk_items.push(styled_tooltip(btn, tip, tooltip::Position::Top));
    }

    if state.config.ai.enabled {
        let ai_tip = match lang {
            Language::Vi => "AI soạn / cải thiện tin nhắn",
            Language::Ja => "AIでメッセージを作成・改善",
            Language::En => "AI draft / improve message",
        };
        let ai_tint = if is_dark {
            theme::hex(0xC4B5FD)
        } else {
            theme::hex(0x5B4BE8)
        };
        let mut ai_btn = button(
            container(icons::icon(icons::sparkles(), 16.0, ai_tint))
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .width(Length::Fixed(30.0))
        .height(Length::Fixed(32.0))
        .padding(0)
        .style(web_classic_tool_button(state.ai.loading));
        if !state.ai.loading {
            ai_btn = ai_btn.on_press(UiMessage::AiImproveComposerDraft);
        }
        thk_items.push(styled_tooltip(ai_btn, ai_tip, tooltip::Position::Top));
    }

    // Schedule Send & Expand buttons
    let can_schedule = !state.composer.sending && !is_editing && !draft_text.trim().is_empty();
    let schedule_tip = match lang {
        Language::Vi => "Hẹn giờ gửi tin nhắn",
        Language::Ja => "送信予約",
        Language::En => "Schedule send",
    };
    let mut schedule_btn = button(
        container(icons::icon(
            icons::clock(),
            16.0,
            if can_schedule {
                icon_color
            } else {
                p.text_muted
            },
        ))
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(Length::Fixed(30.0))
    .height(Length::Fixed(32.0))
    .padding(0)
    .style(web_classic_tool_button(false));
    if can_schedule {
        schedule_btn = schedule_btn.on_press(UiMessage::OpenScheduleMessageModal);
    }
    thk_items.push(styled_tooltip(
        schedule_btn,
        schedule_tip,
        tooltip::Position::Top,
    ));

    let expand_tip = match (expanded, lang) {
        (true, Language::Vi) => "Thu gọn khung soạn thảo",
        (false, Language::Vi) => "Mở rộng khung soạn thảo",
        (true, Language::Ja) => "入力欄を縮小",
        (false, Language::Ja) => "入力欄を拡大",
        (true, Language::En) => "Collapse composer",
        (false, Language::En) => "Expand composer",
    };
    let expand_btn = button(
        container(icons::icon(
            if expanded {
                icons::collapse()
            } else {
                icons::expand()
            },
            15.0,
            if expanded {
                active_icon_color
            } else {
                icon_color
            },
        ))
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(Length::Fixed(30.0))
    .height(Length::Fixed(32.0))
    .padding(0)
    .style(web_classic_tool_button(expanded))
    .on_press(UiMessage::ToggleComposerExpanded);
    thk_items.push(styled_tooltip(
        expand_btn,
        expand_tip,
        tooltip::Position::Top,
    ));

    if !thk_items.is_empty() {
        let sep_color = if is_dark {
            theme::hex(0x284160)
        } else {
            theme::hex(0xD2DBE5)
        };
        let sep_line = container(space().width(Length::Fixed(1.0)).height(Length::Fixed(18.0)))
            .width(Length::Fixed(1.0))
            .height(Length::Fixed(18.0))
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(sep_color)),
                ..container::Style::default()
            });
        left_items.push(container(sep_line).padding([0, 4]).into());
        left_items.extend(thk_items);
    }

    let left_wrap = container(
        row(left_items)
            .spacing(2.0)
            .align_y(alignment::Vertical::Center)
            .wrap()
            .vertical_spacing(3.0),
    )
    .width(Length::Fill);

    // 3. Right side: `Press Enter to send` checkbox + `#1A51B7` `Send` button (`32px` tall, `2px` radius)
    let cb_label = if is_narrow {
        "Enter"
    } else {
        match lang {
            Language::Vi => "Nhấn Enter để gửi",
            Language::Ja => "Enterで送信",
            Language::En => "Press Enter to send",
        }
    };
    let send_on_enter_cb = checkbox(state.config.send_on_enter)
        .label(cb_label)
        .size(14.0)
        .font(theme::active_ui_font())
        .text_size(12.0)
        .text_shaping(text::Shaping::Advanced)
        .spacing(6.0)
        .on_toggle(UiMessage::ToggleSendOnEnter)
        .style(web_classic_checkbox_style);

    let has_content =
        !draft_text.trim().is_empty() || !state.composer.pending_attachments.is_empty();
    let can_send = !state.composer.sending && has_content;
    let send_label = if state.composer.sending {
        s.loading
    } else if is_editing {
        s.save_edit
    } else {
        s.send_message
    };

    let mut send_btn = button(
        container(
            text(send_label)
                .size(13.0)
                .font(theme::font_semibold())
                .color(Color::WHITE)
                .shaping(text::Shaping::Advanced),
        )
        .center_y(Length::Fill),
    )
    .height(Length::Fixed(32.0))
    .padding([6, 14])
    .style(web_classic_send_button_style);

    if can_send {
        send_btn = send_btn.on_press(UiMessage::ComposerSubmit);
    }

    let send_hint = if state.config.send_on_enter {
        s.send_on_enter
    } else {
        s.send_on_ctrl_enter
    };
    let send_el = styled_tooltip(send_btn, send_hint, tooltip::Position::Top);

    let right_group = row![send_on_enter_cb, send_el]
        .spacing(10.0)
        .align_y(alignment::Vertical::Center);

    container(
        row![left_wrap, right_group]
            .spacing(8.0)
            .align_y(alignment::Vertical::Center)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding {
        top: 6.0,
        right: 0.0,
        bottom: 6.0,
        left: 0.0,
    })
    .into()
}

fn web_composer_tray_bg(is_dark: bool) -> Color {
    if is_dark {
        theme::hex(0x13202F)
    } else {
        theme::hex(0xF8FAFC)
    }
}

fn web_maruni_icon_color(is_dark: bool) -> Color {
    if is_dark {
        theme::hex(0x86A9BB)
    } else {
        theme::hex(0x2A477F)
    }
}

fn strip_points_left(side: CollapseSide, is_collapsed: bool) -> bool {
    match side {
        CollapseSide::Sidebar => !is_collapsed,
        CollapseSide::RightPanel => is_collapsed,
    }
}

fn web_composer_placeholder(lang: Language, send_on_enter: bool) -> &'static str {
    match (lang, send_on_enter) {
        (Language::Vi, true) => "Nhập tin nhắn tại đây (nhấn Shift + Enter để xuống dòng)",
        (Language::Vi, false) => "Nhập tin nhắn tại đây (nhấn Ctrl + Enter để gửi)",
        (Language::Ja, true) => "ここにメッセージを入力してください（Shift + Enter で改行）",
        (Language::Ja, false) => "ここにメッセージを入力してください（Ctrl + Enter で送信）",
        (Language::En, true) => "Enter your message here (press Shift + Enter for line break)",
        (Language::En, false) => "Enter your message here (press Ctrl + Enter to send)",
    }
}

fn web_classic_tool_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let is_dark = theme::palette_from_theme(theme).is_dark;
        let bg = if active {
            Some(Background::Color(if is_dark {
                theme::hex(0x09275A)
            } else {
                theme::hex_alpha(0xCCDFF5, 0.55)
            }))
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => Some(Background::Color(
                    if is_dark {
                        theme::hex(0x1C314B)
                    } else {
                        theme::hex_alpha(0xCCDFF5, 0.5)
                    },
                )),
                _ => None,
            }
        };
        let fg = web_maruni_icon_color(is_dark);
        button::Style {
            background: bg,
            text_color: fg,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 4.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

fn web_classic_checkbox_style(theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let is_dark = theme::palette_from_theme(theme).is_dark;
    let checked = matches!(
        status,
        checkbox::Status::Active { is_checked: true }
            | checkbox::Status::Hovered { is_checked: true }
            | checkbox::Status::Disabled { is_checked: true }
    );
    let check_bg = if is_dark {
        theme::hex(0x2E6BE6)
    } else {
        theme::hex(0x2A477F)
    };
    let unchecked_bg = if is_dark {
        theme::hex(0x182D46)
    } else {
        theme::hex(0xFFFFFF)
    };
    let border_color = if checked {
        check_bg
    } else if is_dark {
        theme::hex(0x5A7A99)
    } else {
        theme::hex(0x8BA0B9)
    };
    let text_color = if is_dark {
        theme::hex(0xDCE0E5)
    } else {
        theme::hex(0x242424)
    };
    checkbox::Style {
        background: Background::Color(if checked { check_bg } else { unchecked_bg }),
        icon_color: Color::WHITE,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 2.0.into(),
        },
        text_color: Some(text_color),
    }
}

fn web_classic_send_button_bg(is_dark: bool, status: button::Status) -> Color {
    match status {
        button::Status::Disabled => {
            if is_dark {
                theme::hex_alpha(0x78A7FF, 0.25)
            } else {
                theme::hex_alpha(0x4471C5, 0.35)
            }
        }
        button::Status::Hovered | button::Status::Pressed => {
            if is_dark {
                theme::hex(0x3B7BF2)
            } else {
                theme::hex(0x154399)
            }
        }
        button::Status::Active => {
            if is_dark {
                theme::hex(0x2E6BE6)
            } else {
                theme::hex(0x1A51B7)
            }
        }
    }
}

fn web_classic_send_button_style(theme: &Theme, status: button::Status) -> button::Style {
    let is_dark = theme::palette_from_theme(theme).is_dark;
    let bg = web_classic_send_button_bg(is_dark, status);
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: Color::WHITE,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 2.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

fn web_classic_editor_style(theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let is_dark = theme::palette_from_theme(theme).is_dark;
    let (bg, idle_border, hover_border, focus_border, text_color, placeholder_color, selection) =
        if is_dark {
            (
                theme::hex(0x182D46),
                theme::hex(0x36506E),
                theme::hex(0x5A7A99),
                theme::hex(0x78A7FF),
                theme::hex(0xDCE0E5),
                theme::hex(0x86A9BB),
                theme::hex_alpha(0x78A7FF, 0.28),
            )
        } else {
            (
                theme::hex(0xFFFFFF),
                theme::hex(0xA9BACE),
                theme::hex(0x6C85A3),
                theme::hex(0x2A477F),
                theme::hex(0x000000),
                theme::hex(0x6B6B6B),
                theme::hex_alpha(0x1A51B7, 0.18),
            )
        };
    let border_color = match status {
        text_editor::Status::Focused { .. } => focus_border,
        text_editor::Status::Hovered => hover_border,
        _ => idle_border,
    };
    text_editor::Style {
        background: Background::Color(bg),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 2.0.into(),
        },
        placeholder: placeholder_color,
        value: text_color,
        selection,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_classic_composer_tokens_and_collapse_chevrons_match_chatwork_web() {
        // Collapse strip chevron directions match Chatwork Web `|<` (left) & `>|` (right)
        assert!(strip_points_left(CollapseSide::Sidebar, false));
        assert!(!strip_points_left(CollapseSide::Sidebar, true));
        assert!(!strip_points_left(CollapseSide::RightPanel, false));
        assert!(strip_points_left(CollapseSide::RightPanel, true));

        // Exact Maruni tray, icon, and Send button tokens
        assert_eq!(web_composer_tray_bg(false), theme::hex(0xF8FAFC));
        assert_eq!(web_composer_tray_bg(true), theme::hex(0x13202F));
        assert_eq!(web_maruni_icon_color(false), theme::hex(0x2A477F));
        assert_eq!(web_maruni_icon_color(true), theme::hex(0x86A9BB));
        assert_eq!(
            web_classic_send_button_bg(false, button::Status::Active),
            theme::hex(0x1A51B7)
        );
        assert_eq!(
            web_classic_send_button_bg(false, button::Status::Disabled),
            theme::hex_alpha(0x4471C5, 0.35)
        );

        // Localized Shift+Enter vs Ctrl+Enter placeholders
        assert!(web_composer_placeholder(Language::En, true).contains("Shift + Enter"));
        assert!(web_composer_placeholder(Language::Vi, true).contains("Shift + Enter"));
        assert!(web_composer_placeholder(Language::En, false).contains("Ctrl + Enter"));
    }
}
