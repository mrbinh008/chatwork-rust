//! Chatwork Composer with Same-Row Chatwork + THK Toolkit Toolbar & Expandable View (Iced 0.14).
//!
//! Features:
//! - Multiline `text_editor` with draft persistence, smooth auto-growing height in compact mode
//!   (~76px–180px with scrollbar), and full Expandable Mode (`Mở rộng` / `Thu gọn`, `Ctrl/Cmd+Shift+E`)
//!   giving a large scrollable workspace with live line & character counter for long messages
//! - Custom keybindings (`Enter` vs `Ctrl+Enter`, `@mention` navigation via `Up`/`Down`/`Enter`/`Tab`/`Esc`,
//!   `Esc` to collapse expanded composer or cancel edit mode)
//! - Edit-mode banner when editing an existing message
//! - Pending file attachments strip (with size + remove)
//! - Same-row toolbar: Chatwork Emoji picker (with Recent emojis), TO member picker,
//!   Attach file, Paste clipboard image, Chatwork Live + configurable THK buttons
//!   (Info, Title, Code, HR, Preview, PR, Quick Leave, Files, Translate Page) + Expand/Collapse toggle
//! - Inline `@` Mention autocomplete dropdown (`@ALL` + accent-insensitive room members +
//!   already-tagged green checkmark)
//! - Send-on-Enter checkbox + Chatwork `#006A9C` Send button

use std::collections::HashSet;

use iced::alignment;
use iced::border::Border;
use iced::keyboard::{self, key};
use iced::widget::{
    button, checkbox, column, container, opaque, row, rule, scrollable, space, text, text_editor,
    tooltip,
};
use iced::{Background, Element, Length, Padding, Theme};

use crate::config::ToolbarButtonKind;
use crate::domain::bbcode::CHATWORK_EMOTICONS;
use crate::domain::i18n::{strings, Language};
use crate::domain::mention::{extract_tagged_member_ids, MentionCandidate};
use crate::domain::shortcuts::{KeyCombo, ShortcutAction, ShortcutMap};
use crate::ui::icons;
use crate::ui::message_card::{
    format_file_size, render_animated_emoticon_icon, render_avatar, resolve_best_sender_name,
    resolved_lang, styled_tooltip,
};
use crate::ui::state::{NativeAppState, RoomItem, UiMessage};
use crate::ui::theme::{self, ChatworkPalette};

/// Responsive composer toolbar layout modes driven by `state.effective_center_width()`,
/// mathematically guaranteeing the Send (`Gửi`) button is never clipped on small screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ComposerToolbarMode {
    /// `>= 680px`: single row with full labels + wrapped left tools + right-anchored Send.
    Wide,
    /// `480..680px`: single row with icon-only Expand, compact `"Enter"` toggle, tight Send padding, and wrapped tools.
    Compact,
    /// `< 480px`: 2-row stacked layout (Row 1: wrapped tools; Row 2: Expand + Enter + spacer + Send).
    Stacked,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ComposerEditorHeightSpec {
    pub(crate) height: Length,
    pub(crate) min_height: f32,
    pub(crate) max_height: f32,
    pub(crate) outer_max_height: f32,
    pub(crate) padding: [u16; 2],
    pub(crate) bottom_pad: f32,
}

/// Compute `text_editor` sizing so:
/// - In **expanded** mode (`expanded == true`), `text_editor` uses `Length::Fill` directly
///   (no outer `scrollable` wrapper), filling 100% of the expanded height down to a crisp
///   `bottom_pad` (`8.0` normal / `6.0` short window) with ZERO dead whitespace below the editor.
/// - In **compact** mode (`expanded == false`), `text_editor` grows smoothly via `Length::Shrink`
///   between `base_min_h` and `compact_max_h` (accounting for Iced 0.14.2's post-clamp
///   `padding.y()` expansion) and scrolls natively once content exceeds `compact_max_h`.
pub(crate) fn composer_editor_height_spec(
    expanded: bool,
    is_short_window: bool,
    base_editor_height: f32,
) -> ComposerEditorHeightSpec {
    if expanded {
        ComposerEditorHeightSpec {
            height: Length::Fill,
            min_height: 0.0,
            max_height: f32::INFINITY,
            outer_max_height: f32::INFINITY,
            padding: [10, 12],
            bottom_pad: if is_short_window { 6.0 } else { 8.0 },
        }
    } else {
        let padding = [8_u16, 10_u16];
        let pad_y = f32::from(padding[0]) * 2.0;
        let base_min_h = if is_short_window {
            56.0
        } else {
            base_editor_height.clamp(76.0, 108.0)
        };
        let compact_max_h = if is_short_window { 132.0 } else { 180.0 };
        ComposerEditorHeightSpec {
            height: Length::Shrink,
            min_height: (base_min_h - pad_y).max(40.0),
            max_height: (compact_max_h - pad_y).max(80.0),
            outer_max_height: compact_max_h,
            padding,
            bottom_pad: if is_short_window { 6.0 } else { 10.0 },
        }
    }
}

fn composer_toolbar_mode(center_w: f32) -> ComposerToolbarMode {
    if center_w >= 680.0 {
        ComposerToolbarMode::Wide
    } else if center_w >= 480.0 {
        ComposerToolbarMode::Compact
    } else {
        ComposerToolbarMode::Stacked
    }
}

/// Floating `@` Mention autocomplete overlay rendered on top of the chat timeline
/// (bottom-left above the composer) so opening/closing `@` causes ZERO composer height shift
/// and ZERO `text_editor` layout/IME focus disruption.
pub fn mention_overlay<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let empty = || -> Element<'a, UiMessage> {
        container(
            space()
                .width(Length::Fixed(0.0))
                .height(Length::Fixed(0.0)),
        )
        .width(Length::Fixed(0.0))
        .height(Length::Fixed(0.0))
        .into()
    };

    let Some(room) = state.active_room() else {
        return empty();
    };
    if room.is_readonly() {
        return empty();
    }

    let Some(query) = &state.composer.mention_query else {
        return empty();
    };

    let p = theme::palette(state.is_dark());
    let lang = resolved_lang(state);
    let dropdown = render_mention_dropdown(
        state,
        &p,
        lang,
        &query.query,
        &state.composer.mention_candidates,
        state.composer.mention_selected_index,
    );

    container(opaque(dropdown))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(alignment::Horizontal::Left)
        .align_y(alignment::Vertical::Bottom)
        .padding(Padding {
            top: 8.0,
            right: 14.0,
            bottom: 8.0,
            left: 14.0,
        })
        .into()
}

