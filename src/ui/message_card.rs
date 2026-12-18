//! 100% Original Web Chatwork (`www.chatwork.com`) message row & recursive BBCode AST
//! renderer with real inline media previews (Iced 0.14).
//!
//! Design & performance guarantees:
//! - Authentic full-width left-aligned Web Chatwork rows for ALL messages (both mine and others),
//!   with 36px left avatar (grouped for consecutive same-sender messages), bold sender name +
//!   right-aligned `HH:MM` timestamp, full-width borderless message body, iconic full-row green
//!   mention tint + 3px left accent stripe, crisp 1px `#E6E9EE`/`#252B33` bottom separator, and
//!   top-right floating hover action toolbar.
//! - Uses `ChatMessage::parsed_nodes` and `ChatMessage::is_pure_system` pre-parsed once on
//!   load/edit (ZERO regex BBCode parsing during `view()`).
//! - Builds the floating hover action toolbar ONLY for the single hovered/picker-open row
//!   (never wraps all 35+ rows in `iced::widget::hover(...)` with hidden widget trees).

use std::borrow::Cow;
use std::collections::HashSet;

use chrono::{Local, TimeZone, Timelike};
use iced::alignment;
use iced::border::{self, Border};
use iced::keyboard::{self, key};
use iced::widget::{
    button, column, container, image, mouse_area, opaque, rich_text, row, rule, scrollable, space,
    span, stack, text, text_editor, tooltip,
};
use iced::{Background, Color, ContentFit, Element, Font, Length, Padding, Theme};

use crate::config::AppLanguage;
use crate::domain::bbcode::{
    lookup_dtext, parse_bbcode, reaction_emoji, to_plain_text, BbNode,
};
use crate::domain::i18n::{strings, Language, LanguageSetting};
use crate::ui::icons;
use crate::ui::state::{
    ChatMessage, FileCategory, FileItem, InlineTranslation, NativeAppState, ReactionItem,
    UiMessage, ALL_REACTIONS, QUICK_REACTIONS,
};
use crate::ui::theme::{self, ChatworkPalette};

// =============================================================================
// Shared UI Helpers (reused by timeline, composer, room_info)
// =============================================================================

/// Resolve the active i18n [`Language`] from `NativeAppState`.
pub(crate) fn resolved_lang(state: &NativeAppState) -> Language {
    let setting = match state.config.language {
        AppLanguage::Auto => LanguageSetting::Auto,
        AppLanguage::Vi => LanguageSetting::Vi,
        AppLanguage::En => LanguageSetting::En,
        AppLanguage::Ja => LanguageSetting::Ja,
    };
    Language::resolve(setting, state.config.local_language.as_deref())
}

/// Format a Unix timestamp (seconds) as `HH:MM` in local time.
pub(crate) fn format_timestamp_hm(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.format("%H:%M").to_string())
        .unwrap_or_default()
}

/// Format a Unix timestamp (seconds) as `YYYY/MM/DD HH:MM` in local time.
pub(crate) fn format_timestamp_full(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.format("%Y/%m/%d %H:%M").to_string())
        .unwrap_or_default()
}

/// Format a byte count into human-readable file size (`B`, `KB`, `MB`, `GB`).
pub(crate) fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if bytes == 0 {
        "0 B".to_string()
    } else if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Render a styled Chatwork tooltip around `content`.
pub(crate) fn styled_tooltip<'a>(
    content: impl Into<Element<'a, UiMessage>>,
    label: impl Into<String>,
    position: tooltip::Position,
) -> Element<'a, UiMessage> {
    let tip = container(
        text(label.into())
            .size(12.0)
            .font(theme::active_ui_font())
            .shaping(text::Shaping::Advanced),
    )
    .padding([4, 8])
    .style(theme::tooltip_box);

    tooltip(content, tip, position).gap(4.0).into()
}

/// Render a circular avatar using the cached [`image::Handle`] if available,
/// or a crisp deterministic-color initials fallback circle.
pub(crate) fn render_avatar<'a>(
    state: &'a NativeAppState,
    avatar_url: &str,
    fallback_id: u64,
    fallback_name: &str,
    size: f32,
) -> Element<'a, UiMessage> {
    if let Some(handle) = state.media_handle(avatar_url) {
        return image(handle.clone())
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .content_fit(ContentFit::Cover)
            .filter_method(image::FilterMethod::Linear)
            .into();
    }

    let bg = theme::avatar_color(fallback_id);
    let letters = theme::initials(fallback_name);
    let font_size = (size * 0.38).round().clamp(9.0, 16.0);

    container(
        text(letters)
            .size(font_size)
            .font(theme::font_semibold())
            .color(theme::contrast_text_for(bg))
            .shaping(text::Shaping::Advanced),
    )
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .center_x(Length::Fixed(size))
    .center_y(Length::Fixed(size))
    .style(theme::avatar_circle(bg))
    .into()
}

/// Resolve best display name for an account (prefers hydrated `known_accounts` over
/// placeholder `"User #..."` strings).
pub(crate) fn resolve_best_sender_name(
    state: &NativeAppState,
    account_id: u64,
    raw_name: &str,
) -> String {
    let trimmed = raw_name.trim();
    if !trimmed.is_empty() && !trimmed.starts_with("User #") {
        return trimmed.to_string();
    }
    let resolved = state.resolve_account_name(account_id);
    if !resolved.starts_with("User #") || trimmed.is_empty() {
        resolved
    } else {
        trimmed.to_string()
    }
}

/// Zero-allocation mention check directly on pre-parsed `BbNode` AST (no regex parsing in `view()`).
pub(crate) fn parsed_nodes_mention_user(nodes: &[BbNode], my_id: u64) -> bool {
    if my_id == 0 {
        return false;
    }
    for node in nodes {
        match node {
            BbNode::ToAll => return true,
            BbNode::To { account_id } if *account_id == my_id => return true,
            BbNode::Reply { account_id, .. } if *account_id == my_id => return true,
            BbNode::Info { title, body } => {
                if title
                    .as_ref()
                    .is_some_and(|t| parsed_nodes_mention_user(t, my_id))
                    || parsed_nodes_mention_user(body, my_id)
                {
                    return true;
                }
            }
            BbNode::Quote { body, .. } => {
                if parsed_nodes_mention_user(body, my_id) {
                    return true;
                }
            }
            BbNode::Task {
                assignee_ids,
                body,
                ..
            } => {
                if assignee_ids.contains(&my_id) || parsed_nodes_mention_user(body, my_id) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn is_image_filename(filename: &str) -> bool {
    let lower = filename.trim().to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".gif")
        || lower.ends_with(".webp")
        || lower.ends_with(".bmp")
        || lower.ends_with(".svg")
        || lower.ends_with(".avif")
        || lower.ends_with(".ico")
}

pub(crate) fn is_file_image(filename: &str, file_meta: Option<&FileItem>) -> bool {
    if is_image_filename(filename) {
        return true;
    }
    if let Some(meta) = file_meta {
        if meta.category == FileCategory::Images
            || meta.mime_type.to_ascii_lowercase().starts_with("image/")
            || is_image_filename(&meta.filename)
        {
            return true;
        }
    }
    false
}

fn is_file_media_loading(
    state: &NativeAppState,
    file_id: u64,
    file_meta: Option<&FileItem>,
) -> bool {
    if state.is_media_loading(&format!("file:{file_id}"))
        || state.is_media_loading(&format!("thumb:{file_id}"))
    {
        return true;
    }
    if let Some(meta) = file_meta {
        if let Some(url) = meta.thumbnail_url.as_deref() {
            if state.is_media_loading(url) {
                return true;
            }
        }
        if let Some(url) = meta.download_url.as_deref() {
            if state.is_media_loading(url) {
                return true;
            }
        }
    }
    false
}

// =============================================================================
// Original Chatwork Web Message Row View (100% www.chatwork.com Light & Dark)
// =============================================================================

/// Render a single authentic Web Chatwork full-width left-aligned timeline message row:
/// - **All messages** (both mine and others): full-width left-aligned row separated by a crisp
///   subtle `1px` bottom hairline (`#E6E9EE` Light / `#252B33` Dark).
/// - **Left avatar gutter (`36px`, `30px` compact)**: circular avatar on first message of a
///   sender group; clean spacer (or faint `HH:MM` on hover) for consecutive grouped messages.
/// - **Full-width content column**: bold sender name + `(Edited)` + bookmark star on the left,
///   crisp right-aligned `HH:MM` timestamp on the right, full-width borderless message body,
///   left-aligned reactions bar, and top-right floating hover action toolbar (built ONLY for the
///   single hovered/picker-open row).
/// - **Mentioning me**: iconic Chatwork Web full-row soft green tint (`#EDF7ED` / `#1B2E22`) with
///   a 3px left green accent bar.
/// - **Pure system notices**: cleanly centered pill.
pub fn view<'a>(
    state: &'a NativeAppState,
    msg: &'a ChatMessage,
    grouped: bool,
) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let lang = resolved_lang(state);
    let s = strings(lang);
    let compact = state.config.compact_mode;

    // Zero-parse fast path: borrow pre-parsed AST directly from `ChatMessage::parsed_nodes`.
    // Only falls back to `parse_bbcode` if a synthetic/uninitialized message left it empty.
    let parsed_nodes: Cow<'a, [BbNode]> = if msg.is_deleted {
        Cow::Borrowed(&[])
    } else if !msg.parsed_nodes.is_empty() || msg.body.trim().is_empty() {
        Cow::Borrowed(msg.parsed_nodes.as_slice())
    } else {
        Cow::Owned(parse_bbcode(&msg.body))
    };

    // Pure system notices stay cleanly centered in the timeline
    if !msg.is_deleted && msg.is_pure_system && msg.file_attachments.is_empty() {
        return render_centered_system_notice(state, &p, lang, msg, &parsed_nodes);
    }

    let my_id = state.my_account_id();
    let is_me = my_id != 0 && msg.account_id == my_id;
    let is_hovered = state.hovered_message_id.as_deref() == Some(msg.message_id.as_str());
    let is_highlighted = state.highlighted_message_id.as_deref() == Some(msg.message_id.as_str());
    let is_reaction_picker_open =
        state.reaction_picker_message_id.as_deref() == Some(msg.message_id.as_str());
    let is_text_selecting =
        !msg.is_deleted && state.text_select_message_id.as_deref() == Some(msg.message_id.as_str());
    let is_mention = !msg.is_deleted
        && !is_me
        && (msg.mentions_me || parsed_nodes_mention_user(&parsed_nodes, my_id));

    let sender_name = resolve_best_sender_name(state, msg.account_id, &msg.sender_name);
    let resolved_avatar = state.resolve_account_avatar_url(msg.account_id);
    let avatar_url = if !msg.sender_avatar_url.trim().is_empty() {
        msg.sender_avatar_url.as_str()
    } else {
        resolved_avatar.as_str()
    };

    let avatar_size = if compact { 30.0 } else { 36.0 };
    let row_gap = if compact { 10.0 } else { 12.0 };
    let time_hm = format_timestamp_hm(msg.send_time);

    // Left avatar gutter (always on LEFT, matching www.chatwork.com).
    // Constant 20px minimum height on grouped rows guarantees every 1-line row
    // clears the top-right hover action bar without clipping or hover height jitter.
    const GROUPED_GUTTER_MIN_HEIGHT: f32 = 20.0;
    let avatar_col: Element<'a, UiMessage> = if !grouped {
        let av = render_avatar(state, avatar_url, msg.account_id, &sender_name, avatar_size);
        if msg.account_id > 0 {
            button(av)
                .padding(0)
                .style(theme::ghost_button)
                .on_press(UiMessage::OpenMemberActionModal {
                    account_id: msg.account_id,
                    room_id: Some(msg.room_id),
                })
                .into()
        } else {
            av
        }
    } else if is_hovered && !time_hm.is_empty() {
        container(
            text(time_hm.clone())
                .size(10.0)
                .font(theme::active_ui_font())
                .color(p.text_muted),
        )
            .width(Length::Fixed(avatar_size))
            .height(Length::Fixed(GROUPED_GUTTER_MIN_HEIGHT))
            .align_x(alignment::Horizontal::Right)
            .padding(Padding {
                top: 3.0,
                right: 2.0,
                bottom: 0.0,
                left: 0.0,
            })
            .into()
    } else {
        space()
            .width(Length::Fixed(avatar_size))
            .height(Length::Fixed(GROUPED_GUTTER_MIN_HEIGHT))
            .into()
    };

    // Full-width content column (Header + Borderless Body + Extra Attachments + Translation + Reactions)
    let mut content_col = column![]
        .spacing(if compact { 3.0 } else { 5.0 })
        .width(Length::Fill);

    let show_hover_bar =
        !msg.is_deleted && !is_text_selecting && (is_hovered || is_reaction_picker_open);

    let web_ui = theme::is_chatwork_web_ui_mode();

    // Header row: Bold Sender Name (+ Org Name in Web UI mode) + (Edited) + Bookmark on LEFT;
    // crisp HH:MM timestamp on RIGHT (hidden while the top-right floating hover bar occupies that corner!)
    if !grouped {
        let sender_color = sender_display_name_color(&p, is_me, web_ui);
        let sender_name_text = text(sender_name.clone())
            .size(13.0)
            .font(if web_ui {
                theme::font_bold()
            } else {
                theme::font_semibold()
            })
            .color(sender_color)
            .shaping(text::Shaping::Advanced);
        let sender_name_el: Element<'a, UiMessage> = if msg.account_id > 0 {
            button(sender_name_text)
                .padding([1, 4])
                .style(theme::ghost_button)
                .on_press(UiMessage::OpenMemberActionModal {
                    account_id: msg.account_id,
                    room_id: Some(msg.room_id),
                })
                .into()
        } else {
            sender_name_text.into()
        };

        let mut meta_row = row![sender_name_el]
            .spacing(6.0)
            .align_y(alignment::Vertical::Center)
            .width(Length::Fill);

        if web_ui && msg.account_id > 0 {
            let sender_org = resolve_account_info(state, msg.account_id, msg.room_id)
                .organization_name;
            if !sender_org.trim().is_empty() {
                meta_row = meta_row.push(
                    text(sender_org)
                        .size(11.0)
                        .font(theme::active_ui_font())
                        .color(sender_color)
                        .shaping(text::Shaping::Advanced),
                );
            }
        }

        if msg.is_edited {
            meta_row = meta_row.push(
                text(format!("({})", s.edited_label))
                    .size(11.0)
                    .font(theme::active_ui_font())
                    .color(p.text_muted)
                    .shaping(text::Shaping::Advanced),
            );
        }

        if msg.is_bookmarked {
            meta_row = meta_row.push(
                button(icons::icon(icons::bookmark_filled(), 13.0, p.warning))
                    .padding([1, 3])
                    .style(theme::ghost_button)
                    .on_press(UiMessage::ToggleBookmark {
                        room_id: msg.room_id,
                        message_id: msg.message_id.clone(),
                    }),
            );
        }

        meta_row = meta_row.push(space::horizontal());

        if !show_hover_bar && !time_hm.is_empty() {
            meta_row = meta_row.push(
                text(time_hm)
                    .size(12.0)
                    .font(theme::active_ui_font())
                    .color(p.text_secondary),
            );
        }

        content_col = content_col.push(meta_row);
    }

    // Message Body (full-width, NO bubble box around normal messages — 1:1 original Chatwork Web)
    let translation = state.message_translations.get(&msg.message_id);
    if msg.is_deleted {
        content_col = content_col.push(
            text(s.deleted_message)
                .size(13.0)
                .font(theme::active_ui_font())
                .color(p.text_muted)
                .shaping(text::Shaping::Advanced),
        );
    } else if is_text_selecting {
        content_col = content_col.push(render_text_select_panel(state, &p, lang));
    } else {
        let hide_original = state.full_page_translate.active
            && state.full_page_translate.hide_original
            && translation.is_some_and(|t| {
                !t.loading && t.error.is_none() && !t.translated_text.trim().is_empty()
            });

        let body_el: Option<Element<'a, UiMessage>> = if hide_original {
            // Preserve [code] blocks even when "Hide original" is enabled (parity with src/ui.css)
            let code_nodes: Vec<BbNode> = collect_code_nodes(&parsed_nodes);
            if code_nodes.is_empty() {
                None
            } else {
                Some(render_bbcode_nodes(state, &code_nodes, msg.room_id))
            }
        } else {
            Some(render_bbcode_nodes(state, &parsed_nodes, msg.room_id))
        };

        if let Some(el) = body_el {
            let selectable_plain =
                flatten_parsed_nodes_plain(state, &parsed_nodes, msg.room_id, lang);
            let select_text = if selectable_plain.trim().is_empty() {
                msg.body.clone()
            } else {
                selectable_plain
            };
            content_col = content_col.push(
                mouse_area(el)
                    .on_double_click(UiMessage::StartMessageTextSelect {
                        room_id: msg.room_id,
                        message_id: msg.message_id.clone(),
                        text: select_text.clone(),
                    })
                    .on_right_press(UiMessage::StartMessageTextSelect {
                        room_id: msg.room_id,
                        message_id: msg.message_id.clone(),
                        text: select_text,
                    }),
            );
        }

        // Render structured file_attachments that weren't already rendered via [download:id]/[preview]
        if !msg.file_attachments.is_empty() {
            let rendered_file_ids = collect_download_file_ids(&parsed_nodes);
            let extra_files: Vec<&FileItem> = msg
                .file_attachments
                .iter()
                .filter(|f| !rendered_file_ids.contains(&f.file_id))
                .collect();
            for file in extra_files {
                if is_file_image(&file.filename, Some(file))
                    || state.file_preview_handle(file.file_id, msg.room_id).is_some()
                {
                    content_col = content_col.push(render_media_card(
                        state,
                        &p,
                        lang,
                        msg.room_id,
                        file.file_id,
                        Some(&file.filename),
                        None,
                        Some(file),
                    ));
                } else {
                    content_col = content_col.push(render_attachment_card(
                        state,
                        &p,
                        msg.room_id,
                        file.file_id,
                        &file.filename,
                        Some(file),
                    ));
                }
            }
        }
    }

    // Inline THK Vietnamese Translation Card directly under message body
    if let Some(tr) = translation {
        content_col = content_col.push(render_inline_translation_card(&p, lang, msg, tr));
    }

    // Reactions Pills Bar (left-aligned below message body; suppressed on deleted messages)
    if should_show_reaction_bar(msg) {
        content_col = content_col.push(render_reaction_bar(
            state,
            &p,
            msg,
            alignment::Horizontal::Left,
        ));
    }

    // Extended Reaction Picker Popover (when toggled open for this message)
    if is_reaction_picker_open && !msg.is_deleted {
        content_col = content_col.push(render_extended_reaction_picker(state, &p, lang, msg));
    }

    let row_body = row![avatar_col, content_col]
        .spacing(row_gap)
        .align_y(alignment::Vertical::Top)
        .width(Length::Fill);

    let (top_pad, bottom_pad, hover_bar_top_pad) = message_row_vertical_layout(grouped, compact);

    let styled_row = container(row_body)
        .width(Length::Fill)
        .padding(Padding {
            top: top_pad,
            right: 18.0,
            bottom: bottom_pad,
            left: 18.0,
        })
        .style(theme::message_row(is_mention, is_highlighted, is_hovered));

    // Mention / jump highlight accent stripe:
    // - Chatwork Web 100% (Maruni) mode: 4px teal stripe on the RIGHT edge (1:1 www.chatwork.com)
    // - All other themes: 3px left accent stripe
    let row_with_accent: Element<'a, UiMessage> = if is_mention || is_highlighted {
        let accent_color = message_left_stripe_color(&p, is_highlighted, web_ui);
        let stripe_width = if web_ui { 4.0 } else { 3.0 };
        let stripe = container(space().width(Length::Fixed(stripe_width)).height(Length::Fill))
            .width(Length::Fixed(stripe_width))
            .height(Length::Fill)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(accent_color)),
                ..container::Style::default()
            });
        let positioned_stripe: Element<'a, UiMessage> = if web_ui {
            container(stripe)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(alignment::Horizontal::Right)
                .into()
        } else {
            stripe.into()
        };
        stack![styled_row, positioned_stripe].into()
    } else {
        styled_row.into()
    };

    // Seamless timeline canvas in Chatwork Web 100% mode (no visible bottom hairline; hover card border separates);
    // crisp 1px bottom hairline on all other themes.
    let base_row = if let Some(sep_color) = message_row_hairline_color(&p, web_ui) {
        let bottom_sep = container(space().height(Length::Fixed(1.0)))
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(sep_color)),
                ..container::Style::default()
            });
        column![row_with_accent, bottom_sep].width(Length::Fill)
    } else {
        column![row_with_accent].width(Length::Fill)
    };

    // Only mount the top-right floating hover action toolbar for the SINGLE active hovered /
    // picker-open row (eliminates ~2,650 hidden buttons/icons/tooltips per frame across timeline!).
    //
    // CRITICAL Iced 0.14 detail: `mouse_area` wraps OUTSIDE `stack![base_row, positioned_bar]`
    // so (1) its `tree::State` stays stable when `is_hovered` toggles, and (2) moving onto
    // `opaque(floating_bar)` does NOT levitate the cursor away from `MouseArea` (zero flicker!).
    // `on_exit` is owned by the enclosing timeline list column so upward moves between adjacent
    // rows never clobber the newly entered row's hover state.
    let inner: Element<'a, UiMessage> = if show_hover_bar {
        let floating_bar = render_hover_action_toolbar(
            state,
            &p,
            lang,
            msg,
            &sender_name,
            is_me,
            is_reaction_picker_open,
            state.config.ai.enabled,
        );

        let positioned_bar = container(opaque(floating_bar))
            .width(Length::Fill)
            .align_x(alignment::Horizontal::Right)
            .padding(Padding {
                top: hover_bar_top_pad,
                right: 16.0,
                bottom: 0.0,
                left: 0.0,
            });

        stack![base_row, positioned_bar].into()
    } else {
        base_row.into()
    };

    let enter_msg = if msg.is_deleted {
        UiMessage::MessageHovered(None)
    } else {
        UiMessage::MessageHovered(Some(msg.message_id.clone()))
    };

    mouse_area(inner).on_enter(enter_msg).into()
}