/// Render the center-bottom Chatwork Composer panel.
///
/// When `state.composer.expanded` is `true`, fills its allocated vertical container
/// (`Length::Fill`) so `src/ui/mod.rs` can give the composer ~75% of the center column
/// for comfortable viewing and editing of very long messages.
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let Some(room) = state.active_room() else {
        return space().width(Length::Fill).height(Length::Fixed(0.0)).into();
    };

    if room.is_readonly() {
        return space().width(Length::Fill).height(Length::Fixed(0.0)).into();
    }

    let p = theme::palette(state.is_dark());
    let lang = resolved_lang(state);
    let s = strings(lang);

    let expanded = state.composer.expanded;
    let center_w = state.effective_center_width();
    let toolbar_mode = composer_toolbar_mode(center_w);
    let is_short_window = state.window_size.height < 720.0;
    let draft_text = state.composer.content.text();
    let char_count = draft_text.chars().count();
    let line_count = if draft_text.is_empty() {
        0
    } else {
        state.composer.content.line_count().max(1)
    };

    // Helper for zero-height hidden fixed-index slots so Iced's widget tree NEVER shifts
    // `text_editor`'s child index (preserving editor focus when `@` mention, emoji/TO pickers,
    // expanded header, edit banner, or attachment chips open/close!).
    let empty_slot = || -> Element<'a, UiMessage> {
        container(space().height(Length::Fixed(0.0)))
            .width(Length::Fill)
            .height(Length::Fixed(0.0))
            .into()
    };

    let mention_open = state.composer.mention_query.is_some();
    let has_mention_candidates = !state.composer.mention_candidates.is_empty();

    // Fixed `stack_col` slot [0]: Kept permanently zero-height so composer height stays 100% static
    // when `@` mention autocomplete opens (rendered via `composer::mention_overlay` over timeline!).
    let mention_slot: Element<'a, UiMessage> = empty_slot();

    // Fixed `stack_col` slot [1]: Chatwork Emoji Picker Popover (with Recent emojis)
    let emoji_slot: Element<'a, UiMessage> = if state.composer.show_emoji_picker {
        container(render_emoji_picker(state, &p, lang))
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: 12.0,
                bottom: 6.0,
                left: 12.0,
            })
            .into()
    } else {
        empty_slot()
    };

    // Fixed `stack_col` slot [2]: TO Member Picker Popover
    let to_picker_slot: Element<'a, UiMessage> = if state.composer.show_to_picker {
        container(render_to_picker(state, &p, lang, room, &draft_text))
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: 12.0,
                bottom: 6.0,
                left: 12.0,
            })
            .into()
    } else {
        empty_slot()
    };

    // Fixed `inner_col` slot [0]: Expanded-Mode Status Bar
    let expanded_header_slot: Element<'a, UiMessage> = if expanded {
        container(render_expanded_header_bar(&p, lang, line_count, char_count))
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: 6.0,
                left: 0.0,
            })
            .into()
    } else {
        empty_slot()
    };

    // Fixed `inner_col` slot [1]: Pending Scheduled Messages Banner (ALWAYS present so
    // `text_editor` child index NEVER shifts when scheduled items appear/disappear!)
    let pending_scheduled = state.pending_scheduled_count_for_room(room.room_id);
    let scheduled_banner_slot: Element<'a, UiMessage> = if pending_scheduled > 0 {
        container(render_scheduled_banner(&p, lang, pending_scheduled))
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: 6.0,
                left: 0.0,
            })
            .into()
    } else {
        empty_slot()
    };

    // Fixed `inner_col` slot [2]: Edit-Mode Banner
    let edit_banner_slot: Element<'a, UiMessage> = if state.composer.editing_message.is_some() {
        container(render_edit_banner(&p, lang))
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: 6.0,
                left: 0.0,
            })
            .into()
    } else {
        empty_slot()
    };

    // Fixed `inner_col` slot [3]: Pending File Attachments Strip
    let attachments_slot: Element<'a, UiMessage> = if !state.composer.pending_attachments.is_empty()
    {
        container(render_attachments_strip(state, &p))
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: 6.0,
                left: 0.0,
            })
            .into()
    } else {
        empty_slot()
    };

    // Fixed `inner_col` slot [3]: Responsive Toolbar (Chatwork + THK Toolkit + Expand + Send)
    let toolbar_slot: Element<'a, UiMessage> = container(render_same_row_toolbar(
        state,
        &p,
        lang,
        room,
        &draft_text,
        line_count,
        char_count,
        toolbar_mode,
    ))
    .width(Length::Fill)
    .padding(Padding {
        top: 0.0,
        right: 0.0,
        bottom: 6.0,
        left: 0.0,
    })
    .into();

    // Fixed `inner_col` slot [5]: Multiline natively-scrolling `text_editor`
    // Permanently at `stack_col[3] -> inner_col[5] -> container -> text_editor` in BOTH compact
    // and expanded modes (no `scrollable` wrapper swapped in/out!), so typing `@`, opening
    // popovers, toggling banners, or expanding/collapsing NEVER resets `text_editor` focus,
    // AND expanded mode fills 100% of the allocated height with ZERO dead bottom whitespace!
    let send_on_enter = state.config.send_on_enter;
    let ime_composing = state.ime_composing;
    let is_editing = state.composer.editing_message.is_some();
    let mention_idx = state.composer.mention_selected_index;
    let height_spec = composer_editor_height_spec(
        expanded,
        is_short_window,
        state.composer.editor_height,
    );

    let web_ui = theme::is_chatwork_web_ui_mode();
    let editor = text_editor(&state.composer.content)
        .id(state.composer.editor_id.clone())
        .placeholder(s.composer_placeholder)
        .on_action(UiMessage::ComposerAction)
        .height(height_spec.height)
        .min_height(height_spec.min_height)
        .max_height(height_spec.max_height)
        .padding(height_spec.padding)
        .size(14.0)
        .wrapping(text::Wrapping::WordOrGlyph)
        .style(if web_ui {
            web_ui_composer_editor
        } else {
            theme::composer_editor
        })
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
    let editor = super::macos_input::editor(
        editor,
        &state.composer.content,
        super::macos_input::Editor::Composer(room.room_id),
    );

    let editor_box_slot: Element<'a, UiMessage> = if expanded {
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

    let inner_col = column![
        expanded_header_slot,
        scheduled_banner_slot,
        edit_banner_slot,
        attachments_slot,
        toolbar_slot,
        editor_box_slot,
    ]
    .spacing(0.0)
    .width(Length::Fill)
    .height(if expanded {
        Length::Fill
    } else {
        Length::Shrink
    });

    let horiz_pad = match toolbar_mode {
        ComposerToolbarMode::Wide => 14.0,
        ComposerToolbarMode::Compact | ComposerToolbarMode::Stacked => 10.0,
    };
    let top_pad = if is_short_window { 6.0 } else { 8.0 };
    let bottom_pad = height_spec.bottom_pad;

    // Fixed `stack_col` slot [3]: Top border + composer panel
    let composer_panel_slot: Element<'a, UiMessage> = container(
        column![
            rule::horizontal(1).style(if web_ui {
                web_ui_composer_top_rule
            } else {
                theme::subtle_rule
            }),
            container(inner_col)
                .width(Length::Fill)
                .height(if expanded {
                    Length::Fill
                } else {
                    Length::Shrink
                })
                .padding(Padding {
                    top: top_pad,
                    right: horiz_pad,
                    bottom: bottom_pad,
                    left: horiz_pad,
                })
                .style(theme::composer_panel),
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
    .into();

    column![
        mention_slot,
        emoji_slot,
        to_picker_slot,
        composer_panel_slot,
    ]
    .width(Length::Fill)
    .height(if expanded {
        Length::Fill
    } else {
        Length::Shrink
    })
    .spacing(0.0)
    .into()
}