/// Zero-regex plain-text flattener directly over pre-parsed `BbNode` AST (used for drag-select).
pub(crate) fn flatten_parsed_nodes_plain(
    state: &NativeAppState,
    nodes: &[BbNode],
    room_id: u64,
    lang: Language,
) -> String {
    let mut out = String::new();
    flatten_parsed_nodes_into(state, nodes, room_id, lang, &mut out);
    out.trim().to_string()
}

fn flatten_parsed_nodes_into(
    state: &NativeAppState,
    nodes: &[BbNode],
    room_id: u64,
    lang: Language,
    out: &mut String,
) {
    for (idx, node) in nodes.iter().enumerate() {
        match node {
            BbNode::Text(t) => out.push_str(t),
            BbNode::LineBreak => out.push('\n'),
            BbNode::Link { url } => out.push_str(url),
            BbNode::To { account_id } => {
                let info = resolve_account_info(state, *account_id, room_id);
                if next_node_supplies_name(nodes.get(idx + 1), *account_id, &info.name) {
                    out.push_str("TO ");
                } else {
                    out.push_str("TO ");
                    out.push_str(&info.name);
                    out.push(' ');
                }
            }
            BbNode::ToAll => out.push_str("TO ALL "),
            BbNode::Reply { account_id, .. } => {
                let info = resolve_account_info(state, *account_id, room_id);
                if next_node_supplies_name(nodes.get(idx + 1), *account_id, &info.name) {
                    out.push_str("RE ");
                } else {
                    out.push_str("RE ");
                    out.push_str(&info.name);
                    out.push(' ');
                }
            }
            BbNode::Picon {
                account_id,
                with_name,
            } => {
                if *with_name {
                    let info = resolve_account_info(state, *account_id, room_id);
                    out.push_str(&info.name);
                }
            }
            BbNode::Pname { account_id } => {
                let info = resolve_account_info(state, *account_id, room_id);
                out.push_str(&info.name);
            }
            BbNode::Emoticon { emoji, .. } => out.push_str(emoji),
            BbNode::Code { content } => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(content);
                if !content.ends_with('\n') {
                    out.push('\n');
                }
            }
            BbNode::Info { title, body } => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                if let Some(title_nodes) = title {
                    flatten_parsed_nodes_into(state, title_nodes, room_id, lang, out);
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
                flatten_parsed_nodes_into(state, body, room_id, lang, out);
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            BbNode::Quote { body, .. } | BbNode::Task { body, .. } => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                flatten_parsed_nodes_into(state, body, room_id, lang, out);
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            BbNode::Hr => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("---\n");
            }
            BbNode::Download { filename, .. } => {
                if !filename.trim().is_empty() {
                    out.push_str(filename);
                }
            }
            BbNode::Preview { .. } => {}
            BbNode::SystemText { key } => {
                out.push_str(&lookup_dtext(key, lang.code()));
            }
            BbNode::Deleted => {
                out.push_str(strings(lang).deleted_message);
            }
        }
    }
}

/// Strictly read-only key bindings for in-place drag-select message `text_editor`:
/// permits navigation, selection, `Ctrl/Cmd+A`, routes `Ctrl/Cmd+C` -> `CopySelectedMessageText`
/// and `Escape` -> `ClearMessageTextSelect`, and blocks all text edits.
fn handle_readonly_select_key_binding(
    key_press: text_editor::KeyPress,
) -> Option<text_editor::Binding<UiMessage>> {
    if !matches!(key_press.status, text_editor::Status::Focused { .. }) {
        return None;
    }
    if matches!(
        key_press.key.as_ref(),
        keyboard::Key::Named(key::Named::Escape)
    ) {
        return Some(text_editor::Binding::Custom(
            UiMessage::ClearMessageTextSelect,
        ));
    }
    match text_editor::Binding::<UiMessage>::from_key_press(key_press)? {
        text_editor::Binding::Copy => Some(text_editor::Binding::Custom(
            UiMessage::CopySelectedMessageText,
        )),
        b @ (text_editor::Binding::Move(_)
        | text_editor::Binding::Select(_)
        | text_editor::Binding::SelectWord
        | text_editor::Binding::SelectLine
        | text_editor::Binding::SelectAll
        | text_editor::Binding::Unfocus) => Some(b),
        _ => None,
    }
}

/// In-place read-only drag-select panel: Floating Selection Toolbar (`Copy`, `Dịch`,
/// `Dịch tại chỗ`, `Chọn tất cả`, `×`) directly above the read-only `text_editor`.
pub(crate) fn render_text_select_panel<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let selected_chars = state.text_select_snippet.chars().count();
    let has_selection = selected_chars > 0;

    let indicator: Element<'a, UiMessage> = if has_selection {
        let label = match lang {
            Language::Vi => format!("Đã chọn {selected_chars} ký tự"),
            Language::Ja => format!("{selected_chars}文字選択中"),
            Language::En => format!("{selected_chars} chars selected"),
        };
        let accent_bg = p.accent_primary;
        let accent_fg = p.text_on_accent;
        container(
            text(label)
                .size(11.0)
                .font(theme::font_semibold())
                .color(accent_fg)
                .shaping(text::Shaping::Advanced),
        )
        .padding([2, 8])
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(accent_bg)),
            text_color: Some(accent_fg),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 10.0.into(),
            },
            ..container::Style::default()
        })
        .into()
    } else {
        let hint = match lang {
            Language::Vi => "Kéo chuột bôi đen chữ để Copy hoặc Dịch",
            Language::Ja => "ドラッグして文字を選択（コピー・翻訳）",
            Language::En => "Drag to select text to Copy or Translate",
        };
        text(hint)
            .size(12.0)
            .font(theme::active_ui_font())
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced)
            .into()
    };

    let (copy_label, translate_label, translate_inline_label, select_all_label) = match lang {
        Language::Vi => ("Copy", "Dịch", "Dịch tại chỗ", "Chọn tất cả"),
        Language::Ja => ("コピー", "翻訳", "その場で翻訳", "すべて選択"),
        Language::En => ("Copy", "Translate", "Translate inline", "Select all"),
    };

    let copy_icon_color = if has_selection {
        p.text_on_accent
    } else {
        p.text_primary
    };
    let copy_btn = button(
        row![
            icons::icon(icons::copy(), 12.0, copy_icon_color),
            text(copy_label)
                .size(12.0)
                .font(theme::font_semibold())
                .color(copy_icon_color)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4.0)
        .align_y(alignment::Vertical::Center),
    )
    .padding([4, 9])
    .style(if has_selection {
        theme::primary_button
    } else {
        theme::secondary_button
    })
    .on_press(UiMessage::CopySelectedMessageText);

    let translate_btn = button(
        row![
            icons::icon(icons::translate(), 12.0, copy_icon_color),
            text(translate_label)
                .size(12.0)
                .font(theme::font_semibold())
                .color(copy_icon_color)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4.0)
        .align_y(alignment::Vertical::Center),
    )
    .padding([4, 9])
    .style(if has_selection {
        theme::primary_button
    } else {
        theme::secondary_button
    })
    .on_press(UiMessage::TranslateSelectedMessageText { inline: false });

    let translate_inline_btn = button(
        text(translate_inline_label)
            .size(11.0)
            .font(theme::font_semibold())
            .color(p.accent_primary)
            .shaping(text::Shaping::Advanced),
    )
    .padding([4, 8])
    .style(theme::secondary_button)
    .on_press(UiMessage::TranslateSelectedMessageText { inline: true });

    let select_all_btn = button(
        text(select_all_label)
            .size(11.0)
            .font(theme::active_ui_font())
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced),
    )
    .padding([4, 8])
    .style(theme::ghost_button)
    .on_press(UiMessage::MessageTextSelectAll);

    let close_btn = button(icons::icon(icons::close(), 13.0, p.text_secondary))
        .padding([4, 6])
        .style(theme::ghost_button)
        .on_press(UiMessage::ClearMessageTextSelect);

    let toolbar = container(
        row![
            indicator,
            copy_btn,
            translate_btn,
            translate_inline_btn,
            select_all_btn,
            close_btn,
        ]
        .spacing(6.0)
        .align_y(alignment::Vertical::Center)
        .wrap()
        .vertical_spacing(4.0),
    )
    .width(Length::Fill)
    .padding([5, 8])
    .style(theme::popover_card);

    let editor = text_editor(&state.text_select_content)
        .id(state.text_select_editor_id.clone())
        .on_action(UiMessage::MessageTextSelectAction)
        .font(theme::active_ui_font())
        .size(14.0)
        .padding([6, 8])
        .height(Length::Shrink)
        .wrapping(text::Wrapping::WordOrGlyph)
        .style(theme::composer_editor)
        .key_binding(handle_readonly_select_key_binding);

    let editor_box = container(
        scrollable(editor)
            .width(Length::Fill)
            .height(Length::Shrink)
            .direction(theme::thin_scrollbar())
            .style(theme::thin_scrollable),
    )
    .width(Length::Fill)
    .max_height(320.0);

    column![toolbar, editor_box]
        .spacing(5.0)
        .width(Length::Fill)
        .into()
}

/// Centered system notice pill for pure `[dtext:...]` Chatwork events.
pub(crate) fn render_centered_system_notice<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    msg: &'a ChatMessage,
    nodes: &[BbNode],
) -> Element<'a, UiMessage> {
    let body = render_bbcode_block_list(state, p, lang, nodes, msg.room_id, 12.0, false);
    let time_hm = format_timestamp_hm(msg.send_time);

    let mut inner = row![body]
        .spacing(6.0)
        .align_y(alignment::Vertical::Center);
    if !time_hm.is_empty() {
        inner = inner.push(
            text(time_hm)
                .size(10.5)
                .font(theme::active_ui_font())
                .color(p.text_muted),
        );
    }

    let pill = container(inner)
        .padding([4, 14])
        .style(theme::date_divider_pill);

    let centered = container(pill)
        .width(Length::Fill)
        .center_x(Length::Fill)
        .padding([6, 16]);

    mouse_area(centered)
        .on_enter(UiMessage::MessageHovered(None))
        .into()
}

/// Build the Web Chatwork floating hover action toolbar (Quick Reactions, Reply, Quote,
/// Create Task, Edit, Copy Link, Bookmark, Translate, AI Reply, Delete).
/// Additional 23 live Chatwork Web reaction keys beyond `ALL_REACTIONS` (26 + 23 = all 49 official keys).
const EXTENDED_REACTIONS_EXTRA: &[(&str, &str, &str)] = &[
    ("sad", "😞", "Sad"),
    ("lucky", "🍀", "Lucky"),
    ("wink", "😉", "Wink"),
    ("mumu", "😐", "Mumu"),
    ("kiss", "😘", "Kiss"),
    ("tongueout", "😛", "Tongue Out"),
    ("wonder", "🧐", "Wonder"),
    ("snooze", "😴", "Snooze"),
    ("grin", "😁", "Grin"),
    ("talk", "💬", "Talk"),
    ("yawn", "🥱", "Yawn"),
    ("puke", "🤢", "Puke"),
    ("ikemen", "😎", "Ikemen"),
    ("otaku", "🤓", "Otaku"),
    ("ninmari", "😏", "Ninmari"),
    ("shake", "🙅", "Shake"),
    ("wrySmile", "😬", "Wry Smile"),
    ("whew", "😮‍💨", "Whew"),
    ("komanechi", "🙌", "Komanechi"),
    ("anger", "💢", "Anger"),
    ("devil", "👿", "Devil"),
    ("flower", "🌸", "Flower"),
    ("eat", "🍽️", "Eat"),
];

/// Full 49-item official Chatwork Web reaction catalog for the extended picker.
fn extended_picker_reactions() -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str)> {
    ALL_REACTIONS.iter().chain(EXTENDED_REACTIONS_EXTRA.iter())
}

/// Render an official Chatwork animated reaction GIF (falling back smoothly to Unicode emoji until loaded).
pub(crate) fn render_animated_reaction_icon<'a>(
    state: &'a NativeAppState,
    reaction_key: &str,
    fallback_emoji: &str,
    size_px: f32,
) -> Element<'a, UiMessage> {
    if let Some(handle) = state.animated_icon_frame_for_reaction(reaction_key) {
        return image(handle)
            .width(Length::Fixed(size_px))
            .height(Length::Fixed(size_px))
            .content_fit(ContentFit::Contain)
            .filter_method(image::FilterMethod::Linear)
            .into();
    }
    text(fallback_emoji.to_string())
        .size((size_px * 0.78).round())
        .shaping(text::Shaping::Advanced)
        .into()
}

/// Render an official Chatwork animated BBCode emoticon GIF (falling back smoothly to Unicode emoji until loaded).
pub(crate) fn render_animated_emoticon_icon<'a>(
    state: &'a NativeAppState,
    code: &str,
    fallback_emoji: &str,
    size_px: f32,
) -> Element<'a, UiMessage> {
    if let Some(handle) = state.animated_icon_frame_for_code(code) {
        return image(handle)
            .width(Length::Fixed(size_px))
            .height(Length::Fixed(size_px))
            .content_fit(ContentFit::Contain)
            .filter_method(image::FilterMethod::Linear)
            .into();
    }
    text(fallback_emoji.to_string())
        .size((size_px * 0.78).round())
        .shaping(text::Shaping::Advanced)
        .into()
}

/// Sender display name color (Maruni steel blue-gray in Web UI mode; accent/primary otherwise).
fn sender_display_name_color(p: &ChatworkPalette, is_me: bool, web_ui: bool) -> Color {
    if web_ui {
        if p.is_dark {
            theme::hex(0x86A9BB)
        } else {
            theme::hex(0x436475)
        }
    } else if is_me {
        p.accent_primary
    } else {
        p.text_primary
    }
}

/// 3px left accent stripe color for mentioned / jump-highlighted message rows.
fn message_left_stripe_color(p: &ChatworkPalette, is_highlighted: bool, web_ui: bool) -> Color {
    if is_highlighted {
        p.warning
    } else if web_ui {
        if p.is_dark {
            theme::hex(0x00856A)
        } else {
            theme::hex(0x57CAB3)
        }
    } else if p.is_dark {
        Color::from_rgb8(0x3F, 0xB9, 0x50)
    } else {
        Color::from_rgb8(0x2E, 0x9A, 0x4E)
    }
}

/// 1px bottom hairline color between message rows (`None` in Web UI mode for seamless canvas).
fn message_row_hairline_color(p: &ChatworkPalette, web_ui: bool) -> Option<Color> {
    if web_ui {
        None
    } else {
        Some(p.border_subtle)
    }
}

/// Hover toolbar action icon color (authentic Maruni `#2A477F`/`#86A9BB` in Web UI mode).
fn hover_toolbar_icon_color(p: &ChatworkPalette, web_ui: bool) -> Color {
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

/// Authentic Chatwork Web Maruni reaction pill style (`4px` radius, `#F8FAFC` + `#8BA0B9` inactive,
/// `#DCE8F7` + `#2E5190` active in Light; matched dark Maruni tones in Dark).
pub(crate) fn web_ui_reaction_pill_button(
    reacted: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let p = theme::palette_from_theme(theme);
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (bg, border_color, fg) = if p.is_dark {
            if reacted {
                (
                    if hovered {
                        theme::hex(0x264772)
                    } else {
                        theme::hex(0x1E3A5F)
                    },
                    theme::hex(0x609CE6),
                    theme::hex(0x8CC2FF),
                )
            } else {
                (
                    if hovered {
                        theme::hex(0x203650)
                    } else {
                        theme::hex(0x182D46)
                    },
                    theme::hex(0x5A7A99),
                    theme::hex(0xE6EEF6),
                )
            }
        } else if reacted {
            (
                if hovered {
                    theme::hex(0xCFE0F5)
                } else {
                    theme::hex(0xDCE8F7)
                },
                theme::hex(0x2E5190),
                theme::hex(0x1A50B7),
            )
        } else {
            (
                if hovered {
                    theme::hex(0xEBEFF4)
                } else {
                    theme::hex(0xF8FAFC)
                },
                theme::hex(0x8BA0B9),
                theme::hex(0x172B4D),
            )
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 4.0.into(),
            },
            shadow: iced::Shadow::default(),
            snap: true,
        }
    }
}

/// Official quick reactions displayed inline on the message hover action toolbar.
pub(crate) fn hover_quick_reactions() -> &'static [(&'static str, &'static str, &'static str)] {
    QUICK_REACTIONS
}

/// Whether the reaction pills bar should be mounted below a message.
pub(crate) fn should_show_reaction_bar(msg: &ChatMessage) -> bool {
    !msg.is_deleted && !msg.reactions.is_empty()
}

/// Returns `(row_top_pad, row_bottom_pad, hover_bar_top_pad)` so the floating hover action
/// bar always fits inside `Stack::layout`'s `base_row` bounds even on 1-line compact grouped rows.
fn message_row_vertical_layout(grouped: bool, compact: bool) -> (f32, f32, f32) {
    match (grouped, compact) {
        (true, true) => (3.0, 6.0, 1.0),
        (true, false) => (4.0, 9.0, 1.0),
        (false, true) => (7.0, 6.0, 2.0),
        (false, false) => (10.0, 9.0, 4.0),
    }
}

/// Floating hover action toolbar rendered at top-right of the active message row.
#[allow(clippy::too_many_arguments)]
fn render_hover_action_toolbar<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    msg: &'a ChatMessage,
    sender_name: &str,
    is_me: bool,
    reaction_picker_open: bool,
    ai_enabled: bool,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let web_ui = theme::is_chatwork_web_ui_mode();
    let icon_tint = hover_toolbar_icon_color(p, web_ui);
    let mut bar = row![].spacing(1.5).align_y(alignment::Vertical::Center);

    // All 6 official Chatwork Web quick reaction buttons (18px animated GIF + Unicode fallback)
    for &(key, emoji, label) in hover_quick_reactions() {
        let btn = button(render_animated_reaction_icon(state, key, emoji, 18.0))
            .padding([2, 3])
            .style(theme::hover_action_button)
            .on_press(UiMessage::ToggleReaction {
                room_id: msg.room_id,
                message_id: msg.message_id.clone(),
                reaction_type: key.to_string(),
            });
        bar = bar.push(styled_tooltip(btn, label, tooltip::Position::Top));
    }

    // More reactions (+) button
    let more_react_btn = button(icons::icon(
        icons::smile(),
        14.0,
        if reaction_picker_open {
            p.accent_primary
        } else {
            icon_tint
        },
    ))
    .padding([2, 4])
    .style(theme::hover_action_button)
    .on_press(UiMessage::ToggleReactionPicker(if reaction_picker_open {
        None
    } else {
        Some(msg.message_id.clone())
    }));
    bar = bar.push(styled_tooltip(
        more_react_btn,
        s.react,
        tooltip::Position::Top,
    ));

    // Separator between reactions and actions
    bar = bar.push(
        container(rule::vertical(1).style(theme::subtle_rule))
            .height(Length::Fixed(16.0))
            .padding([0, 2]),
    );

    // Reply
    let reply_btn = button(icons::icon(icons::reply(), 14.0, icon_tint))
        .padding([2, 4])
        .style(theme::hover_action_button)
        .on_press(UiMessage::ReplyToMessage {
            room_id: msg.room_id,
            message_id: msg.message_id.clone(),
            account_id: msg.account_id,
            sender_name: sender_name.to_string(),
        });
    bar = bar.push(styled_tooltip(reply_btn, s.reply, tooltip::Position::Top));

    // Quote
    let quote_btn = button(icons::icon(icons::quote(), 14.0, icon_tint))
        .padding([2, 4])
        .style(theme::hover_action_button)
        .on_press(UiMessage::QuoteMessage {
            room_id: msg.room_id,
            account_id: msg.account_id,
            send_time: msg.send_time,
            body: msg.body.clone(),
        });
    bar = bar.push(styled_tooltip(quote_btn, s.quote, tooltip::Position::Top));

    // Create Task
    let task_btn = button(icons::icon(icons::tasks(), 14.0, icon_tint))
        .padding([2, 4])
        .style(theme::hover_action_button)
        .on_press(UiMessage::CreateTaskFromMessage {
            room_id: msg.room_id,
            message_id: msg.message_id.clone(),
            body: msg.body.clone(),
        });
    bar = bar.push(styled_tooltip(
        task_btn,
        s.create_task,
        tooltip::Position::Top,
    ));

    // Edit (own messages only)
    if is_me {
        let edit_btn = button(icons::icon(icons::edit(), 14.0, icon_tint))
            .padding([2, 4])
            .style(theme::hover_action_button)
            .on_press(UiMessage::StartEditMessage {
                room_id: msg.room_id,
                message_id: msg.message_id.clone(),
                body: msg.body.clone(),
            });
        bar = bar.push(styled_tooltip(edit_btn, s.edit, tooltip::Position::Top));
    }

    // Copy Link
    let link_btn = button(icons::icon(icons::link(), 14.0, icon_tint))
        .padding([2, 4])
        .style(theme::hover_action_button)
        .on_press(UiMessage::CopyMessageLink {
            room_id: msg.room_id,
            message_id: msg.message_id.clone(),
        });
    bar = bar.push(styled_tooltip(
        link_btn,
        s.copy_link,
        tooltip::Position::Top,
    ));

    // Select / Drag-Highlight Text (Copy or Translate any snippet)
    let select_tip = match lang {
        Language::Vi => "Bôi đen / Chọn chữ (hoặc nhấp đúp tin nhắn)",
        Language::Ja => "テキスト選択（ダブルクリック可）",
        Language::En => "Select text (or double-click)",
    };
    let select_plain = to_plain_text(&msg.body);
    let select_btn = button(icons::icon(icons::copy(), 14.0, icon_tint))
        .padding([2, 4])
        .style(theme::hover_action_button)
        .on_press(UiMessage::StartMessageTextSelect {
            room_id: msg.room_id,
            message_id: msg.message_id.clone(),
            text: if select_plain.trim().is_empty() {
                msg.body.clone()
            } else {
                select_plain
            },
        });
    bar = bar.push(styled_tooltip(
        select_btn,
        select_tip,
        tooltip::Position::Top,
    ));

    // Bookmark
    let bm_icon = if msg.is_bookmarked {
        icons::icon(icons::bookmark_filled(), 14.0, p.warning)
    } else {
        icons::icon(icons::bookmark(), 14.0, icon_tint)
    };
    let bm_btn = button(bm_icon)
        .padding([2, 4])
        .style(theme::hover_action_button)
        .on_press(UiMessage::ToggleBookmark {
            room_id: msg.room_id,
            message_id: msg.message_id.clone(),
        });
    bar = bar.push(styled_tooltip(
        bm_btn,
        if msg.is_bookmarked {
            s.unbookmark
        } else {
            s.bookmark
        },
        tooltip::Position::Top,
    ));

    // Translate (inline Vietnamese translation)
    let plain_for_translate = to_plain_text(&msg.body);
    let trans_btn = button(icons::icon(icons::translate(), 14.0, icon_tint))
        .padding([2, 4])
        .style(theme::hover_action_button)
        .on_press(UiMessage::TranslateMessageInline {
            message_id: msg.message_id.clone(),
            text: plain_for_translate,
        });
    bar = bar.push(styled_tooltip(
        trans_btn,
        s.translate,
        tooltip::Position::Top,
    ));

    // AI Draft Reply button (when AI Assistant is enabled)
    if ai_enabled {
        let ai_reply_tip = match lang {
            Language::Vi => "Soạn phản hồi bằng AI",
            Language::Ja => "AIで返信を作成",
            Language::En => "Draft reply with AI",
        };
        let ai_tint = if p.is_dark {
            theme::hex(0xC4B5FD)
        } else {
            theme::hex(0x6D28D9)
        };
        let ai_btn = button(icons::icon(icons::sparkles(), 14.0, ai_tint))
            .padding([2, 4])
            .style(theme::hover_action_button)
            .on_press(UiMessage::AiDraftReplyToMessage {
                room_id: msg.room_id,
                message_id: msg.message_id.clone(),
            });
        bar = bar.push(styled_tooltip(ai_btn, ai_reply_tip, tooltip::Position::Top));
    }

    // Delete (own messages only)
    if is_me {
        let snippet: String = to_plain_text(&msg.body).chars().take(120).collect();
        let del_btn = button(icons::icon(icons::trash(), 14.0, p.danger))
            .padding([2, 4])
            .style(theme::hover_action_button)
            .on_press(UiMessage::RequestDeleteMessage {
                room_id: msg.room_id,
                message_id: msg.message_id.clone(),
                snippet,
            });
        bar = bar.push(styled_tooltip(del_btn, s.delete, tooltip::Position::Top));
    }

    container(bar)
        .padding([2, 4])
        .style(theme::hover_action_bar)
        .into()
}