/// Pending scheduled messages banner reused by both default and Web Classic composers.
pub(crate) fn render_scheduled_banner<'a>(
    p: &ChatworkPalette,
    lang: Language,
    pending_scheduled: usize,
) -> Element<'a, UiMessage> {
    let sched_label = match lang {
        Language::Vi => format!("Có {pending_scheduled} tin nhắn hẹn giờ trong phòng này"),
        Language::Ja => format!("このチャットに予約メッセージが {pending_scheduled} 件あります"),
        Language::En => {
            if pending_scheduled == 1 {
                "1 scheduled message in this room".to_string()
            } else {
                format!("{pending_scheduled} scheduled messages in this room")
            }
        }
    };
    let manage_label = match lang {
        Language::Vi => "Quản lý",
        Language::Ja => "管理",
        Language::En => "Manage",
    };
    container(
        row![
            icons::icon(icons::clock(), 14.0, p.accent_primary),
            text(sched_label)
                .size(12.0)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
            space::horizontal(),
            button(
                text(manage_label)
                    .size(11.0)
                    .font(theme::font_semibold())
                    .color(p.accent_primary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([2, 8])
            .style(theme::secondary_button)
            .on_press(UiMessage::OpenScheduledListModal),
        ]
        .spacing(7.0)
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([5, 10])
    .style(theme::subtle_card)
    .into()
}

/// Active edit-mode banner reused by both default and Web Classic composers.
pub(crate) fn render_edit_banner<'a>(
    p: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    container(
        row![
            icons::icon(icons::edit(), 14.0, p.warning),
            text(s.editing_message)
                .size(12.0)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            space::horizontal(),
            button(
                row![
                    icons::icon(icons::close(), 12.0, p.text_secondary),
                    text(s.cancel_edit)
                        .size(12.0)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(4.0)
                .align_y(alignment::Vertical::Center),
            )
            .padding([3, 8])
            .style(theme::secondary_button)
            .on_press(UiMessage::CancelEditMessage),
        ]
        .spacing(8.0)
        .align_y(alignment::Vertical::Center),
    )
    .width(Length::Fill)
    .padding([6, 10])
    .style(theme::edit_banner)
    .into()
}

/// Pending file attachments strip reused by both default and Web Classic composers.
pub(crate) fn render_attachments_strip<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let chips: Vec<Element<'a, UiMessage>> = state
        .composer
        .pending_attachments
        .iter()
        .enumerate()
        .map(|(idx, att)| {
            let icon_handle = if att.is_image {
                icons::image_file()
            } else {
                icons::files()
            };
            let remove_btn = button(icons::icon(icons::close(), 11.0, p.text_secondary))
                .padding([2, 3])
                .style(theme::ghost_button)
                .on_press(UiMessage::RemovePendingAttachment(idx));

            container(
                row![
                    icons::icon(icon_handle, 14.0, p.accent_primary),
                    text(att.filename.clone())
                        .size(12.0)
                        .font(theme::font_semibold())
                        .color(p.text_primary)
                        .shaping(text::Shaping::Advanced),
                    text(format!("({})", format_file_size(att.size_bytes)))
                        .size(11.0)
                        .color(p.text_secondary),
                    remove_btn,
                ]
                .spacing(6.0)
                .align_y(alignment::Vertical::Center),
            )
            .padding([4, 8])
            .style(theme::subtle_card)
            .into()
        })
        .collect();

    row(chips)
        .spacing(6.0)
        .align_y(alignment::Vertical::Center)
        .wrap()
        .vertical_spacing(5.0)
        .into()
}

/// Compact header strip shown when the composer is expanded, with live line/char stats and Collapse CTA.
pub(crate) fn render_expanded_header_bar<'a>(
    p: &ChatworkPalette,
    lang: Language,
    line_count: usize,
    char_count: usize,
) -> Element<'a, UiMessage> {
    let title = match lang {
        Language::Vi => "Khung soạn thảo mở rộng",
        Language::Ja => "拡大入力モード",
        Language::En => "Expanded Composer",
    };
    let collapse_label = match lang {
        Language::Vi => "Thu gọn",
        Language::Ja => "縮小",
        Language::En => "Collapse",
    };
    let stats_text = format_composer_stats(lang, line_count, char_count);
    let shortcut_hint = if cfg!(target_os = "macos") {
        "Cmd+Shift+E / Esc"
    } else {
        "Ctrl+Shift+E / Esc"
    };

    let collapse_btn = button(
        row![
            icons::icon(icons::collapse(), 13.0, p.accent_primary),
            text(collapse_label)
                .size(11.5)
                .font(theme::font_semibold())
                .color(p.accent_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5.0)
        .align_y(alignment::Vertical::Center),
    )
    .padding([3, 9])
    .style(theme::secondary_button)
    .on_press(UiMessage::SetComposerExpanded(false));

    container(
        row![
            icons::icon(icons::expand(), 14.0, p.accent_primary),
            text(title)
                .size(12.0)
                .font(theme::font_semibold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            container(
                text(stats_text)
                    .size(11.0)
                    .font(theme::font_semibold())
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([2, 8])
            .style(theme::muted_badge),
            space::horizontal(),
            text(shortcut_hint).size(10.5).color(p.text_muted),
            collapse_btn,
        ]
        .spacing(8.0)
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([5, 10])
    .style(theme::subtle_card)
    .into()
}

fn format_composer_stats(lang: Language, line_count: usize, char_count: usize) -> String {
    match lang {
        Language::Vi => format!("{line_count} dòng · {char_count} ký tự"),
        Language::Ja => format!("{line_count}行 · {char_count}文字"),
        Language::En => format!("{line_count} lines · {char_count} chars"),
    }
}

/// Resolve mention targets from the room roster. Contacts supply profile
/// details for known member IDs and never add targets to the room.
pub(super) fn room_mention_members(
    state: &NativeAppState,
    room: &RoomItem,
) -> Vec<(u64, String, String, String)> {
    let members = state.members_for_room(room.room_id);
    let mut seen = HashSet::from([0, state.my_account_id()]);
    members
        .iter()
        .map(|member| (member.account_id, Some(member)))
        .chain(
            room.member_ids
                .iter()
                .copied()
                .chain(room.member_roles.keys().copied())
                .chain(room.direct_partner_id)
                .map(|id| (id, None)),
        )
        .filter(|(id, _)| seen.insert(*id))
        .map(|(id, member)| {
            let chatwork_id = member.map(|m| m.chatwork_id.as_str())
                .into_iter()
                .chain(state.known_accounts.get(&id).map(|a| a.chatwork_id.as_str()))
                .chain(state.contacts.iter().find(|c| c.account_id == id).map(|c| c.chatwork_id.as_str()))
                .find(|value| !value.trim().is_empty())
                .unwrap_or_default()
                .trim()
                .to_owned();
            let name = resolve_best_sender_name(state, id, member.map_or("", |m| &m.name));
            let avatar = member
                .map(|m| &m.avatar_url)
                .filter(|url| !url.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| state.resolve_account_avatar_url(id));
            (id, name, chatwork_id, avatar)
        })
        .collect()
}

/// Custom keyboard bindings for the Chatwork composer `text_editor`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_composer_key_binding(
    key_press: text_editor::KeyPress,
    ime_composing: bool,
    send_on_enter: bool,
    mention_open: bool,
    has_mention_candidates: bool,
    mention_selected_index: usize,
    is_editing: bool,
    expanded: bool,
) -> Option<text_editor::Binding<UiMessage>> {
    if ime_composing || !matches!(key_press.status, text_editor::Status::Focused { .. }) {
        return None;
    }

    // Priority 1: Inline `@` Mention autocomplete keyboard navigation
    // ONLY intercepts Escape, ArrowDown, ArrowUp, Enter, Tab — NEVER blocks regular typing,
    // Vietnamese IME composition, Backspace, or Space.
    if mention_open {
        let no_mods = !key_press.modifiers.shift()
            && !key_press.modifiers.command()
            && !key_press.modifiers.alt();
        match key_press.key.as_ref() {
            keyboard::Key::Named(key::Named::Escape) => {
                return Some(text_editor::Binding::Custom(UiMessage::MentionDismiss));
            }
            keyboard::Key::Named(key::Named::ArrowDown) if has_mention_candidates && no_mods => {
                return Some(text_editor::Binding::Custom(UiMessage::MentionSelectNext));
            }
            keyboard::Key::Named(key::Named::ArrowUp) if has_mention_candidates && no_mods => {
                return Some(text_editor::Binding::Custom(UiMessage::MentionSelectPrev));
            }
            keyboard::Key::Named(key::Named::Enter) | keyboard::Key::Named(key::Named::Tab)
                if has_mention_candidates && no_mods =>
            {
                return Some(text_editor::Binding::Custom(UiMessage::MentionConfirm(
                    mention_selected_index,
                )));
            }
            _ => {}
        }
    }

    // Priority 2: Escape collapses expanded composer first (preserving drafts/edits),
    // otherwise cancels active message edit mode.
    if matches!(key_press.key.as_ref(), keyboard::Key::Named(key::Named::Escape)) {
        if expanded {
            return Some(text_editor::Binding::Custom(
                UiMessage::SetComposerExpanded(false),
            ));
        }
        if is_editing {
            return Some(text_editor::Binding::Custom(UiMessage::CancelEditMessage));
        }
    }

    // Priority 3: Enter / Ctrl+Enter / Shift+Enter send semantics
    if matches!(
        key_press.modified_key.as_ref(),
        keyboard::Key::Named(key::Named::Enter)
    ) || matches!(
        key_press.key.as_ref(),
        keyboard::Key::Named(key::Named::Enter)
    ) {
        let has_cmd = key_press.modifiers.command();
        let has_shift = key_press.modifiers.shift();
        let has_alt = key_press.modifiers.alt();

        if send_on_enter {
            if !has_shift && !has_cmd && !has_alt {
                return Some(text_editor::Binding::Custom(UiMessage::ComposerSubmit));
            }
            return Some(text_editor::Binding::Enter);
        } else if has_cmd && !has_shift && !has_alt {
            return Some(text_editor::Binding::Custom(UiMessage::ComposerSubmit));
        }
    }

    editor_text_binding(key_press, UiMessage::ComposerAction)
}

/// Preserve the complete text payload when the platform sends several characters in one key event.
pub(crate) fn editor_text_binding(
    key_press: text_editor::KeyPress,
    on_action: fn(text_editor::Action) -> UiMessage,
) -> Option<text_editor::Binding<UiMessage>> {
    let binding = text_editor::Binding::from_key_press(key_press.clone())?;
    if let (text_editor::Binding::Insert(_), Some(text)) = (&binding, key_press.text) {
        if text.chars().filter(|c| !c.is_control()).nth(1).is_some() {
            let text = text.chars().filter(|c| !c.is_control()).collect();
            return Some(text_editor::Binding::Custom(on_action(text_editor::Action::Edit(
                text_editor::Edit::Paste(std::sync::Arc::new(text)),
            ))));
        }
    }
    Some(binding)
}

/// Authentic Chatwork Web Maruni `1px` composer tray top divider (`#EBEFF4` Light / `#153458` Dark).
pub(crate) fn web_ui_composer_top_rule(theme: &Theme) -> rule::Style {
    let p = theme::palette_from_theme(theme);
    rule::Style {
        color: if p.is_dark {
            theme::hex(0x153458)
        } else {
            theme::hex(0xEBEFF4)
        },
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

/// Authentic Chatwork Web Maruni composer textarea: pure `#FFFFFF` (`#182D46` dark)
/// surface with crisp `1px` `#A9BACE` (`#36506E` dark) border, `2px` radius, and `#2A477F`/`#78A7FF` focus.
pub(crate) fn web_ui_composer_editor(theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let p = theme::palette_from_theme(theme);
    let (bg, idle_border, hover_border, focus_border) = if p.is_dark {
        (
            theme::hex(0x182D46),
            theme::hex(0x36506E),
            theme::hex(0x5A7A99),
            theme::hex(0x78A7FF),
        )
    } else {
        (
            theme::hex(0xFFFFFF),
            theme::hex(0xA9BACE),
            theme::hex(0x6C85A3),
            theme::hex(0x2A477F),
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
        placeholder: p.text_muted,
        value: p.text_primary,
        selection: p.accent_soft,
    }
}

/// Exact live Maruni composer toolbar utility icon tint (`#2A477F` Light / `#86A9BB` Dark).
pub(crate) fn composer_toolbar_icon_color(p: &ChatworkPalette, web_ui: bool) -> iced::Color {
    if web_ui {
        if p.is_dark {
            theme::hex(0x86A9BB)
        } else {
            theme::hex(0x2A477F)
        }
    } else {
        p.text_secondary
    }
}

/// Responsive toolbar above the composer text editor:
/// - `Wide` (`>= 680px`): wrapped tools (`Length::Fill`) on left + full Expand / Send-on-Enter / Send (`Length::Shrink`) on right.
/// - `Compact` (`480..680px`): wrapped tools + icon-only Expand + compact `"Enter"` checkbox + tightened Send.
/// - `Stacked` (`< 480px`): Row 1 wrapped tools, Row 2 `[Expand icon] [Enter] [spacer] [Send]` — Send is NEVER clipped!
#[allow(clippy::too_many_arguments)]
fn render_same_row_toolbar<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    room: &'a RoomItem,
    draft_text: &str,
    line_count: usize,
    char_count: usize,
    mode: ComposerToolbarMode,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let vis = state.config.effective_toolbar(Some(room.room_id));
    let shortcuts = ShortcutMap::from_legacy_map(&state.config.custom_shortcuts);
    let expanded = state.composer.expanded;
    let is_wide = mode == ComposerToolbarMode::Wide;

    let web_ui = theme::is_chatwork_web_ui_mode();
    let utility_tint = composer_toolbar_icon_color(p, web_ui);

    let mut tool_items: Vec<Element<'a, UiMessage>> = Vec::with_capacity(16);

    // --- Group 1: Chatwork Native Compose Tools ---
    let emoji_btn = button(icons::icon(
        icons::smile(),
        16.0,
        if state.composer.show_emoji_picker {
            p.accent_primary
        } else {
            utility_tint
        },
    ))
    .padding([5, 6])
    .style(theme::toolbar_button(state.composer.show_emoji_picker))
    .on_press(UiMessage::ToggleEmojiPicker);
    tool_items.push(styled_tooltip(
        emoji_btn,
        s.emoji_picker,
        tooltip::Position::Top,
    ));

    let to_btn = button(
        text("TO")
            .size(12.0)
            .font(theme::font_bold())
            .color(if state.composer.show_to_picker {
                p.accent_primary
            } else {
                utility_tint
            }),
    )
    .padding([4, 7])
    .style(theme::toolbar_button(state.composer.show_to_picker))
    .on_press(UiMessage::ToggleToPicker);
    tool_items.push(styled_tooltip(to_btn, "TO", tooltip::Position::Top));

    let attach_btn = button(icons::icon(icons::attach(), 16.0, utility_tint))
        .padding([5, 6])
        .style(theme::toolbar_button(false))
        .on_press(UiMessage::PickFilesToAttach);
    tool_items.push(styled_tooltip(
        attach_btn,
        s.attach_file,
        tooltip::Position::Top,
    ));

    let paste_img_label = match lang {
        Language::Vi => "Dán ảnh từ clipboard",
        Language::Ja => "クリップボードの画像を貼り付け",
        Language::En => "Paste image from clipboard",
    };
    let paste_img_btn = button(icons::icon(icons::image_file(), 16.0, utility_tint))
        .padding([5, 6])
        .style(theme::toolbar_button(false))
        .on_press(UiMessage::PasteClipboardImage);
    tool_items.push(styled_tooltip(
        paste_img_btn,
        paste_img_label,
        tooltip::Position::Top,
    ));

    let live_btn = button(icons::icon(icons::video(), 16.0, utility_tint))
        .padding([5, 6])
        .style(theme::toolbar_button(false))
        .on_press(UiMessage::OpenChatworkLive(room.room_id));
    tool_items.push(styled_tooltip(
        live_btn,
        s.chatwork_live,
        tooltip::Position::Top,
    ));

    // --- Group 2: Configurable THK Toolkit Buttons ---
    let mut thk_buttons: Vec<Element<'a, UiMessage>> = Vec::new();
    let has_override = state.config.has_room_toolbar_override(room.room_id);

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

    for &(kind, action, ref handle, is_active) in thk_spec {
        if !vis.is_visible(kind) {
            continue;
        }
        // QuickLeave appears on Attendance rooms by default unless explicitly enabled via room override
        if kind == ToolbarButtonKind::QuickLeave && !room.is_attendance_room() && !has_override {
            continue;
        }
        let tip = format_tool_tooltip(state, &shortcuts, kind, action, lang);
        let btn = button(icons::icon(
            handle.clone(),
            16.0,
            if is_active {
                p.accent_primary
            } else {
                utility_tint
            },
        ))
        .padding([5, 6])
        .style(theme::toolbar_button(is_active))
        .on_press(UiMessage::ApplyToolbarTool(kind));
        thk_buttons.push(styled_tooltip(btn, tip, tooltip::Position::Top));
    }

    if !thk_buttons.is_empty() {
        tool_items.push(
            container(rule::vertical(1).style(theme::subtle_rule))
                .height(Length::Fixed(18.0))
                .padding([0, 3])
                .into(),
        );
        tool_items.extend(thk_buttons);
    }

    if state.config.ai.enabled {
        let ai_tip = match lang {
            Language::Vi => "AI soạn / cải thiện tin nhắn",
            Language::Ja => "AIでメッセージを作成・改善",
            Language::En => "AI draft / improve message",
        };
        let ai_tint = if p.is_dark {
            theme::hex(0xC4B5FD)
        } else {
            theme::hex(0x6D28D9)
        };
        let mut ai_btn = button(icons::icon(icons::sparkles(), 16.0, ai_tint))
            .padding([5, 6])
            .style(theme::toolbar_button(state.ai.loading));
        if !state.ai.loading {
            ai_btn = ai_btn.on_press(UiMessage::AiImproveComposerDraft);
        }
        tool_items.push(styled_tooltip(ai_btn, ai_tip, tooltip::Position::Top));
    }

    // Wrapping tools container (`Length::Fill`) ensures tools wrap cleanly instead of pushing Send off-screen
    let tools_wrap = container(
        row(tool_items)
            .spacing(2.5)
            .align_y(alignment::Vertical::Center)
            .wrap()
            .vertical_spacing(4.0),
    )
    .width(Length::Fill);

    // --- Group 3: Expand/Collapse + Send-on-Enter + Chatwork Send ---
    let is_long_draft = line_count >= 5 || char_count >= 240;

    let expand_shortcut = if cfg!(target_os = "macos") {
        "Cmd+Shift+E"
    } else {
        "Ctrl+Shift+E"
    };
    let (expand_label, expand_tip, expand_icon) = if expanded {
        match lang {
            Language::Vi => (
                "Thu gọn",
                format!("Thu gọn khung soạn thảo ({expand_shortcut} / Esc)"),
                icons::collapse(),
            ),
            Language::Ja => (
                "縮小",
                format!("入力欄を縮小 ({expand_shortcut} / Esc)"),
                icons::collapse(),
            ),
            Language::En => (
                "Collapse",
                format!("Collapse composer ({expand_shortcut} / Esc)"),
                icons::collapse(),
            ),
        }
    } else {
        match lang {
            Language::Vi => (
                "Mở rộng",
                format!("Mở rộng khung soạn thảo để xem toàn bộ nội dung ({expand_shortcut})"),
                icons::expand(),
            ),
            Language::Ja => (
                "拡大",
                format!("入力欄を拡大して全文を表示 ({expand_shortcut})"),
                icons::expand(),
            ),
            Language::En => (
                "Expand",
                format!("Expand composer to view long content ({expand_shortcut})"),
                icons::expand(),
            ),
        }
    };

    let expand_tint = if expanded || is_long_draft {
        p.accent_primary
    } else {
        utility_tint
    };
    let expand_btn: Element<'a, UiMessage> = if is_wide {
        let btn = button(
            row![
                icons::icon(expand_icon, 14.0, expand_tint),
                text(expand_label)
                    .size(11.5)
                    .font(theme::font_semibold())
                    .color(expand_tint)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(4.0)
            .align_y(alignment::Vertical::Center),
        )
        .padding([4, 8])
        .style(theme::toolbar_button(expanded))
        .on_press(UiMessage::ToggleComposerExpanded);
        styled_tooltip(btn, expand_tip, tooltip::Position::Top)
    } else {
        let btn = button(icons::icon(expand_icon, 15.0, expand_tint))
            .padding([5, 6])
            .style(theme::toolbar_button(expanded))
            .on_press(UiMessage::ToggleComposerExpanded);
        styled_tooltip(btn, expand_tip, tooltip::Position::Top)
    };

    let send_on_enter_el: Element<'a, UiMessage> = if is_wide {
        checkbox(state.config.send_on_enter)
            .label(s.send_on_enter)
            .size(14.0)
            .text_size(11.5)
            .text_shaping(text::Shaping::Advanced)
            .spacing(5.0)
            .on_toggle(UiMessage::ToggleSendOnEnter)
            .style(theme::chatwork_checkbox)
            .into()
    } else {
        let cb = checkbox(state.config.send_on_enter)
            .label("Enter")
            .size(14.0)
            .text_size(11.0)
            .text_shaping(text::Shaping::Advanced)
            .spacing(4.0)
            .on_toggle(UiMessage::ToggleSendOnEnter)
            .style(theme::chatwork_checkbox);
        styled_tooltip(cb, s.send_on_enter, tooltip::Position::Top)
    };

    let has_content =
        !draft_text.trim().is_empty() || !state.composer.pending_attachments.is_empty();
    let can_send = !state.composer.sending && has_content;
    let is_editing = state.composer.editing_message.is_some();

    let send_label = if state.composer.sending {
        s.loading
    } else if is_editing {
        s.save_edit
    } else {
        s.send_message
    };

    let send_pad = if is_wide { [5, 14] } else { [5, 10] };
    let mut send_btn = button(
        row![
            icons::icon(icons::send(), 13.0, p.text_on_accent),
            text(send_label)
                .size(12.0)
                .font(theme::font_semibold())
                .color(p.text_on_accent)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5.0)
        .align_y(alignment::Vertical::Center),
    )
    .padding(send_pad)
    .style(theme::primary_button);

    if can_send {
        send_btn = send_btn.on_press(UiMessage::ComposerSubmit);
    }

    let send_hint = if state.config.send_on_enter {
        s.send_on_enter
    } else {
        s.send_on_ctrl_enter
    };
    let send_el = styled_tooltip(send_btn, send_hint, tooltip::Position::Top);

    // Schedule Send button (`icons::clock()`) right next to `Gửi` (`Send`), disabled when
    // composer text is empty or when editing an existing message.
    let can_schedule = !state.composer.sending && !is_editing && !draft_text.trim().is_empty();
    let schedule_tip = match lang {
        Language::Vi => "Hẹn giờ gửi tin nhắn",
        Language::Ja => "送信予約",
        Language::En => "Schedule send",
    };
    let mut schedule_btn = button(icons::icon(
        icons::clock(),
        14.0,
        if can_schedule {
            p.accent_primary
        } else {
            p.text_muted
        },
    ))
    .padding([5, 7])
    .style(theme::secondary_button);
    if can_schedule {
        schedule_btn = schedule_btn.on_press(UiMessage::OpenScheduleMessageModal);
    }
    let schedule_el = styled_tooltip(schedule_btn, schedule_tip, tooltip::Position::Top);

    match mode {
        ComposerToolbarMode::Stacked => {
            let action_row = row![
                expand_btn,
                send_on_enter_el,
                space::horizontal(),
                schedule_el,
                send_el,
            ]
            .spacing(6.0)
            .align_y(alignment::Vertical::Center)
            .width(Length::Fill);

            column![tools_wrap, action_row]
                .spacing(5.0)
                .width(Length::Fill)
                .into()
        }
        ComposerToolbarMode::Compact => {
            let right_group = row![expand_btn, send_on_enter_el, schedule_el, send_el]
                .spacing(6.0)
                .align_y(alignment::Vertical::Center);

            row![tools_wrap, right_group]
                .spacing(6.0)
                .align_y(alignment::Vertical::Center)
                .width(Length::Fill)
                .into()
        }
        ComposerToolbarMode::Wide => {
            let mut right_group = row![].spacing(8.0).align_y(alignment::Vertical::Center);
            if !expanded && is_long_draft {
                right_group = right_group.push(
                    container(
                        text(format_composer_stats(lang, line_count, char_count))
                            .size(10.5)
                            .color(p.text_secondary)
                            .shaping(text::Shaping::Advanced),
                    )
                    .padding([2, 6])
                    .style(theme::muted_badge),
                );
            }
            right_group = right_group
                .push(expand_btn)
                .push(send_on_enter_el)
                .push(schedule_el)
                .push(send_el);

            row![tools_wrap, right_group]
                .spacing(8.0)
                .align_y(alignment::Vertical::Center)
                .width(Length::Fill)
                .into()
        }
    }
}

/// Format tooltip `"Label (Ctrl+I)"` honoring custom shortcuts from `AppConfig`.
pub(crate) fn format_tool_tooltip(
    state: &NativeAppState,
    shortcuts: &ShortcutMap,
    kind: ToolbarButtonKind,
    action: ShortcutAction,
    lang: Language,
) -> String {
    let label = action.label(lang);
    let custom_combo = state
        .config
        .custom_shortcuts
        .get(kind.id())
        .or_else(|| state.config.custom_shortcuts.get(action.key_id()))
        .and_then(|raw| KeyCombo::parse(raw));
    let combo_str = custom_combo
        .unwrap_or_else(|| shortcuts.get(action))
        .format_for_current_os();
    format!("{label} ({combo_str})")
}

/// Inline `@` Mention autocomplete dropdown (`@ALL` + room members + already-tagged checkmark).
fn render_mention_dropdown<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    query: &str,
    candidates: &'a [MentionCandidate],
    selected_index: usize,
) -> Element<'a, UiMessage> {
    let s = strings(lang);

    let match_count = candidates.len();
    let count_label = match lang {
        Language::Vi => format!("{match_count} gợi ý"),
        Language::Ja => format!("{match_count}件"),
        Language::En => {
            if match_count == 1 {
                "1 match".to_string()
            } else {
                format!("{match_count} matches")
            }
        }
    };

    let query_label = if query.is_empty() {
        "@".to_string()
    } else {
        format!("@{query}")
    };

    let header = row![
        icons::icon(icons::at_sign(), 13.0, p.accent_primary),
        container(
            text(query_label)
                .size(11.5)
                .font(theme::font_semibold())
                .color(p.tag_reply_fg)
                .shaping(text::Shaping::Advanced),
        )
        .padding([1, 6])
        .style(theme::reply_pill),
        container(
            text(count_label)
                .size(10.5)
                .font(theme::font_semibold())
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .padding([1, 6])
        .style(theme::muted_badge),
        space::horizontal(),
        text("↑↓ · Enter/Tab · Esc")
            .size(10.5)
            .color(p.text_muted),
        button(icons::icon(icons::close(), 12.0, p.text_muted))
            .padding([2, 3])
            .style(theme::ghost_button)
            .on_press(UiMessage::MentionDismiss),
    ]
    .spacing(6.0)
    .align_y(alignment::Vertical::Center);

    let mut rows_col = column![].spacing(2.0).width(Length::Fill);

    if candidates.is_empty() {
        let empty_msg = match lang {
            Language::Vi => "Không tìm thấy thành viên khớp",
            Language::Ja => "一致するメンバーが見つかりません",
            Language::En => "No matching members",
        };
        rows_col = rows_col.push(
            container(
                text(empty_msg)
                    .size(12.0)
                    .color(p.text_muted)
                    .shaping(text::Shaping::Advanced),
            )
            .width(Length::Fill)
            .padding([8, 8]),
        );
    }

    for (idx, cand) in candidates.iter().enumerate() {
        let is_selected = idx == selected_index;
        let left_badge: Element<'a, UiMessage> = match cand.account_id {
            None => container(
                text("TO ALL")
                    .size(10.0)
                    .font(theme::font_bold())
                    .color(p.tag_to_fg),
            )
            .padding([4, 6])
            .style(theme::to_pill)
            .into(),
            Some(aid) => {
                let resolved_av = state.resolve_account_avatar_url(aid);
                let av_url = if !cand.avatar_url.trim().is_empty() {
                    cand.avatar_url.as_str()
                } else {
                    resolved_av.as_str()
                };
                let name = resolve_best_sender_name(state, aid, &cand.name);
                render_avatar(state, av_url, aid, &name, 26.0)
            }
        };

        let display_name = match cand.account_id {
            None => s.mention_all_label.to_string(),
            Some(aid) => resolve_best_sender_name(state, aid, &cand.name),
        };

        let raw_cid = if !cand.chatwork_id.trim().is_empty() {
            cand.chatwork_id.trim().to_string()
        } else if let Some(aid) = cand.account_id {
            state
                .known_accounts
                .get(&aid)
                .map(|a| a.chatwork_id.trim().to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let clean_cid = raw_cid.trim_start_matches('@');

        let mut name_col = column![
            text(display_name)
                .size(12.5)
                .font(theme::font_semibold())
                .color(if is_selected {
                    p.accent_primary
                } else {
                    p.text_primary
                })
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(1.0)
        .width(Length::Fill);

        if !clean_cid.is_empty() {
            name_col = name_col.push(
                text(format!("@{clean_cid}"))
                    .size(10.5)
                    .color(p.text_muted)
                    .shaping(text::Shaping::Advanced),
            );
        }

        let mut item_row = row![left_badge, name_col]
            .spacing(8.0)
            .align_y(alignment::Vertical::Center)
            .width(Length::Fill);

        if cand.already_tagged {
            item_row = item_row.push(
                container(
                    row![
                        icons::icon(icons::check(), 11.0, p.tag_to_fg),
                        text(s.already_tagged)
                            .size(10.5)
                            .font(theme::font_semibold())
                            .color(p.tag_to_fg)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(3.0)
                    .align_y(alignment::Vertical::Center),
                )
                .padding([2, 6])
                .style(theme::to_pill),
            );
        }

        rows_col = rows_col.push(
            button(item_row)
                .width(Length::Fill)
                .padding([6, 8])
                .style(theme::mention_item_button(is_selected))
                .on_press(UiMessage::MentionConfirm(idx)),
        );
    }

    let list_scroll = scrollable(rows_col)
        .width(Length::Fill)
        .height(Length::Shrink)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable);

    let list_box = container(list_scroll)
        .width(Length::Fill)
        .max_height(224.0);

    container(
        column![header, rule::horizontal(1).style(theme::subtle_rule), list_box]
            .spacing(6.0)
            .width(Length::Fill),
    )
    .max_width(440.0)
    .padding([8, 10])
    .style(theme::popover_card)
    .into()
}

/// Chatwork Emoji/Emoticon picker popover with Recent emojis section.
pub(crate) fn render_emoji_picker<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let s = strings(lang);

    let header = row![
        icons::icon(icons::smile(), 14.0, p.accent_primary),
        text(s.emoji_picker)
            .size(13.0)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
        space::horizontal(),
        button(icons::icon(icons::close(), 13.0, p.text_muted))
            .padding([2, 4])
            .style(theme::ghost_button)
            .on_press(UiMessage::ToggleEmojiPicker),
    ]
    .spacing(6.0)
    .align_y(alignment::Vertical::Center);

    let mut body = column![].spacing(8.0).width(Length::Fill);

    // Recent emojis section (22px animated Chatwork GIFs with smooth Unicode fallback)
    if !state.composer.emoji_picker_recents.is_empty() {
        let recent_btns: Vec<Element<'a, UiMessage>> = state
            .composer
            .emoji_picker_recents
            .iter()
            .take(16)
            .map(|code| {
                let (emoji, label) = CHATWORK_EMOTICONS
                    .iter()
                    .find(|d| d.code == code)
                    .map(|d| (d.emoji, format!("{}  {}", d.label, d.code)))
                    .unwrap_or((code.as_str(), code.clone()));

                let btn = button(render_animated_emoticon_icon(state, code, emoji, 22.0))
                    .padding([4, 5])
                    .style(theme::hover_action_button)
                    .on_press(UiMessage::InsertEmoticon(code.clone()));

                styled_tooltip(btn, label, tooltip::Position::Top)
            })
            .collect();

        body = body.push(
            column![
                text(s.recent_emojis)
                    .size(11.0)
                    .font(theme::font_semibold())
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
                row(recent_btns)
                    .spacing(3.0)
                    .wrap()
                    .vertical_spacing(3.0),
            ]
            .spacing(4.0),
        );
        body = body.push(rule::horizontal(1).style(theme::subtle_rule));
    }

    // All 50 official Chatwork emoticons (22px animated GIFs with smooth Unicode fallback)
    let all_btns: Vec<Element<'a, UiMessage>> = CHATWORK_EMOTICONS
        .iter()
        .map(|def| {
            let btn = button(render_animated_emoticon_icon(state, def.code, def.emoji, 22.0))
                .padding([4, 5])
                .style(theme::hover_action_button)
                .on_press(UiMessage::InsertEmoticon(def.code.to_string()));

            styled_tooltip(
                btn,
                format!("{}  {}", def.label, def.code),
                tooltip::Position::Top,
            )
        })
        .collect();

    body = body.push(
        column![
            text(s.common_emojis)
                .size(11.0)
                .font(theme::font_semibold())
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
            row(all_btns)
                .spacing(3.0)
                .wrap()
                .vertical_spacing(3.0),
        ]
        .spacing(4.0),
    );

    let scroll_body = container(
        scrollable(body)
            .width(Length::Fill)
            .height(Length::Shrink)
            .direction(theme::thin_scrollbar())
            .style(theme::thin_scrollable),
    )
    .max_height(210.0);

    container(
        column![header, rule::horizontal(1).style(theme::subtle_rule), scroll_body]
            .spacing(6.0)
            .width(Length::Fill),
    )
    .max_width(410.0)
    .padding([8, 10])
    .style(theme::popover_card)
    .into()
}

/// Chatwork `TO` member picker popover (`TO ALL` + room members + already-tagged indicators).
pub(crate) fn render_to_picker<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    room: &'a RoomItem,
    draft_text: &str,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let tagged_ids: HashSet<u64> = extract_tagged_member_ids(draft_text);
    let has_toall = draft_text.to_ascii_lowercase().contains("[toall]");

    let header = row![
        container(
            text("TO")
                .size(10.5)
                .font(theme::font_bold())
                .color(p.tag_to_fg),
        )
        .padding([2, 6])
        .style(theme::to_pill),
        text(s.room_members)
            .size(12.5)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
        space::horizontal(),
        button(icons::icon(icons::close(), 13.0, p.text_muted))
            .padding([2, 4])
            .style(theme::ghost_button)
            .on_press(UiMessage::ToggleToPicker),
    ]
    .spacing(6.0)
    .align_y(alignment::Vertical::Center);

    let mut list_col = column![].spacing(2.0).width(Length::Fill);

    // Pinned TO ALL entry
    let mut toall_row = row![
        container(
            text("ALL")
                .size(10.0)
                .font(theme::font_bold())
                .color(p.tag_to_fg),
        )
        .padding([3, 6])
        .style(theme::to_pill),
        text(s.mention_all_label)
            .size(12.5)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
        space::horizontal(),
    ]
    .spacing(8.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    if has_toall {
        toall_row = toall_row.push(icons::icon(icons::check(), 13.0, p.tag_to_fg));
    }

    list_col = list_col.push(
        button(toall_row)
            .width(Length::Fill)
            .padding([6, 8])
            .style(theme::mention_item_button(false))
            .on_press(UiMessage::InsertToMention {
                account_id: None,
                name: "ALL".to_string(),
            }),
    );

    list_col = list_col.push(rule::horizontal(1).style(theme::subtle_rule));

    let mut members = room_mention_members(state, room);
    members.sort_by_key(|(_, name, _, _)| name.to_lowercase());

    for (aid, name, _, av) in members {
        let already = tagged_ids.contains(&aid);
        let mut m_row = row![
            render_avatar(state, &av, aid, &name, 24.0),
            text(name.clone())
                .size(12.5)
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            space::horizontal(),
        ]
        .spacing(8.0)
        .align_y(alignment::Vertical::Center)
        .width(Length::Fill);

        if already {
            m_row = m_row.push(
                container(
                    row![
                        icons::icon(icons::check(), 11.0, p.tag_to_fg),
                        text(s.already_tagged)
                            .size(10.5)
                            .font(theme::font_semibold())
                            .color(p.tag_to_fg)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(3.0)
                    .align_y(alignment::Vertical::Center),
                )
                .padding([2, 6])
                .style(theme::to_pill),
            );
        }

        list_col = list_col.push(
            button(m_row)
                .width(Length::Fill)
                .padding([5, 8])
                .style(theme::mention_item_button(false))
                .on_press(UiMessage::InsertToMention {
                    account_id: Some(aid),
                    name,
                }),
        );
    }

    let scroll_list = container(
        scrollable(list_col)
            .width(Length::Fill)
            .height(Length::Shrink)
            .direction(theme::thin_scrollbar())
            .style(theme::thin_scrollable),
    )
    .max_height(220.0);

    container(
        column![header, rule::horizontal(1).style(theme::subtle_rule), scroll_list]
            .spacing(6.0)
            .width(Length::Fill),
    )
    .max_width(360.0)
    .padding([8, 10])
    .style(theme::popover_card)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_in_a_user_and_bot_room_only_suggest_the_bot() {
        use crate::ui::state::{ContactItem, RoomType, UserProfile};

        let mut state = NativeAppState::new(crate::config::AppConfig::default());
        state.my_profile = Some(UserProfile { account_id: 1, ..UserProfile::default() });
        state.contacts = vec![
            ContactItem { account_id: 2, name: "Room bot".into(), ..ContactItem::default() },
            ContactItem { account_id: 3, name: "Outside contact".into(), ..ContactItem::default() },
        ];
        let mut room = RoomItem {
            room_id: 7,
            room_type: RoomType::Group,
            member_ids: vec![1, 2],
            ..RoomItem::default()
        };
        let members = room_mention_members(&state, &room);
        let candidates = crate::domain::mention::filter_mention_candidates_with_ids(&members, "", "@", 1);
        assert_eq!(candidates.iter().filter_map(|candidate| candidate.account_id).collect::<Vec<_>>(), vec![2]);
        assert_eq!(members[0].1, "Room bot");

        room.member_ids.truncate(1);
        assert!(room_mention_members(&state, &room).is_empty());
    }

    #[test]
    fn composer_preserves_full_vietnamese_key_payload_and_ignores_ime_enter() {
        let mut key_press = text_editor::KeyPress {
            key: keyboard::Key::Character("tiếng Việt".into()),
            modified_key: keyboard::Key::Character("tiếng Việt".into()),
            physical_key: keyboard::key::Physical::Unidentified(key::NativeCode::Unidentified),
            modifiers: keyboard::Modifiers::empty(),
            text: Some("tiếng Việt".into()),
            status: text_editor::Status::Focused { is_hovered: false },
        };
        let binding = handle_composer_key_binding(
            key_press.clone(), false, true, false, false, 0, false, false,
        );
        let Some(text_editor::Binding::Custom(UiMessage::ComposerAction(
            text_editor::Action::Edit(text_editor::Edit::Paste(text)),
        ))) = binding else {
            panic!("expected the complete key payload");
        };
        assert_eq!(text.as_str(), "tiếng Việt");
        key_press.key = keyboard::Key::Named(key::Named::Enter);
        key_press.modified_key = key_press.key.clone();
        key_press.text = None;
        assert!(
            handle_composer_key_binding(key_press, true, true, true, true, 0, false, false)
                .is_none()
        );
    }

    #[test]
    fn composer_toolbar_mode_thresholds_never_clip_send_button() {
        assert_eq!(composer_toolbar_mode(900.0), ComposerToolbarMode::Wide);
        assert_eq!(composer_toolbar_mode(680.0), ComposerToolbarMode::Wide);
        assert_eq!(composer_toolbar_mode(679.5), ComposerToolbarMode::Compact);
        assert_eq!(composer_toolbar_mode(520.0), ComposerToolbarMode::Compact);
        assert_eq!(composer_toolbar_mode(480.0), ComposerToolbarMode::Compact);
        assert_eq!(composer_toolbar_mode(479.0), ComposerToolbarMode::Stacked);
        assert_eq!(composer_toolbar_mode(400.0), ComposerToolbarMode::Stacked);
        assert_eq!(composer_toolbar_mode(320.0), ComposerToolbarMode::Stacked);

        // Chatwork Web 100% (Maruni) toolbar icon tint vs non-Web fallback
        let light_p = theme::palette(false);
        let dark_p = theme::palette(true);
        assert_eq!(
            composer_toolbar_icon_color(&light_p, true),
            theme::hex(0x2A477F)
        );
        assert_eq!(
            composer_toolbar_icon_color(&dark_p, true),
            theme::hex(0x86A9BB)
        );
        assert_eq!(
            composer_toolbar_icon_color(&light_p, false),
            light_p.text_secondary
        );
    }

    #[test]
    fn expanded_editor_fills_height_without_dead_bottom_space_and_compact_stays_bounded() {
        // Expanded mode (normal & short windows): fills 100% of available height with crisp bottom pad
        let exp_normal = composer_editor_height_spec(true, false, 88.0);
        assert_eq!(exp_normal.height, Length::Fill);
        assert_eq!(exp_normal.min_height, 0.0);
        assert!(exp_normal.max_height.is_infinite());
        assert_eq!(exp_normal.bottom_pad, 8.0);

        let exp_short = composer_editor_height_spec(true, true, 88.0);
        assert_eq!(exp_short.height, Length::Fill);
        assert_eq!(exp_short.min_height, 0.0);
        assert!(exp_short.max_height.is_infinite());
        assert_eq!(exp_short.bottom_pad, 6.0);

        // Compact mode (normal & short windows): Shrink bounded to [base_min_h, compact_max_h]
        let cmp_normal = composer_editor_height_spec(false, false, 88.0);
        assert_eq!(cmp_normal.height, Length::Shrink);
        let pad_y = f32::from(cmp_normal.padding[0]) * 2.0;
        assert_eq!(cmp_normal.min_height + pad_y, 88.0);
        assert_eq!(cmp_normal.max_height + pad_y, 180.0);
        assert_eq!(cmp_normal.outer_max_height, 180.0);

        let cmp_short = composer_editor_height_spec(false, true, 88.0);
        assert_eq!(cmp_short.height, Length::Shrink);
        assert_eq!(cmp_short.min_height + pad_y, 56.0);
        assert_eq!(cmp_short.max_height + pad_y, 132.0);
        assert_eq!(cmp_short.outer_max_height, 132.0);
    }
}