/// Reaction pills bar rendered below a message bubble.
pub(crate) fn render_reaction_bar<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    msg: &'a ChatMessage,
    align_x: alignment::Horizontal,
) -> Element<'a, UiMessage> {
    let mut pills: Vec<Element<'a, UiMessage>> = Vec::with_capacity(msg.reactions.len() + 1);

    for r in &msg.reactions {
        pills.push(render_reaction_pill(state, msg, r));
    }

    // Small "+" add-reaction button at end of bar
    let is_open = state.reaction_picker_message_id.as_deref() == Some(msg.message_id.as_str());
    let web_ui = theme::is_chatwork_web_ui_mode();
    let add_icon_tint = hover_toolbar_icon_color(p, web_ui);
    let add_btn_base = button(icons::icon(icons::plus(), 12.0, add_icon_tint))
        .padding([3, 6])
        .on_press(UiMessage::ToggleReactionPicker(if is_open {
            None
        } else {
            Some(msg.message_id.clone())
        }));
    let add_btn = if web_ui {
        add_btn_base
            .height(Length::Fixed(24.0))
            .style(web_ui_reaction_pill_button(false))
    } else {
        add_btn_base.style(theme::reaction_pill_button(false))
    };
    pills.push(add_btn.into());

    row(pills)
        .spacing(5.0)
        .align_y(alignment::Vertical::Center)
        .wrap()
        .vertical_spacing(4.0)
        .align_x(align_x)
        .into()
}

/// Compute stable tooltip text for a reaction pill (reactor names when available,
/// falling back to the official reaction label so the pill widget tree tag never flips).
fn reaction_pill_tooltip_text(state: &NativeAppState, r: &ReactionItem) -> String {
    if !r.account_ids.is_empty() {
        let names: Vec<String> = r
            .account_ids
            .iter()
            .take(12)
            .map(|&aid| state.resolve_account_name(aid))
            .collect();
        let mut tip = names.join(", ");
        if r.account_ids.len() > 12 {
            tip.push_str(&format!(" +{}", r.account_ids.len() - 12));
        }
        return tip;
    }

    extended_picker_reactions()
        .find(|&&(k, _, _)| k.eq_ignore_ascii_case(&r.reaction_type))
        .map(|&(_, _, label)| label.to_string())
        .unwrap_or_else(|| r.reaction_type.clone())
}

fn render_reaction_pill<'a>(
    state: &'a NativeAppState,
    msg: &'a ChatMessage,
    r: &'a ReactionItem,
) -> Element<'a, UiMessage> {
    let emoji = if r.emoji.trim().is_empty() {
        reaction_emoji(&r.reaction_type)
    } else {
        r.emoji.as_str()
    };

    let web_ui = theme::is_chatwork_web_ui_mode();
    let icon_size = if web_ui { 16.0 } else { 18.0 };
    let pill_base = button(
        row![
            render_animated_reaction_icon(state, &r.reaction_type, emoji, icon_size),
            text(r.count.to_string())
                .size(12.0)
                .font(theme::font_semibold()),
        ]
        .spacing(4.0)
        .align_y(alignment::Vertical::Center),
    )
    .padding(if web_ui { [2, 7] } else { [2, 8] })
    .on_press(UiMessage::ToggleReaction {
        room_id: msg.room_id,
        message_id: msg.message_id.clone(),
        reaction_type: r.reaction_type.clone(),
    });
    let pill = if web_ui {
        pill_base
            .height(Length::Fixed(24.0))
            .style(web_ui_reaction_pill_button(r.reacted_by_me))
    } else {
        pill_base.style(theme::reaction_pill_button(r.reacted_by_me))
    };

    // Always wrap in `styled_tooltip` unconditionally so Iced's widget tree tag never
    // switches between bare `Button` and `Tooltip(Button)` mid-click when `is_hovered` flips.
    let tip = reaction_pill_tooltip_text(state, r);
    styled_tooltip(pill, tip, tooltip::Position::Top)
}

/// Extended reaction picker popover shown when the user clicks `+` on a message (all 49 live reactions).
pub(crate) fn render_extended_reaction_picker<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    msg: &'a ChatMessage,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let items: Vec<Element<'a, UiMessage>> = extended_picker_reactions()
        .map(|&(key, emoji, label)| {
            let btn = button(render_animated_reaction_icon(state, key, emoji, 20.0))
                .padding([4, 5])
                .style(theme::hover_action_button)
                .on_press(UiMessage::ToggleReaction {
                    room_id: msg.room_id,
                    message_id: msg.message_id.clone(),
                    reaction_type: key.to_string(),
                });
            styled_tooltip(btn, label, tooltip::Position::Top)
        })
        .collect();

    let close_btn = button(icons::icon(icons::close(), 12.0, p.text_muted))
        .padding([2, 4])
        .style(theme::ghost_button)
        .on_press(UiMessage::ToggleReactionPicker(None));

    let header = row![
        text(s.react)
            .size(12.0)
            .font(theme::font_semibold())
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced),
        space::horizontal(),
        close_btn,
    ]
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    let grid = row(items)
        .spacing(3.0)
        .wrap()
        .vertical_spacing(3.0);

    let content = column![header, grid]
        .spacing(4.0)
        .width(Length::Fill);

    container(content)
        .max_width(360.0)
        .padding([6, 8])
        .style(theme::popover_card)
        .into()
}

/// Inline THK Vietnamese Translation card below a message (with Copy, Quote & Retry).
pub(crate) fn render_inline_translation_card<'a>(
    p: &ChatworkPalette,
    lang: Language,
    msg: &'a ChatMessage,
    tr: &'a InlineTranslation,
) -> Element<'a, UiMessage> {
    let s = strings(lang);
    let is_error = tr.error.is_some();

    let mut header = row![
        icons::icon(
            icons::translate(),
            13.0,
            if is_error { p.danger } else { p.accent_primary },
        ),
        text(if is_error {
            s.translate_error_title
        } else {
            s.translate_result_title
        })
        .size(11.0)
        .font(theme::font_semibold())
        .color(if is_error { p.danger } else { p.accent_primary })
        .shaping(text::Shaping::Advanced),
    ]
    .spacing(5.0)
    .align_y(alignment::Vertical::Center);

    if !is_error && !tr.source_lang.is_empty() {
        header = header.push(
            container(
                text(tr.source_lang.to_uppercase())
                    .size(9.5)
                    .font(theme::font_semibold())
                    .color(p.accent_primary),
            )
            .padding([1, 5])
            .style(theme::muted_badge),
        );
    }

    header = header.push(space::horizontal());

    if tr.loading {
        header = header.push(
            text(s.translate_loading)
                .size(11.0)
                .font(theme::active_ui_font())
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
        );
    } else if is_error {
        let retry_btn = button(
            row![
                icons::icon(icons::refresh(), 11.0, p.danger),
                text(s.translate_retry)
                    .size(10.5)
                    .font(theme::active_ui_font())
                    .color(p.danger)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(4.0)
            .align_y(alignment::Vertical::Center),
        )
        .padding([2, 7])
        .style(theme::secondary_button)
        .on_press(UiMessage::TranslateMessageInline {
            message_id: msg.message_id.clone(),
            text: to_plain_text(&msg.body),
        });
        header = header.push(retry_btn);
    } else if !tr.translated_text.is_empty() {
        let copy_btn = button(
            row![
                icons::icon(icons::copy(), 11.0, p.text_secondary),
                text(s.translate_copy)
                    .size(10.5)
                    .font(theme::active_ui_font())
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(4.0)
            .align_y(alignment::Vertical::Center),
        )
        .padding([2, 7])
        .style(theme::secondary_button)
        .on_press(UiMessage::CopyPlainText(tr.translated_text.clone()));

        let quote_btn = button(
            row![
                icons::icon(icons::quote(), 11.0, p.text_secondary),
                text(s.quote)
                    .size(10.5)
                    .font(theme::active_ui_font())
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(4.0)
            .align_y(alignment::Vertical::Center),
        )
        .padding([2, 7])
        .style(theme::secondary_button)
        .on_press(UiMessage::QuoteTranslationToChat(
            tr.translated_text.clone(),
        ));

        let pop_btn = button(icons::icon(icons::external_link(), 11.0, p.text_secondary))
            .padding([3, 5])
            .style(theme::ghost_button)
            .on_press(UiMessage::OpenTranslatePopover {
                text: to_plain_text(&msg.body),
                target_room_id: Some(msg.room_id),
            });

        header = header.push(copy_btn).push(quote_btn).push(pop_btn);
    }

    let mut body_col = column![header].spacing(4.0).width(Length::Fill);

    if let Some(err) = &tr.error {
        body_col = body_col.push(
            text(err.clone())
                .size(12.0)
                .font(theme::active_ui_font())
                .color(p.danger)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        );
        for detail in &tr.provider_errors {
            body_col = body_col.push(
                text(format!("• {}: {}", detail.provider, detail.message))
                    .size(11.0)
                    .font(theme::active_ui_font())
                    .color(p.text_secondary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            );
        }
    } else if !tr.translated_text.is_empty() {
        body_col = body_col.push(
            text(tr.translated_text.clone())
                .size(13.0)
                .font(theme::active_ui_font())
                .line_height(1.45)
                .color(p.text_primary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        );
    }

    let accent_color = if is_error { p.danger } else { p.accent_primary };
    let base_card = container(body_col)
        .width(Length::Fill)
        .padding(Padding {
            top: 6.0,
            right: 10.0,
            bottom: 7.0,
            left: 12.0,
        })
        .style(if is_error {
            theme::danger_banner
        } else {
            theme::translation_box
        });

    let left_strip = container(space().width(Length::Fixed(3.0)).height(Length::Fill))
        .width(Length::Fixed(3.0))
        .height(Length::Fill)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(accent_color)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: border::left(5.0),
            },
            ..container::Style::default()
        });

    stack![base_card, left_strip].into()
}

// =============================================================================
// Recursive BBCode AST Renderer (Exported for preview_msg.rs & room_info.rs)
// =============================================================================

#[derive(Debug, Clone)]
enum BbLink {
    Url(String),
    JumpToMessage { room_id: u64, message_id: String },
}

/// Convenience helper parsing raw Chatwork BBCode text and rendering it with [`render_bbcode_nodes`].
#[allow(dead_code)]
pub fn render_bbcode_text<'a>(
    state: &'a NativeAppState,
    raw: &str,
    room_id: u64,
) -> Element<'a, UiMessage> {
    let nodes = parse_bbcode(raw);
    render_bbcode_nodes(state, &nodes, room_id)
}

/// Complete recursive BBCode AST renderer matching 100% Web Chatwork.
///
/// Renders every [`BbNode`] variant (`Info` + `title`, `Code` with top-right THK Copy button,
/// `Quote` with author/timestamp & left accent border, `Hr`, `To`/`ToAll` green pills,
/// clickable `Reply` pills, `Picon`, `Emoticon`, clickable `Link`, paired `[preview]`+`[download]`
/// inline image media cards, `Download` attachment card, `SystemText`, `Deleted`, `Text`, `LineBreak`).
pub fn render_bbcode_nodes<'a>(
    state: &'a NativeAppState,
    nodes: &[BbNode],
    room_id: u64,
) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let lang = resolved_lang(state);
    render_bbcode_block_list(state, &p, lang, nodes, room_id, 14.0, false)
}

fn is_block_node(node: &BbNode) -> bool {
    matches!(
        node,
        BbNode::Info { .. }
            | BbNode::Code { .. }
            | BbNode::Quote { .. }
            | BbNode::Task { .. }
            | BbNode::Hr
            | BbNode::Download { .. }
            | BbNode::Preview { .. }
    )
}

fn is_whitespace_node(node: &BbNode) -> bool {
    match node {
        BbNode::LineBreak => true,
        BbNode::Text(s) => s.trim().is_empty(),
        _ => false,
    }
}

fn render_bbcode_block_list<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    nodes: &[BbNode],
    room_id: u64,
    text_size: f32,
    is_title: bool,
) -> Element<'a, UiMessage> {
    let mut blocks: Vec<Element<'a, UiMessage>> = Vec::new();
    let mut any_block = false;
    let mut i = 0;

    while i < nodes.len() {
        // Pair adjacent `[preview id=FID]` + optional whitespace/linebreak + `[download:FID]name[/download]`
        if let BbNode::Preview { file_id, height } = &nodes[i] {
            any_block = true;
            let mut look = i + 1;
            while look < nodes.len() && is_whitespace_node(&nodes[look]) {
                look += 1;
            }
            if let Some(BbNode::Download {
                file_id: dl_id,
                filename,
            }) = nodes.get(look)
            {
                if dl_id == file_id {
                    let file_meta = state
                        .files_for_room(room_id)
                        .iter()
                        .find(|f| f.file_id == *file_id);
                    blocks.push(render_media_card(
                        state,
                        p,
                        lang,
                        room_id,
                        *file_id,
                        Some(filename),
                        *height,
                        file_meta,
                    ));
                    i = look + 1;
                    continue;
                }
            }
            let file_meta = state
                .files_for_room(room_id)
                .iter()
                .find(|f| f.file_id == *file_id);
            blocks.push(render_media_card(
                state,
                p,
                lang,
                room_id,
                *file_id,
                None,
                *height,
                file_meta,
            ));
            i += 1;
            continue;
        }

        // Also pair `[download:FID]name[/download]` followed by `[preview id=FID]`
        if let BbNode::Download { file_id, filename } = &nodes[i] {
            any_block = true;
            let mut look = i + 1;
            while look < nodes.len() && is_whitespace_node(&nodes[look]) {
                look += 1;
            }
            if let Some(BbNode::Preview {
                file_id: pv_id,
                height,
            }) = nodes.get(look)
            {
                if pv_id == file_id {
                    let file_meta = state
                        .files_for_room(room_id)
                        .iter()
                        .find(|f| f.file_id == *file_id);
                    blocks.push(render_media_card(
                        state,
                        p,
                        lang,
                        room_id,
                        *file_id,
                        Some(filename),
                        *height,
                        file_meta,
                    ));
                    i = look + 1;
                    continue;
                }
            }
            let file_meta = state
                .files_for_room(room_id)
                .iter()
                .find(|f| f.file_id == *file_id);
            if is_file_image(filename, file_meta)
                || state.file_preview_handle(*file_id, room_id).is_some()
            {
                blocks.push(render_media_card(
                    state,
                    p,
                    lang,
                    room_id,
                    *file_id,
                    Some(filename),
                    None,
                    file_meta,
                ));
            } else {
                blocks.push(render_attachment_card(
                    state, p, room_id, *file_id, filename, file_meta,
                ));
            }
            i += 1;
            continue;
        }

        if is_block_node(&nodes[i]) {
            any_block = true;
            blocks.push(render_block_node(state, p, lang, &nodes[i], room_id));
            i += 1;
            continue;
        }

        // Collect a contiguous inline run (may include LineBreaks)
        let start = i;
        while i < nodes.len() && !is_block_node(&nodes[i]) {
            i += 1;
        }
        let slice = &nodes[start..i];
        if let Some(el) = render_inline_run(state, p, lang, slice, room_id, text_size, is_title) {
            blocks.push(el);
        }
    }

    if blocks.is_empty() {
        space().height(Length::Fixed(0.0)).into()
    } else if blocks.len() == 1 {
        blocks.pop().unwrap()
    } else {
        column(blocks)
            .spacing(6.0)
            .width(if any_block {
                Length::Fill
            } else {
                Length::Shrink
            })
            .into()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InfoTitleIcon {
    Info,
    Task,
    TaskDone,
}

fn info_title_icon_kind(title_nodes: &[BbNode]) -> InfoTitleIcon {
    for node in title_nodes {
        if let BbNode::SystemText { key } = node {
            let k = key.trim().to_ascii_lowercase();
            if k == "task_done" || k == "chatroom_task_done" || k == "task_status_done" {
                return InfoTitleIcon::TaskDone;
            }
            if k == "task_added"
                || k == "task_edited"
                || k == "task_deleted"
                || k == "task_uncompleted"
                || k == "task_reopened"
                || k == "task_incomplete"
                || k == "task_status_open"
                || k.starts_with("chatroom_task_")
            {
                return InfoTitleIcon::Task;
            }
        }
    }
    InfoTitleIcon::Info
}

fn format_bbcode_task_due(ts: i64, limit_type: Option<&str>) -> String {
    if ts <= 0 {
        return String::new();
    }
    let Some(dt) = Local.timestamp_opt(ts, 0).single() else {
        return String::new();
    };
    let ltype = limit_type.unwrap_or("").trim().to_ascii_lowercase();
    if ltype == "none" {
        return String::new();
    }
    let show_time = if ltype == "date" {
        false
    } else if ltype == "time" {
        true
    } else {
        dt.hour() != 0 || dt.minute() != 0
    };
    if show_time {
        dt.format("%d/%m/%Y %H:%M").to_string()
    } else {
        dt.format("%d/%m/%Y").to_string()
    }
}

/// Render a single block-level `BbNode` (`Info`, `Code`, `Quote`, `Task`, `Hr`).
fn render_block_node<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    node: &BbNode,
    room_id: u64,
) -> Element<'a, UiMessage> {
    let s = strings(lang);

    match node {
        BbNode::Info { title, body } => {
            let mut inner = column![].width(Length::Fill);
            let has_body = !body.is_empty();

            if let Some(title_nodes) = title {
                let title_content =
                    render_bbcode_block_list(state, p, lang, title_nodes, room_id, 13.0, true);
                let title_icon = match info_title_icon_kind(title_nodes) {
                    InfoTitleIcon::TaskDone => icons::icon(icons::check(), 14.0, p.success),
                    InfoTitleIcon::Task => icons::icon(icons::tasks(), 14.0, p.accent_primary),
                    InfoTitleIcon::Info => icons::icon(icons::info_box(), 14.0, p.accent_primary),
                };
                let title_row = row![
                    title_icon,
                    container(title_content).width(Length::Fill),
                ]
                .spacing(6.0)
                .align_y(alignment::Vertical::Center);

                inner = inner.push(
                    container(title_row)
                        .width(Length::Fill)
                        .padding([6, 10])
                        .style(theme::info_title_bar),
                );
                if has_body {
                    inner = inner.push(rule::horizontal(1).style(theme::subtle_rule));
                }
            }

            if has_body {
                let body_view =
                    render_bbcode_block_list(state, p, lang, body, room_id, 13.0, false);
                inner = inner.push(container(body_view).width(Length::Fill).padding([8, 12]));
            }

            container(inner)
                .width(Length::Fill)
                .style(theme::info_box)
                .into()
        }

        BbNode::Task {
            assignee_ids,
            limit_time,
            limit_type,
            status,
            body,
        } => {
            let is_done = status.as_deref().is_some_and(|st| {
                let low = st.trim().to_ascii_lowercase();
                low == "done" || low == "completed"
            });
            let valid_limit = limit_time.filter(|&ts| ts > 0);
            let now_ts = Local::now().timestamp();
            let is_overdue = !is_done && valid_limit.is_some_and(|ts| ts < now_ts);

            let accent_color = if is_done {
                p.success
            } else if is_overdue {
                p.danger
            } else {
                p.accent_primary
            };

            let mut meta_items: Vec<Element<'a, UiMessage>> = Vec::new();

            if is_done {
                meta_items.push(
                    container(
                        row![
                            icons::icon(icons::check(), 12.0, p.tag_to_fg),
                            text(s.task_done)
                                .size(11.0)
                                .font(theme::font_bold())
                                .color(p.tag_to_fg)
                                .shaping(text::Shaping::Advanced),
                        ]
                        .spacing(4.0)
                        .align_y(alignment::Vertical::Center),
                    )
                    .padding([2, 7])
                    .style(theme::to_pill)
                    .into(),
                );
            } else if assignee_ids.iter().any(|&id| id > 0) || valid_limit.is_some() {
                meta_items.push(icons::icon(icons::tasks(), 14.0, accent_color).into());
            } else {
                let task_label = match lang {
                    Language::Vi => "Nhiệm vụ",
                    Language::Ja => "タスク",
                    Language::En => "Task",
                };
                meta_items.push(
                    row![
                        icons::icon(icons::tasks(), 14.0, accent_color),
                        text(task_label)
                            .size(12.0)
                            .font(theme::font_semibold())
                            .color(accent_color)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(5.0)
                    .align_y(alignment::Vertical::Center)
                    .into(),
                );
            }

            for &aid in assignee_ids.iter().filter(|&&id| id > 0) {
                let info = resolve_account_info(state, aid, room_id);
                let av = render_avatar(state, &info.avatar_url, aid, &info.name, 18.0);
                let chip = button(
                    row![
                        av,
                        text(info.name.clone())
                            .size(12.0)
                            .font(theme::font_semibold())
                            .color(p.text_primary)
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

                let tip = format_rich_user_tooltip(&info);
                if tip.is_empty() {
                    meta_items.push(chip.into());
                } else {
                    meta_items.push(styled_tooltip(chip, tip, tooltip::Position::Top));
                }
            }

            if let Some(ts) = valid_limit {
                let due_str = format_bbcode_task_due(ts, limit_type.as_deref());
                if !due_str.is_empty() {
                    let due_badge: Element<'a, UiMessage> = if is_overdue {
                        let danger_bg = p.danger_soft;
                        let danger_fg = p.task_overdue;
                        container(
                            text(format!("{} · {due_str}", s.task_overdue))
                                .size(10.5)
                                .font(theme::font_bold())
                                .color(danger_fg)
                                .shaping(text::Shaping::Advanced),
                        )
                        .padding([2, 7])
                        .style(move |_theme: &Theme| container::Style {
                            background: Some(Background::Color(danger_bg)),
                            text_color: Some(danger_fg),
                            border: Border {
                                color: danger_fg,
                                width: 1.0,
                                radius: 4.0.into(),
                            },
                            ..container::Style::default()
                        })
                        .into()
                    } else {
                        container(
                            text(due_str)
                                .size(10.5)
                                .font(theme::font_semibold())
                                .color(p.text_secondary)
                                .shaping(text::Shaping::Advanced),
                        )
                        .padding([2, 7])
                        .style(theme::muted_badge)
                        .into()
                    };
                    meta_items.push(due_badge);
                }
            }

            let mut task_col = column![].spacing(6.0).width(Length::Fill);

            if !meta_items.is_empty() {
                task_col = task_col.push(
                    row(meta_items)
                        .spacing(8.0)
                        .align_y(alignment::Vertical::Center)
                        .wrap()
                        .vertical_spacing(4.0),
                );
            }

            if !body.is_empty() {
                if !assignee_ids.is_empty() || valid_limit.is_some() || is_done {
                    task_col = task_col.push(rule::horizontal(1).style(theme::subtle_rule));
                }
                let body_view =
                    render_bbcode_block_list(state, p, lang, body, room_id, 13.0, false);
                task_col = task_col.push(body_view);
            }

            let base_card = container(task_col)
                .width(Length::Fill)
                .padding(Padding {
                    top: 8.0,
                    right: 12.0,
                    bottom: 8.0,
                    left: 14.0,
                })
                .style(theme::subtle_card);

            let left_bar = container(space().width(Length::Fixed(3.0)).height(Length::Fill))
                .width(Length::Fixed(3.0))
                .height(Length::Fill)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(accent_color)),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: border::left(6.0),
                    },
                    ..container::Style::default()
                });

            stack![base_card, left_bar].into()
        }

        BbNode::Code { content } => {
            let code_text = text(content.clone())
                .font(theme::font_mono())
                .size(13.0)
                .line_height(1.45)
                .color(p.text_primary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced);

            let base_code = container(code_text)
                .width(Length::Fill)
                .padding(Padding {
                    top: 10.0,
                    right: 44.0,
                    bottom: 10.0,
                    left: 12.0,
                })
                .style(theme::code_block);

            // Top-right THK Copy button (1:1 parity with .thk-code-copy-btn)
            let copy_btn = button(icons::icon(icons::copy(), 13.0, p.text_secondary))
                .padding([4, 6])
                .style(theme::secondary_button)
                .on_press(UiMessage::CopyCodeBlock(content.clone()));

            let copy_overlay = container(opaque(copy_btn))
                .width(Length::Fill)
                .align_x(alignment::Horizontal::Right)
                .padding(Padding {
                    top: 6.0,
                    right: 6.0,
                    bottom: 0.0,
                    left: 0.0,
                });

            let _ = s;
            stack![base_code, copy_overlay].into()
        }

        BbNode::Quote {
            author_id,
            timestamp,
            body,
        } => {
            let web_ui = theme::is_chatwork_web_ui_mode();
            let web_steel = if p.is_dark {
                theme::hex(0x86A9BB)
            } else {
                theme::hex(0x436475)
            };
            let quote_meta_tint = if web_ui { web_steel } else { p.quote_border };
            let quote_author_tint = if web_ui { web_steel } else { p.text_secondary };

            let mut quote_col = column![].spacing(4.0).width(Length::Fill);

            if author_id.is_some() || timestamp.is_some() {
                let mut meta = row![
                    text("❝")
                        .size(14.0)
                        .color(quote_meta_tint)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(6.0)
                .align_y(alignment::Vertical::Center);

                if let Some(aid) = *author_id {
                    let name = state.resolve_account_name(aid);
                    let av_url = state.resolve_account_avatar_url(aid);
                    let author_row = row![
                        render_avatar(state, &av_url, aid, &name, 18.0),
                        text(name)
                            .size(12.0)
                            .font(theme::font_semibold())
                            .color(quote_author_tint)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(5.0)
                    .align_y(alignment::Vertical::Center);
                    let author_el: Element<'a, UiMessage> = if aid > 0 {
                        button(author_row)
                            .padding([1, 4])
                            .style(theme::ghost_button)
                            .on_press(UiMessage::OpenMemberActionModal {
                                account_id: aid,
                                room_id: Some(room_id),
                            })
                            .into()
                    } else {
                        author_row.into()
                    };
                    meta = meta.push(author_el);
                }

                if let Some(ts) = *timestamp {
                    let formatted = format_timestamp_full(ts);
                    if !formatted.is_empty() {
                        meta = meta.push(
                            text(formatted)
                                .size(11.0)
                                .font(theme::active_ui_font())
                                .color(p.text_muted),
                        );
                    }
                }

                quote_col = quote_col.push(meta);
            }

            let body_view = render_bbcode_block_list(state, p, lang, body, room_id, 13.0, false);
            quote_col = quote_col.push(body_view);

            if web_ui {
                // Authentic flat Chatwork Web `[qt]` layout: 2px `#436475`/`#86A9BB` left stripe, no heavy box card
                let base_quote = container(quote_col)
                    .width(Length::Fill)
                    .padding(Padding {
                        top: 3.0,
                        right: 8.0,
                        bottom: 3.0,
                        left: 11.0,
                    })
                    .style(|theme: &Theme| {
                        let pal = theme::palette_from_theme(theme);
                        container::Style {
                            background: Some(Background::Color(Color::TRANSPARENT)),
                            text_color: Some(pal.text_primary),
                            border: Border::default(),
                            shadow: iced::Shadow::default(),
                            snap: true,
                        }
                    });

                let left_bar = container(space().width(Length::Fixed(2.0)).height(Length::Fill))
                    .width(Length::Fixed(2.0))
                    .height(Length::Fill)
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(web_steel)),
                        border: Border {
                            color: Color::TRANSPARENT,
                            width: 0.0,
                            radius: 1.0.into(),
                        },
                        ..container::Style::default()
                    });

                stack![base_quote, left_bar].into()
            } else {
                let base_quote = container(quote_col)
                    .width(Length::Fill)
                    .padding(Padding {
                        top: 7.0,
                        right: 10.0,
                        bottom: 7.0,
                        left: 12.0,
                    })
                    .style(theme::quote_block);

                let left_bar = container(space().width(Length::Fixed(3.0)).height(Length::Fill))
                    .width(Length::Fixed(3.0))
                    .height(Length::Fill)
                    .style(theme::quote_accent_bar);

                stack![base_quote, left_bar].into()
            }
        }

        BbNode::Hr => container(rule::horizontal(1).style(theme::hr_rule))
            .width(Length::Fill)
            .padding([4, 0])
            .into(),

        _ => space().into(),
    }
}

/// Resolved rich user info for inline `[To:aid]`, `[rp]`, and `[picon]` tooltips & chips.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ResolvedAccountInfo {
    name: String,
    avatar_url: String,
    chatwork_id: String,
    organization_name: String,
    department: String,
}

fn fill_if_empty(target: &mut String, candidate: &str) {
    let trimmed = candidate.trim();
    if target.trim().is_empty() && !trimmed.is_empty() {
        *target = trimmed.to_string();
    }
}

fn fill_name_if_better(target: &mut String, candidate: &str) {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return;
    }
    let cur_placeholder = target.trim().is_empty() || target.starts_with("User #");
    let cand_placeholder = trimmed.starts_with("User #");
    if cur_placeholder && (!cand_placeholder || target.trim().is_empty()) {
        *target = trimmed.to_string();
    }
}

/// Resolve full account metadata (name, avatar, `@chatwork_id`, org, department) across
/// `my_profile`, `known_accounts`, `room_members` (active room first, then all rooms), and `contacts`.
fn resolve_account_info(
    state: &NativeAppState,
    account_id: u64,
    room_id: u64,
) -> ResolvedAccountInfo {
    let mut info = ResolvedAccountInfo::default();

    if let Some(me) = &state.my_profile {
        if me.account_id == account_id {
            fill_name_if_better(&mut info.name, &me.name);
            fill_if_empty(&mut info.avatar_url, &me.avatar_url);
            fill_if_empty(&mut info.chatwork_id, &me.chatwork_id);
            fill_if_empty(&mut info.organization_name, &me.organization_name);
            fill_if_empty(&mut info.department, &me.department);
        }
    }

    if let Some(acc) = state.known_accounts.get(&account_id) {
        fill_name_if_better(&mut info.name, &acc.name);
        fill_if_empty(&mut info.avatar_url, &acc.avatar_url);
        fill_if_empty(&mut info.chatwork_id, &acc.chatwork_id);
        fill_if_empty(&mut info.organization_name, &acc.organization_name);
        fill_if_empty(&mut info.department, &acc.department);
    }

    if let Some(m) = state
        .members_for_room(room_id)
        .iter()
        .find(|m| m.account_id == account_id)
    {
        fill_name_if_better(&mut info.name, &m.name);
        fill_if_empty(&mut info.avatar_url, &m.avatar_url);
        fill_if_empty(&mut info.chatwork_id, &m.chatwork_id);
        fill_if_empty(&mut info.organization_name, &m.organization_name);
        fill_if_empty(&mut info.department, &m.department);
    }

    if info.name.is_empty()
        || info.name.starts_with("User #")
        || info.avatar_url.is_empty()
        || info.chatwork_id.is_empty()
        || (info.organization_name.is_empty() && info.department.is_empty())
    {
        for members in state.room_members.values() {
            if let Some(m) = members.iter().find(|m| m.account_id == account_id) {
                fill_name_if_better(&mut info.name, &m.name);
                fill_if_empty(&mut info.avatar_url, &m.avatar_url);
                fill_if_empty(&mut info.chatwork_id, &m.chatwork_id);
                fill_if_empty(&mut info.organization_name, &m.organization_name);
                fill_if_empty(&mut info.department, &m.department);
            }
        }
    }

    if let Some(c) = state.contacts.iter().find(|c| c.account_id == account_id) {
        fill_name_if_better(&mut info.name, &c.name);
        fill_if_empty(&mut info.avatar_url, &c.avatar_url);
        fill_if_empty(&mut info.chatwork_id, &c.chatwork_id);
        fill_if_empty(&mut info.organization_name, &c.organization_name);
        fill_if_empty(&mut info.department, &c.department);
    }

    if info.name.is_empty() {
        info.name = state.resolve_account_name(account_id);
    }
    if info.avatar_url.is_empty() {
        info.avatar_url = state.resolve_account_avatar_url(account_id);
    }

    info
}

/// Format rich multi-line hover tooltip displaying Name, `@chatwork_id`, and Organization/Department.
fn format_rich_user_tooltip(info: &ResolvedAccountInfo) -> String {
    let mut lines: Vec<String> = Vec::with_capacity(2);
    let name = info.name.trim();
    let cid = info.chatwork_id.trim().trim_start_matches('@');

    if !name.is_empty() && !cid.is_empty() {
        lines.push(format!("{name} (@{cid})"));
    } else if !name.is_empty() {
        lines.push(name.to_string());
    } else if !cid.is_empty() {
        lines.push(format!("@{cid}"));
    }

    let org = info.organization_name.trim();
    let dept = info.department.trim();
    if !org.is_empty() && !dept.is_empty() && !org.eq_ignore_ascii_case(dept) {
        lines.push(format!("{org} · {dept}"));
    } else if !org.is_empty() {
        lines.push(org.to_string());
    } else if !dept.is_empty() {
        lines.push(dept.to_string());
    }

    lines.join("\n")
}

/// Render a rich profile hover tooltip with circular avatar + Name + `@chatwork_id` + org/dept.
fn render_rich_user_tooltip<'a>(
    state: &'a NativeAppState,
    content: impl Into<Element<'a, UiMessage>>,
    account_id: u64,
    info: &ResolvedAccountInfo,
) -> Element<'a, UiMessage> {
    let tip_text = format_rich_user_tooltip(info);
    if tip_text.is_empty() {
        return content.into();
    }
    let tip_box = container(
        row![
            render_avatar(state, &info.avatar_url, account_id, &info.name, 22.0),
            text(tip_text)
                .size(12.0)
                .font(theme::active_ui_font())
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(7.0)
        .align_y(alignment::Vertical::Center),
    )
    .padding([5, 9])
    .style(theme::tooltip_box);

    tooltip(content, tip_box, tooltip::Position::Top)
        .gap(4.0)
        .into()
}

/// Returns `true` when `next_node` already supplies the tagged user's name (either a matching
/// `[pname:aid]` / `[piconname:aid]` node or `BbNode::Text` starting with the user's real name).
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
        _ => next_text_starts_with_name(next_node, resolved_name),
    }
}

/// Returns `true` ONLY when `next_node` is `BbNode::Text` that ALREADY begins with the
/// user's real resolved name (trimmed, case-insensitive, non-placeholder `"User #..."`).
/// Prevents hiding the tagged user's name when arbitrary text follows `[To:aid]` or `[rp]`.
fn next_text_starts_with_name(next_node: Option<&BbNode>, resolved_name: &str) -> bool {
    let name_trimmed = resolved_name.trim();
    if name_trimmed.is_empty() || name_trimmed.starts_with("User #") {
        return false;
    }
    let Some(BbNode::Text(next_text)) = next_node else {
        return false;
    };
    let next_trimmed = next_text.trim_start();
    if next_trimmed.is_empty() {
        return false;
    }
    next_trimmed
        .to_lowercase()
        .starts_with(&name_trimmed.to_lowercase())
}

fn is_inline_widget_node(node: &BbNode) -> bool {
    matches!(
        node,
        BbNode::To { .. }
            | BbNode::Reply { .. }
            | BbNode::Picon { .. }
            | BbNode::Pname { .. }
            | BbNode::Emoticon { .. }
    )
}

/// Render an inline run of `BbNode`s:
/// - Plain lines (text, links, `[toall]`, emoticons) render as a single lightweight `rich_text`.
/// - Lines containing `[To:aid]`, `[rp]`, or `[picon]` render through `render_inline_line_with_widgets`
///   with authentic Chatwork Web chips (badge + 18px circular avatar + smart user name + rich hover tooltip).
fn render_inline_run<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    nodes: &[BbNode],
    room_id: u64,
    text_size: f32,
    is_title: bool,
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

    let has_inline_widget = trimmed.iter().any(is_inline_widget_node);
    if !has_inline_widget {
        let spans = build_rich_spans(state, p, lang, trimmed, room_id, text_size, is_title);
        if spans.is_empty() {
            return None;
        }
        return Some(make_rich_text_widget(spans, p, text_size, is_title));
    }

    // Group contiguous plain lines into single `rich_text` blocks while rendering lines
    // containing `[To:aid]`, `[rp]`, or `[picon]` with inline avatar/badge/tooltip widgets.
    let mut out_blocks: Vec<Element<'a, UiMessage>> = Vec::new();
    let mut plain_start: Option<usize> = None;
    let mut plain_end: usize = 0;

    let flush_plain = |plain_start: &mut Option<usize>,
                       plain_end: usize,
                       out: &mut Vec<Element<'a, UiMessage>>| {
        if let Some(ps) = plain_start.take() {
            let mut s_i = ps;
            let mut e_i = plain_end;
            while s_i < e_i && matches!(trimmed[s_i], BbNode::LineBreak) {
                s_i += 1;
            }
            while e_i > s_i && matches!(trimmed[e_i - 1], BbNode::LineBreak) {
                e_i -= 1;
            }
            if s_i < e_i {
                let spans = build_rich_spans(
                    state,
                    p,
                    lang,
                    &trimmed[s_i..e_i],
                    room_id,
                    text_size,
                    is_title,
                );
                if !spans.is_empty() {
                    out.push(make_rich_text_widget(spans, p, text_size, is_title));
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
                    state, p, lang, line_slice, room_id, text_size, is_title,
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
        Some(column(out_blocks).spacing(4.0).width(Length::Shrink).into())
    }
}

fn render_inline_line_with_widgets<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    line_nodes: &[BbNode],
    room_id: u64,
    text_size: f32,
    is_title: bool,
) -> Element<'a, UiMessage> {
    let mut items: Vec<Element<'a, UiMessage>> = Vec::new();
    let mut seg_start = 0;

    let push_text_seg = |seg: &[BbNode],
                         after_widget: bool,
                         before_widget: bool,
                         items: &mut Vec<Element<'a, UiMessage>>| {
        if seg.is_empty() {
            return;
        }
        // Skip purely whitespace runs between adjacent inline chips (`row.spacing` handles gaps)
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
                    let trimmed = first.trim_start_matches([' ', '\t']);
                    *first = trimmed.to_string();
                }
            }
            if before_widget {
                if let Some(BbNode::Text(last)) = v.last_mut() {
                    let trimmed = last.trim_end_matches([' ', '\t']);
                    *last = trimmed.to_string();
                }
            }
            owned_nodes = v;
            &owned_nodes
        } else {
            seg
        };
        let spans = build_rich_spans(state, p, lang, effective_seg, room_id, text_size, is_title);
        if !spans.is_empty() {
            items.push(make_rich_text_widget(spans, p, text_size, is_title));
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
            BbNode::To { account_id } => {
                let info = resolve_account_info(state, *account_id, room_id);
                let show_name = !next_node_supplies_name(
                    line_nodes.get(idx + 1),
                    *account_id,
                    &info.name,
                );

                let to_badge = container(
                    text("TO")
                        .size((text_size - 3.0).max(10.0))
                        .font(theme::font_bold())
                        .color(p.tag_to_fg),
                )
                .padding([1, 5])
                .style(theme::to_pill);

                let av = render_avatar(state, &info.avatar_url, *account_id, &info.name, 18.0);
                let mut chip = row![to_badge, av]
                    .spacing(4.0)
                    .align_y(alignment::Vertical::Center);

                if show_name {
                    chip = chip.push(
                        text(info.name.clone())
                            .size(text_size)
                            .font(theme::font_semibold())
                            .color(p.text_primary)
                            .shaping(text::Shaping::Advanced),
                    );
                }

                let chip_el: Element<'a, UiMessage> = if *account_id > 0 {
                    button(chip)
                        .padding([1, 3])
                        .style(theme::ghost_button)
                        .on_press(UiMessage::OpenMemberActionModal {
                            account_id: *account_id,
                            room_id: Some(room_id),
                        })
                        .into()
                } else {
                    chip.into()
                };

                let tip = format_rich_user_tooltip(&info);
                if tip.is_empty() {
                    items.push(chip_el);
                } else {
                    items.push(styled_tooltip(chip_el, tip, tooltip::Position::Top));
                }
            }

            BbNode::Reply {
                account_id,
                room_id: target_room_id,
                message_id,
            } => {
                let info = resolve_account_info(state, *account_id, room_id);
                let show_name = !next_node_supplies_name(
                    line_nodes.get(idx + 1),
                    *account_id,
                    &info.name,
                );
                let web_ui = theme::is_chatwork_web_ui_mode();

                let re_btn = if web_ui {
                    // Iconic 2-part Chatwork Web split Reply pill: `[↩ RE | Replied to]`
                    let left_bg = if p.is_dark {
                        theme::hex(0x007A61)
                    } else {
                        theme::hex(0x57CAB3)
                    };
                    let left_fg = if p.is_dark {
                        Color::WHITE
                    } else {
                        theme::hex(0x004235)
                    };
                    let right_bg = if p.is_dark {
                        theme::hex(0x182D46)
                    } else {
                        theme::hex(0xF8FAFC)
                    };
                    let right_fg = if p.is_dark {
                        theme::hex(0xDCE0E5)
                    } else {
                        theme::hex(0x242424)
                    };
                    let frame_border = if p.is_dark {
                        theme::hex(0x36506E)
                    } else {
                        theme::hex(0x899FB8)
                    };
                    let left_half = container(
                        text("↩ RE")
                            .size(10.0)
                            .font(theme::font_bold())
                            .color(left_fg)
                            .shaping(text::Shaping::Advanced),
                    )
                    .padding([1, 5])
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(left_bg)),
                        ..container::Style::default()
                    });
                    let right_half = container(
                        text("Replied to")
                            .size(10.0)
                            .font(theme::active_ui_font())
                            .color(right_fg)
                            .shaping(text::Shaping::Advanced),
                    )
                    .padding([1, 6])
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(right_bg)),
                        ..container::Style::default()
                    });
                    let split_pill = container(
                        row![left_half, right_half]
                            .spacing(0.0)
                            .align_y(alignment::Vertical::Center),
                    )
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(right_bg)),
                        border: Border {
                            color: frame_border,
                            width: 1.0,
                            radius: 2.0.into(),
                        },
                        shadow: iced::Shadow::default(),
                        snap: true,
                        ..container::Style::default()
                    });
                    button(split_pill)
                        .padding(0)
                        .style(theme::ghost_button)
                        .on_press(UiMessage::JumpToMessage {
                            room_id: *target_room_id,
                            message_id: message_id.clone(),
                        })
                } else {
                    let re_badge = container(
                        text("↩ RE")
                            .size((text_size - 3.0).max(10.0))
                            .font(theme::font_bold())
                            .color(p.tag_reply_fg)
                            .shaping(text::Shaping::Advanced),
                    )
                    .padding([1, 5])
                    .style(theme::reply_pill);

                    button(re_badge)
                        .padding([1, 3])
                        .style(theme::ghost_button)
                        .on_press(UiMessage::JumpToMessage {
                            room_id: *target_room_id,
                            message_id: message_id.clone(),
                        })
                };

                let av = render_avatar(state, &info.avatar_url, *account_id, &info.name, 18.0);
                let mut author_row = row![av]
                    .spacing(4.0)
                    .align_y(alignment::Vertical::Center);

                if show_name {
                    author_row = author_row.push(
                        text(info.name.clone())
                            .size(text_size)
                            .font(theme::font_semibold())
                            .color(p.text_primary)
                            .shaping(text::Shaping::Advanced),
                    );
                }

                let author_el: Element<'a, UiMessage> = if *account_id > 0 {
                    button(author_row)
                        .padding([1, 3])
                        .style(theme::ghost_button)
                        .on_press(UiMessage::OpenMemberActionModal {
                            account_id: *account_id,
                            room_id: Some(room_id),
                        })
                        .into()
                } else {
                    author_row.into()
                };

                let tip = format_rich_user_tooltip(&info);
                let author_with_tip = if tip.is_empty() {
                    author_el
                } else {
                    styled_tooltip(author_el, tip, tooltip::Position::Top)
                };

                items.push(
                    row![re_btn, author_with_tip]
                        .spacing(3.0)
                        .align_y(alignment::Vertical::Center)
                        .into(),
                );
            }

            BbNode::Picon {
                account_id,
                with_name,
            } => {
                let info = resolve_account_info(state, *account_id, room_id);
                let av = render_avatar(state, &info.avatar_url, *account_id, &info.name, 18.0);
                let picon_inner: Element<'a, UiMessage> = if *with_name {
                    row![
                        av,
                        text(info.name.clone())
                            .size(text_size)
                            .font(theme::font_semibold())
                            .color(p.text_primary)
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(4.0)
                    .align_y(alignment::Vertical::Center)
                    .into()
                } else {
                    av
                };
                let picon_el: Element<'a, UiMessage> = if *account_id > 0 {
                    button(picon_inner)
                        .padding([1, 3])
                        .style(theme::ghost_button)
                        .on_press(UiMessage::OpenMemberActionModal {
                            account_id: *account_id,
                            room_id: Some(room_id),
                        })
                        .into()
                } else {
                    picon_inner
                };

                items.push(render_rich_user_tooltip(state, picon_el, *account_id, &info));
            }

            BbNode::Pname { account_id } => {
                let info = resolve_account_info(state, *account_id, room_id);
                let name_text = text(info.name.clone())
                    .size(text_size)
                    .font(theme::font_semibold())
                    .color(p.text_primary)
                    .shaping(text::Shaping::Advanced);
                let name_el: Element<'a, UiMessage> = if *account_id > 0 {
                    button(name_text)
                        .padding([1, 3])
                        .style(theme::ghost_button)
                        .on_press(UiMessage::OpenMemberActionModal {
                            account_id: *account_id,
                            room_id: Some(room_id),
                        })
                        .into()
                } else {
                    name_text.into()
                };

                items.push(render_rich_user_tooltip(state, name_el, *account_id, &info));
            }

            BbNode::Emoticon { code, emoji, label } => {
                let icon_el = render_animated_emoticon_icon(state, code, emoji, 20.0);
                let tip = if label.trim().is_empty() {
                    code.clone()
                } else {
                    format!("{label} ({code})")
                };
                items.push(styled_tooltip(icon_el, tip, tooltip::Position::Top));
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

fn make_rich_text_widget<'a>(
    spans: Vec<text::Span<'a, BbLink, Font>>,
    p: &ChatworkPalette,
    text_size: f32,
    is_title: bool,
) -> Element<'a, UiMessage> {
    rich_text(spans)
        .size(text_size)
        .line_height(1.48)
        .color(p.text_primary)
        .font(if is_title {
            theme::font_semibold()
        } else {
            theme::active_ui_font()
        })
        .wrapping(text::Wrapping::WordOrGlyph)
        .on_link_click(|link| match link {
            BbLink::Url(url) => UiMessage::OpenExternalUrl(url),
            BbLink::JumpToMessage {
                room_id,
                message_id,
            } => UiMessage::JumpToMessage {
                room_id,
                message_id,
            },
        })
        .into()
}

fn build_rich_spans<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    nodes: &[BbNode],
    room_id: u64,
    text_size: f32,
    is_title: bool,
) -> Vec<text::Span<'a, BbLink, Font>> {
    let s = strings(lang);
    let ui_font = theme::active_ui_font();
    let mut spans: Vec<text::Span<'a, BbLink, Font>> = Vec::with_capacity(nodes.len() * 2);

    for (idx, node) in nodes.iter().enumerate() {
        match node {
            BbNode::Text(t) => {
                if t.is_empty() {
                    continue;
                }
                let sp = span(t.clone())
                    .color(p.text_primary)
                    .font(if is_title {
                        theme::font_semibold()
                    } else {
                        ui_font
                    });
                spans.push(sp);
            }
            BbNode::LineBreak => {
                spans.push(span("\n".to_string()));
            }
            BbNode::Link { url } => {
                spans.push(
                    span(url.clone())
                        .font(ui_font)
                        .color(p.accent_primary)
                        .link(BbLink::Url(url.clone())),
                );
            }
            BbNode::To { account_id } => {
                let info = resolve_account_info(state, *account_id, room_id);
                let pill_text =
                    if next_node_supplies_name(nodes.get(idx + 1), *account_id, &info.name) {
                        " TO ".to_string()
                    } else {
                        format!(" TO {} ", info.name)
                    };
                spans.push(
                    span(pill_text)
                        .size((text_size - 2.0).max(10.5))
                        .font(theme::font_bold())
                        .color(p.tag_to_fg)
                        .background(p.tag_to_bg)
                        .border(border::rounded(3.0))
                        .padding(Padding {
                            top: 1.0,
                            right: 3.0,
                            bottom: 1.0,
                            left: 3.0,
                        }),
                );
                spans.push(span(" ".to_string()));
            }
            BbNode::ToAll => {
                spans.push(
                    span(" TO ALL ".to_string())
                        .size((text_size - 2.0).max(10.5))
                        .font(theme::font_bold())
                        .color(p.tag_to_fg)
                        .background(p.tag_to_bg)
                        .border(border::rounded(3.0))
                        .padding(Padding {
                            top: 1.0,
                            right: 3.0,
                            bottom: 1.0,
                            left: 3.0,
                        }),
                );
                spans.push(span(" ".to_string()));
            }
            BbNode::Reply {
                account_id,
                room_id: target_room_id,
                message_id,
            } => {
                let info = resolve_account_info(state, *account_id, room_id);
                let pill_text =
                    if next_node_supplies_name(nodes.get(idx + 1), *account_id, &info.name) {
                        " ↩ RE ".to_string()
                    } else {
                        format!(" ↩ RE {} ", info.name)
                    };
                spans.push(
                    span(pill_text)
                        .size((text_size - 2.0).max(10.5))
                        .font(theme::font_bold())
                        .color(p.tag_reply_fg)
                        .background(p.tag_reply_bg)
                        .border(border::rounded(3.0))
                        .padding(Padding {
                            top: 1.0,
                            right: 3.0,
                            bottom: 1.0,
                            left: 3.0,
                        })
                        .link(BbLink::JumpToMessage {
                            room_id: *target_room_id,
                            message_id: message_id.clone(),
                        }),
                );
                spans.push(span(" ".to_string()));
            }
            BbNode::Pname { account_id } => {
                let info = resolve_account_info(state, *account_id, room_id);
                spans.push(
                    span(info.name)
                        .font(theme::font_semibold())
                        .color(p.text_primary),
                );
            }
            BbNode::Emoticon { emoji, .. } => {
                spans.push(span((*emoji).to_string()).size(text_size + 1.5));
            }
            BbNode::SystemText { key } => {
                let localized = lookup_dtext(key, lang.code());
                spans.push(span(localized).font(ui_font).color(p.text_secondary));
            }
            BbNode::Deleted => {
                spans.push(
                    span(s.deleted_message.to_string())
                        .font(ui_font)
                        .color(p.text_muted),
                );
            }
            _ => {}
        }
    }

    spans
}

/// Compute aspect-preserving `(target_w, target_h)` for inline chat media previews:
/// - Never overflows `max_w` or `max_h` (so wide panoramas & tall portraits fit cleanly).
/// - Never upscales small images beyond `1.5x` their natural pixel size (preventing pixelation).
fn fit_media_preview_dimensions(
    natural_w: u32,
    natural_h: u32,
    max_w: f32,
    max_h: f32,
) -> (f32, f32) {
    let max_w = max_w.max(64.0);
    let max_h = max_h.max(64.0);
    if natural_w == 0 || natural_h == 0 {
        return (max_w.min(240.0), max_h.min(180.0));
    }
    let nw = natural_w as f32;
    let nh = natural_h as f32;
    let fit_scale = (max_w / nw).min(max_h / nh);
    let scale = fit_scale.min(1.5);
    let target_w = (nw * scale).round().clamp(32.0, max_w);
    let target_h = (nh * scale).round().clamp(32.0, max_h);
    (target_w, target_h)
}

/// Unified Chatwork inline media block for `[preview id=FID]` + `[download:FID]` pairs
/// and image attachments: shows the real loaded `iced::widget::image` handle (clickable for
/// full-size preview), a clean loading shimmer placeholder while fetching, plus integrated
/// filename/size/Preview/Save As footer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_media_card<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    lang: Language,
    room_id: u64,
    file_id: u64,
    filename_opt: Option<&str>,
    height: Option<u32>,
    file_meta: Option<&FileItem>,
) -> Element<'a, UiMessage> {
    let display_name = filename_opt
        .filter(|name| !name.trim().is_empty())
        .map(str::to_string)
        .or_else(|| file_meta.map(|f| f.filename.clone()))
        .unwrap_or_else(|| format!("image_{file_id}"));

    let loaded_handle = state.file_preview_handle(file_id, room_id);
    let is_loading = is_file_media_loading(state, file_id, file_meta);
    let display_h = height.unwrap_or(200).clamp(120, 260) as f32;
    let max_w = (state.effective_center_width() * 0.52).clamp(180.0, 380.0);
    let max_h = display_h.clamp(120.0, 260.0);

    // 1. Top visual preview area (aspect-preserving, strictly bounded, never distorted/overflowing)
    let preview_visual: Element<'a, UiMessage> = if let Some(handle) = loaded_handle {
        let img_el: Element<'a, UiMessage> = match handle {
            image::Handle::Rgba {
                width,
                height: nat_h,
                ..
            } => {
                let (target_w, target_h) =
                    fit_media_preview_dimensions(*width, *nat_h, max_w, max_h);
                image(handle.clone())
                    .width(Length::Fixed(target_w))
                    .height(Length::Fixed(target_h))
                    .content_fit(ContentFit::Contain)
                    .filter_method(image::FilterMethod::Linear)
                    .border_radius(6.0)
                    .into()
            }
            _ => container(
                image(handle.clone())
                    .width(Length::Fill)
                    .content_fit(ContentFit::Contain)
                    .filter_method(image::FilterMethod::Linear)
                    .border_radius(6.0),
            )
            .max_width(max_w)
            .max_height(max_h)
            .clip(true)
            .into(),
        };

        let img_btn = button(img_el)
            .padding(0)
            .style(theme::ghost_button)
            .on_press(UiMessage::OpenInlineFilePreview { room_id, file_id });

        container(img_btn)
            .width(Length::Fill)
            .max_width(max_w)
            .max_height(max_h)
            .center_x(Length::Fill)
            .clip(true)
            .into()
    } else if is_loading {
        let loading_label = match lang {
            Language::Vi => "Đang tải ảnh xem trước…",
            Language::Ja => "プレビューを読み込み中…",
            Language::En => "Loading image preview…",
        };
        let placeholder_box = container(
            column![
                icons::icon(icons::image_file(), 24.0, p.text_muted),
                text(loading_label)
                    .size(12.0)
                    .font(theme::active_ui_font())
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6.0)
            .align_x(alignment::Horizontal::Center),
        )
        .width(Length::Fill)
        .height(Length::Fixed(display_h.clamp(100.0, 150.0)))
        .center_x(Length::Fill)
        .center_y(Length::Fixed(display_h.clamp(100.0, 150.0)))
        .style(theme::media_placeholder);

        button(placeholder_box)
            .width(Length::Fill)
            .padding(0)
            .style(theme::ghost_button)
            .on_press(UiMessage::OpenInlineFilePreview { room_id, file_id })
            .into()
    } else {
        let open_hint = match lang {
            Language::Vi => "Bấm để xem trước ảnh",
            Language::Ja => "クリックして画像を表示",
            Language::En => "Click to preview image",
        };
        let placeholder_box = container(
            row![
                icons::icon(icons::image_file(), 20.0, p.accent_primary),
                column![
                    text(display_name.clone())
                        .size(12.0)
                        .font(theme::font_semibold())
                        .color(p.text_primary)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                    text(open_hint)
                        .size(11.0)
                        .font(theme::active_ui_font())
                        .color(p.accent_primary)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(2.0),
            ]
            .spacing(10.0)
            .align_y(alignment::Vertical::Center),
        )
        .width(Length::Fill)
        .padding([12, 14])
        .style(theme::media_placeholder);

        button(placeholder_box)
            .width(Length::Fill)
            .padding(0)
            .style(theme::ghost_button)
            .on_press(UiMessage::OpenInlineFilePreview { room_id, file_id })
            .into()
    };

    // 2. Footer bar with filename, metadata, Preview & Save As Download buttons
    let mut meta_parts: Vec<String> = Vec::new();
    if let Some(meta) = file_meta {
        if meta.filesize > 0 {
            meta_parts.push(format_file_size(meta.filesize));
        }
        if !meta.uploader_name.is_empty() {
            meta_parts.push(meta.uploader_name.clone());
        }
    }
    let meta_str = if meta_parts.is_empty() {
        format!("ID #{file_id}")
    } else {
        meta_parts.join(" · ")
    };

    let name_btn = button(
        text(display_name.clone())
            .size(12.0)
            .font(theme::font_semibold())
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    )
    .padding(0)
    .style(theme::link_button)
    .on_press(UiMessage::OpenInlineFilePreview { room_id, file_id });

    let preview_btn = button(icons::icon(icons::preview(), 14.0, p.text_secondary))
        .padding([4, 5])
        .style(theme::ghost_button)
        .on_press(UiMessage::OpenInlineFilePreview { room_id, file_id });

    let download_btn = button(icons::icon(icons::download(), 14.0, p.accent_primary))
        .padding([4, 5])
        .style(theme::ghost_button)
        .on_press(UiMessage::DownloadFile {
            room_id,
            file_id,
            filename: display_name,
        });

    let footer_row = row![
        column![
            name_btn,
            text(meta_str)
                .size(10.5)
                .font(theme::active_ui_font())
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(1.0)
        .width(Length::Fill),
        preview_btn,
        download_btn,
    ]
    .spacing(8.0)
    .align_y(alignment::Vertical::Center)
    .width(Length::Fill);

    container(
        column![preview_visual, footer_row]
            .spacing(6.0)
            .width(Length::Fill),
    )
    .max_width(max_w + 20.0)
    .padding([8, 10])
    .style(theme::subtle_card)
    .into()
}

/// Render a non-image `[download:id]filename[/download]` or file attachment card.
pub(crate) fn render_attachment_card<'a>(
    state: &'a NativeAppState,
    p: &ChatworkPalette,
    room_id: u64,
    file_id: u64,
    filename: &str,
    file_meta: Option<&FileItem>,
) -> Element<'a, UiMessage> {
    let display_name = if filename.trim().is_empty() {
        file_meta
            .map(|f| f.filename.clone())
            .unwrap_or_else(|| format!("file_{file_id}"))
    } else {
        filename.to_string()
    };

    let is_image = is_file_image(&display_name, file_meta);
    let thumb_handle = state.file_preview_handle(file_id, room_id);

    let left_visual: Element<'a, UiMessage> = if let Some(handle) = thumb_handle {
        image(handle.clone())
            .width(Length::Fixed(38.0))
            .height(Length::Fixed(38.0))
            .content_fit(ContentFit::Cover)
            .filter_method(image::FilterMethod::Linear)
            .border_radius(4.0)
            .into()
    } else {
        container(icons::icon(
            if is_image {
                icons::image_file()
            } else {
                icons::files()
            },
            18.0,
            p.accent_primary,
        ))
        .width(Length::Fixed(36.0))
        .height(Length::Fixed(36.0))
        .center_x(Length::Fixed(36.0))
        .center_y(Length::Fixed(36.0))
        .style(theme::card)
        .into()
    };

    let mut meta_parts: Vec<String> = Vec::new();
    if let Some(meta) = file_meta {
        if meta.filesize > 0 {
            meta_parts.push(format_file_size(meta.filesize));
        }
        if !meta.uploader_name.is_empty() {
            meta_parts.push(meta.uploader_name.clone());
        }
    }
    let meta_str = if meta_parts.is_empty() {
        format!("ID #{file_id}")
    } else {
        meta_parts.join(" · ")
    };

    let name_btn = button(
        text(display_name.clone())
            .size(13.0)
            .font(theme::font_semibold())
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    )
    .padding(0)
    .style(theme::link_button)
    .on_press(UiMessage::OpenInlineFilePreview { room_id, file_id });

    let details = column![
        name_btn,
        text(meta_str)
            .size(11.0)
            .font(theme::active_ui_font())
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(2.0)
    .width(Length::Fill);

    let preview_btn = button(icons::icon(icons::preview(), 14.0, p.text_secondary))
        .padding([5, 6])
        .style(theme::ghost_button)
        .on_press(UiMessage::OpenInlineFilePreview { room_id, file_id });

    let download_btn = button(icons::icon(icons::download(), 14.0, p.accent_primary))
        .padding([5, 6])
        .style(theme::ghost_button)
        .on_press(UiMessage::DownloadFile {
            room_id,
            file_id,
            filename: display_name,
        });

    let card_row = row![left_visual, details, preview_btn, download_btn]
        .spacing(10.0)
        .align_y(alignment::Vertical::Center);

    container(card_row)
        .max_width(440.0)
        .padding([8, 10])
        .style(theme::subtle_card)
        .into()
}

/// Recursively collect `[code]` blocks (used when full-page translation hides original prose).
pub(crate) fn collect_code_nodes(nodes: &[BbNode]) -> Vec<BbNode> {
    let mut out = Vec::new();
    for node in nodes {
        match node {
            BbNode::Code { .. } => out.push(node.clone()),
            BbNode::Info { title, body } => {
                if let Some(t) = title {
                    out.extend(collect_code_nodes(t));
                }
                out.extend(collect_code_nodes(body));
            }
            BbNode::Quote { body, .. } | BbNode::Task { body, .. } => {
                out.extend(collect_code_nodes(body));
            }
            _ => {}
        }
    }
    out
}

/// Recursively collect file IDs already rendered via `[download:id]` or `[preview id=...]`.
pub(crate) fn collect_download_file_ids(nodes: &[BbNode]) -> HashSet<u64> {
    let mut ids = HashSet::new();
    for node in nodes {
        match node {
            BbNode::Download { file_id, .. } | BbNode::Preview { file_id, .. } => {
                ids.insert(*file_id);
            }
            BbNode::Info { title, body } => {
                if let Some(t) = title {
                    ids.extend(collect_download_file_ids(t));
                }
                ids.extend(collect_download_file_ids(body));
            }
            BbNode::Quote { body, .. } | BbNode::Task { body, .. } => {
                ids.extend(collect_download_file_ids(body));
            }
            _ => {}
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preparsed_mention_detection_and_code_extraction_work() {
        let mention_nodes = parse_bbcode("[info][title]Alert[/title][To:42] Hello[/info]");
        assert!(parsed_nodes_mention_user(&mention_nodes, 42));
        assert!(!parsed_nodes_mention_user(&mention_nodes, 99));
        assert!(!parsed_nodes_mention_user(&mention_nodes, 0));

        let toall_nodes = parse_bbcode("[toall]\nEveryone");
        assert!(parsed_nodes_mention_user(&toall_nodes, 99));

        let reply_nodes = parse_bbcode("[rp aid=77 to=100-555]Thanks!");
        assert!(parsed_nodes_mention_user(&reply_nodes, 77));
        assert!(!parsed_nodes_mention_user(&reply_nodes, 100));

        let nested_code = parse_bbcode("[info][code]let x = 1;[/code][/info]");
        assert_eq!(collect_code_nodes(&nested_code).len(), 1);
    }

    #[test]
    fn to_and_reply_smart_name_prefix_and_rich_tooltip_work() {
        // Only omit inline name when following text already starts with the real user name
        let same_name = BbNode::Text(" Nguyễn Văn A\nCheck PR".to_string());
        assert!(next_text_starts_with_name(Some(&same_name), "Nguyễn Văn A"));
        assert!(next_text_starts_with_name(Some(&same_name), "nguyễn văn a"));

        let arbitrary_text = BbNode::Text(" Check PR giúp mình nhé".to_string());
        assert!(!next_text_starts_with_name(
            Some(&arbitrary_text),
            "Nguyễn Văn A"
        ));

        // Placeholder "User #123" must never suppress the name check
        let placeholder_text = BbNode::Text(" User #123 hi".to_string());
        assert!(!next_text_starts_with_name(
            Some(&placeholder_text),
            "User #123"
        ));
        assert!(!next_text_starts_with_name(None, "Nguyễn Văn A"));

        let rich = ResolvedAccountInfo {
            name: "Nguyễn Văn A".to_string(),
            avatar_url: String::new(),
            chatwork_id: "nguyenvana".to_string(),
            organization_name: "THK Holdings".to_string(),
            department: "Engineering".to_string(),
        };
        assert_eq!(
            format_rich_user_tooltip(&rich),
            "Nguyễn Văn A (@nguyenvana)\nTHK Holdings · Engineering"
        );

        let minimal = ResolvedAccountInfo {
            name: "Tanaka".to_string(),
            avatar_url: String::new(),
            chatwork_id: "@tanaka".to_string(),
            organization_name: "ACME".to_string(),
            department: "ACME".to_string(),
        };
        assert_eq!(format_rich_user_tooltip(&minimal), "Tanaka (@tanaka)\nACME");
    }

    #[test]
    fn bbcode_task_helpers_detect_mentions_icons_due_and_attachments() {
        let task_msg = "[info][title][dtext:task_added][/title][task aid=101,202 lt=1700000000 tt=date]Review [download:88]spec.pdf[/download][code]ok()[/code][/task][/info]";
        let nodes = parse_bbcode(task_msg);
        assert!(parsed_nodes_mention_user(&nodes, 101));
        assert!(parsed_nodes_mention_user(&nodes, 202));
        assert!(!parsed_nodes_mention_user(&nodes, 303));
        assert!(collect_download_file_ids(&nodes).contains(&88));
        assert_eq!(collect_code_nodes(&nodes).len(), 1);

        if let BbNode::Info {
            title: Some(title_nodes),
            body,
        } = &nodes[0]
        {
            assert_eq!(info_title_icon_kind(title_nodes), InfoTitleIcon::Task);
            assert!(is_block_node(&body[0]));
        } else {
            panic!("expected Info node wrapping Task");
        }

        let done_title = parse_bbcode("[dtext:task_done]");
        assert_eq!(info_title_icon_kind(&done_title), InfoTitleIcon::TaskDone);
        let generic_title = parse_bbcode("General Notice");
        assert_eq!(info_title_icon_kind(&generic_title), InfoTitleIcon::Info);

        // Date-only vs time formatting
        let date_str = format_bbcode_task_due(1700000000, Some("date"));
        assert_eq!(date_str.len(), 10); // DD/MM/YYYY
        let time_str = format_bbcode_task_due(1700000000, Some("time"));
        assert_eq!(time_str.len(), 16); // DD/MM/YYYY HH:MM
        assert!(format_bbcode_task_due(1700000000, Some("none")).is_empty());
        assert!(format_bbcode_task_due(0, Some("date")).is_empty());
    }

    #[test]
    fn readonly_select_key_binding_and_plain_flattener_work() {
        let focused = text_editor::Status::Focused { is_hovered: true };
        let make_kp = |k: keyboard::Key, mods: keyboard::Modifiers, txt: Option<&str>| {
            text_editor::KeyPress {
                key: k.clone(),
                modified_key: k,
                physical_key: keyboard::key::Physical::Unidentified(
                    keyboard::key::NativeCode::Unidentified,
                ),
                modifiers: mods,
                text: txt.map(|s| s.into()),
                status: focused,
            }
        };

        // Escape exits selection mode
        assert!(matches!(
            handle_readonly_select_key_binding(make_kp(
                keyboard::Key::Named(key::Named::Escape),
                keyboard::Modifiers::empty(),
                None
            )),
            Some(text_editor::Binding::Custom(
                UiMessage::ClearMessageTextSelect
            ))
        ));

        // Ctrl+C routes to CopySelectedMessageText
        assert!(matches!(
            handle_readonly_select_key_binding(make_kp(
                keyboard::Key::Character("c".into()),
                keyboard::Modifiers::COMMAND,
                None
            )),
            Some(text_editor::Binding::Custom(
                UiMessage::CopySelectedMessageText
            ))
        ));

        // Ctrl+A permits SelectAll
        assert!(matches!(
            handle_readonly_select_key_binding(make_kp(
                keyboard::Key::Character("a".into()),
                keyboard::Modifiers::COMMAND,
                None
            )),
            Some(text_editor::Binding::SelectAll)
        ));

        // Text edits (typing, Backspace, Enter) are strictly blocked
        assert!(handle_readonly_select_key_binding(make_kp(
            keyboard::Key::Character("x".into()),
            keyboard::Modifiers::empty(),
            Some("x")
        ))
        .is_none());
        assert!(handle_readonly_select_key_binding(make_kp(
            keyboard::Key::Named(key::Named::Backspace),
            keyboard::Modifiers::empty(),
            None
        ))
        .is_none());
        assert!(handle_readonly_select_key_binding(make_kp(
            keyboard::Key::Named(key::Named::Enter),
            keyboard::Modifiers::empty(),
            None
        ))
        .is_none());

        // Zero-regex plain flattener preserves readable text cleanly
        let state = NativeAppState::new(crate::config::AppConfig::default());
        let nodes = parse_bbcode("[info][title]Notice[/title]Xin chào\n[code]fn a() {}[/code][/info]");
        let plain = flatten_parsed_nodes_plain(&state, &nodes, 1, Language::Vi);
        assert!(plain.contains("Notice"));
        assert!(plain.contains("Xin chào"));
        assert!(plain.contains("fn a() {}"));
    }

    #[test]
    fn fit_media_preview_dimensions_preserves_aspect_and_bounds() {
        // Wide panorama: bounded by max_w, height scaled proportionally
        let (w, h) = fit_media_preview_dimensions(1600, 300, 380.0, 220.0);
        assert_eq!((w, h), (380.0, 71.0));

        // Tall portrait: bounded by max_h, width scaled proportionally
        let (w, h) = fit_media_preview_dimensions(400, 1200, 380.0, 240.0);
        assert_eq!((w, h), (80.0, 240.0));

        // Small icon: never upscaled beyond 1.5x natural size
        let (w, h) = fit_media_preview_dimensions(64, 64, 380.0, 220.0);
        assert_eq!((w, h), (96.0, 96.0));

        // Normal 4:3 photo: crisp fit inside max_h
        let (w, h) = fit_media_preview_dimensions(800, 600, 360.0, 220.0);
        assert_eq!((w, h), (293.0, 220.0));

        // Degenerate zero dimensions safely bounded
        let (w, h) = fit_media_preview_dimensions(0, 0, 360.0, 220.0);
        assert!(w <= 360.0 && h <= 220.0 && w > 0.0 && h > 0.0);
    }

    #[test]
    fn recognizes_image_filenames_and_collects_nested_file_ids() {
        assert!(is_image_filename("screenshot.PNG"));
        assert!(is_image_filename("photo.webp"));
        assert!(!is_image_filename("spec.pdf"));

        let nodes = parse_bbcode(
            "[info][title]Files[/title][preview id=77 ht=150][download:77]img.png[/download][/info]",
        );
        let ids = collect_download_file_ids(&nodes);
        assert!(ids.contains(&77));
        assert_eq!(ids.len(), 1);
    }

    #[test]
    fn pname_nodes_trigger_inline_widget_and_flatten_to_resolved_user_name() {
        let mut state = NativeAppState::new(crate::config::AppConfig::default());
        state.contacts.push(crate::ui::state::ContactItem {
            account_id: 55,
            name: "Nguyen Van A".to_string(),
            chatwork_id: "nguyenvana".to_string(),
            avatar_url: String::new(),
            organization_name: "THK".to_string(),
            department: "Engineering".to_string(),
            room_id: None,
        });

        let nodes = parse_bbcode("[picon:55][pname:55] đã hoàn thành task");
        assert!(nodes.iter().any(|n| matches!(n, BbNode::Pname { account_id: 55 })));
        assert!(is_inline_widget_node(&BbNode::Pname { account_id: 55 }));

        let plain = flatten_parsed_nodes_plain(&state, &nodes, 1, Language::Vi);
        assert_eq!(plain, "Nguyen Van A đã hoàn thành task");
        assert!(!plain.contains("pname"));

        // [To:55][pname:55] must not duplicate the user's name
        let to_pname = parse_bbcode("[To:55][pname:55] vui lòng kiểm tra");
        let to_plain = flatten_parsed_nodes_plain(&state, &to_pname, 1, Language::Vi);
        assert_eq!(to_plain, "TO Nguyen Van A vui lòng kiểm tra");
    }

    #[test]
    fn reaction_ui_exposes_all_six_quick_reactions_guards_deleted_and_prevents_compact_clip() {
        // 1. All 6 official Chatwork Web preset reactions appear on the hover bar
        let keys: Vec<&str> = hover_quick_reactions().iter().map(|&(k, _, _)| k).collect();
        assert_eq!(keys, vec!["roger", "bow", "cracker", "dance", "clap", "yes"]);

        // 2. Deleted messages suppress the reaction bar even if cached reactions exist
        let sample_reaction = ReactionItem {
            reaction_type: "roger".to_string(),
            emoji: "🫡".to_string(),
            count: 2,
            reacted_by_me: true,
            account_ids: vec![101, 202],
        };
        let mut msg = ChatMessage {
            message_id: "9001".to_string(),
            room_id: 42,
            account_id: 101,
            body: "ok".to_string(),
            reactions: vec![sample_reaction.clone()],
            is_deleted: false,
            ..ChatMessage::default()
        };
        assert!(should_show_reaction_bar(&msg));
        msg.is_deleted = true;
        assert!(!should_show_reaction_bar(&msg));
        msg.is_deleted = false;
        msg.reactions.clear();
        assert!(!should_show_reaction_bar(&msg));

        // 3. Compact & grouped hover bar top padding always fits inside minimum grouped row height
        let (c_top, c_bot, c_bar_top) = message_row_vertical_layout(true, true);
        let compact_grouped_min_h = c_top + 20.0 + c_bot + 1.0;
        assert_eq!(c_bar_top, 1.0);
        assert!(compact_grouped_min_h >= c_bar_top + 26.0);

        // 4. Extended picker exposes all 49 official live Chatwork reactions with valid CDN GIFs
        let all_49: Vec<&str> = extended_picker_reactions().map(|&(k, _, _)| k).collect();
        assert_eq!(all_49.len(), 49);
        for key in &all_49 {
            assert!(
                crate::domain::bbcode::emoticon_asset_filename_for_reaction(key).is_some(),
                "expected animated GIF asset mapping for reaction key {key}"
            );
        }

        // 5. Inline emoticons route through the inline widget pipeline for animated GIF playback
        assert!(is_inline_widget_node(&BbNode::Emoticon {
            code: ":)".to_string(),
            emoji: "😊",
            label: "Smile",
        }));

        // 6. Reaction pill tooltip text stays populated whether account_ids are present or empty
        let mut state = NativeAppState::new(crate::config::AppConfig::default());
        state.contacts.push(crate::ui::state::ContactItem {
            account_id: 101,
            name: "Alice".to_string(),
            chatwork_id: "alice".to_string(),
            avatar_url: String::new(),
            organization_name: String::new(),
            department: String::new(),
            room_id: None,
        });
        let tip_with_ids = reaction_pill_tooltip_text(&state, &sample_reaction);
        assert!(tip_with_ids.contains("Alice"));
        let empty_ids_reaction = ReactionItem {
            account_ids: Vec::new(),
            ..sample_reaction
        };
        assert_eq!(reaction_pill_tooltip_text(&state, &empty_ids_reaction), "Roger");
        let extra_reaction = ReactionItem {
            reaction_type: "wrySmile".to_string(),
            emoji: "😬".to_string(),
            count: 1,
            reacted_by_me: false,
            account_ids: Vec::new(),
        };
        assert_eq!(reaction_pill_tooltip_text(&state, &extra_reaction), "Wry Smile");

        // 7. Chatwork Web 100% (Maruni) row colors use authentic teal stripe, hairline, and steel sender name
        let light_p = theme::palette(false);
        let dark_p = theme::palette(true);
        assert_eq!(
            sender_display_name_color(&light_p, false, true),
            theme::hex(0x436475)
        );
        assert_eq!(
            sender_display_name_color(&dark_p, true, true),
            theme::hex(0x86A9BB)
        );
        assert_eq!(
            message_left_stripe_color(&light_p, false, true),
            theme::hex(0x57CAB3)
        );
        assert_eq!(
            message_left_stripe_color(&dark_p, false, true),
            theme::hex(0x00856A)
        );
        assert_eq!(message_row_hairline_color(&light_p, true), None);
        assert_eq!(message_row_hairline_color(&dark_p, true), None);
        assert_eq!(
            message_row_hairline_color(&light_p, false),
            Some(light_p.border_subtle)
        );
        assert_eq!(
            hover_toolbar_icon_color(&light_p, true),
            theme::hex(0x2A477F)
        );
        assert_eq!(
            hover_toolbar_icon_color(&dark_p, true),
            theme::hex(0x86A9BB)
        );
        assert_eq!(
            hover_toolbar_icon_color(&light_p, false),
            light_p.text_secondary
        );
    }
}
