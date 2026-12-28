//! Global Search modal (`Ctrl+Shift+K` / `⌘⇧K`) — searches messages across all rooms or a
//! selected room, highlights query matches in snippets, and jumps directly to
//! `(room_id, message_id)`.

use iced::widget::{
    button, column, container, image, pick_list, rich_text, row, rule, scrollable, space, span,
    text, text_input,
};
use iced::{Alignment, ContentFit, Element, Font, Length, Never, Padding};

use crate::api::ai_search::AnswerBlock;
use crate::domain::bbcode;
use crate::domain::i18n::Language;
use crate::domain::mention::normalize_search;
use crate::ui::icons;
use crate::ui::modals::{format_timestamp, modal_card, resolve_language, resolve_strings};
use crate::ui::state::{
    ChatworkAiSearch, ChatworkAiStatus, GlobalSearchModalState, NativeAppState, RoomType,
    SearchHit, UiMessage,
};
use crate::ui::theme::{self, ChatworkPalette};

#[derive(Debug, Clone, PartialEq, Eq)]
struct RoomChoice {
    room_id: Option<u64>,
    label: String,
}

impl std::fmt::Display for RoomChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

pub fn view<'a>(
    state: &'a NativeAppState,
    modal: &'a GlobalSearchModalState,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    if let Some(ai) = &modal.chatwork_ai {
        return view_chatwork_ai(state, ai, palette);
    }
    let s = resolve_strings(state);
    let lang = resolve_language(state);

    // Header row: search icon + title + OS-aware Ctrl+Shift+K / ⌘⇧K hint
    let shortcut_badge = if cfg!(target_os = "macos") {
        "⌘⇧K"
    } else {
        "Ctrl+Shift+K"
    };
    let header_title = row![
        icons::icon(icons::search(), 18.0, palette.accent_primary),
        text(s.search_title)
            .size(16)
            .font(theme::font_semibold())
            .color(palette.text_primary)
            .shaping(text::Shaping::Advanced),
        container(
            text(shortcut_badge)
                .size(11)
                .font(theme::font_mono())
                .shaping(text::Shaping::Advanced),
        )
        .padding([2, 6])
        .style(theme::muted_badge),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // Search input + Submit button
    let can_submit = !modal.loading && !modal.query.trim().is_empty();
    let mut submit_btn = button(
        row![
            icons::icon(icons::search(), 14.0, palette.text_on_accent),
            text(s.search)
                .size(13)
                .font(theme::font_semibold())
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([8, 14])
    .style(theme::primary_button);
    if can_submit {
        submit_btn = submit_btn.on_press(UiMessage::GlobalSearchSubmit);
    }

    let search_bar = row![
        text_input(s.search_messages_placeholder, &modal.query)
            .id(state.global_search_input_id.clone())
            .on_input(UiMessage::GlobalSearchQueryChanged)
            .on_submit(UiMessage::GlobalSearchSubmit)
            .padding([8, 12])
            .size(14)
            .width(Length::Fill)
            .style(theme::search_input),
        submit_btn,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // Scope filter pills (wrapping neatly) + room dropdown picker on the right
    let all_rooms_btn = button(
        text(s.search_all_rooms)
            .size(12)
            .shaping(text::Shaping::Advanced),
    )
    .padding([5, 10])
    .style(theme::filter_pill_button(modal.room_filter_id.is_none()))
    .on_press(UiMessage::GlobalSearchRoomFilterChanged(None));

    let mut scope_pills = row![all_rooms_btn].spacing(6).align_y(Alignment::Center);

    if let Some(active) = state.active_room() {
        let is_current = modal.room_filter_id == Some(active.room_id);
        let current_label = format!(
            "{}: {}",
            s.search_current_room,
            truncate_label(&active.name, 22)
        );
        scope_pills = scope_pills.push(
            button(
                text(current_label)
                    .size(12)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([5, 10])
            .style(theme::filter_pill_button(is_current))
            .on_press(UiMessage::GlobalSearchRoomFilterChanged(Some(
                active.room_id,
            ))),
        );
    }

    if let Some(sender_id) = modal.sender_filter_id {
        let sender_name = state.resolve_account_name(sender_id);
        let sender_label = match lang {
            Language::Vi => format!("Người gửi: {}", truncate_label(&sender_name, 18)),
            Language::Ja => format!("送信者: {}", truncate_label(&sender_name, 18)),
            Language::En => format!("Sender: {}", truncate_label(&sender_name, 18)),
        };
        scope_pills = scope_pills.push(
            container(
                row![
                    icons::icon(icons::user(), 12.0, palette.accent_primary),
                    text(sender_label)
                        .size(12)
                        .color(palette.text_primary)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([4, 9])
            .style(theme::subtle_card),
        );
    }

    // Full room pick_list selector
    let mut room_choices: Vec<RoomChoice> = Vec::with_capacity(state.rooms.len() + 1);
    room_choices.push(RoomChoice {
        room_id: None,
        label: s.search_all_rooms.to_string(),
    });
    for room in &state.rooms {
        room_choices.push(RoomChoice {
            room_id: Some(room.room_id),
            label: truncate_label(&room.name, 34),
        });
    }
    let selected_room_choice = room_choices
        .iter()
        .find(|c| c.room_id == modal.room_filter_id)
        .cloned()
        .or_else(|| room_choices.first().cloned());

    let room_picker = pick_list(room_choices, selected_room_choice, |choice| {
        UiMessage::GlobalSearchRoomFilterChanged(choice.room_id)
    })
    .text_size(12)
    .padding([5, 10])
    .width(Length::Fixed(200.0))
    .style(theme::chatwork_pick_list)
    .menu_style(theme::chatwork_menu);

    let filter_row = row![
        container(scope_pills.wrap().vertical_spacing(6)).width(Length::Fill),
        room_picker,
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let ai_label = match lang {
        Language::Vi => "Tìm bằng Chatwork AI",
        Language::En => "Search with Chatwork AI",
        Language::Ja => "Chatwork AI で検索",
    };
    let ai_search = button(
        row![
            icons::icon(icons::sparkles(), 14.0, palette.accent_primary),
            text(ai_label).size(12).shaping(text::Shaping::Advanced),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([6, 9])
    .style(theme::secondary_button)
    .on_press(UiMessage::OpenChatworkAiSearch);

    let mut body_col = column![search_bar, ai_search, filter_row]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some(err) = &modal.error {
        body_col = body_col.push(
            container(
                row![
                    icons::icon(icons::alert(), 15.0, palette.danger),
                    text(err)
                        .size(13)
                        .color(palette.danger)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([8, 12])
            .style(theme::danger_banner),
        );
    }

    // Filter results by optional sender_filter_id as an extra safeguard
    let visible_hits: Vec<&SearchHit> = modal
        .results
        .iter()
        .filter(|hit| {
            modal
                .sender_filter_id
                .map(|sid| hit.account_id == sid)
                .unwrap_or(true)
        })
        .collect();

    // Status line
    let status_text = if modal.loading {
        s.loading.to_string()
    } else if !visible_hits.is_empty() {
        match lang {
            Language::Vi => format!("Tìm thấy {} kết quả", visible_hits.len()),
            Language::Ja => format!("{}件のメッセージが見つかりました", visible_hits.len()),
            Language::En => format!("{} matching messages", visible_hits.len()),
        }
    } else if modal.query.trim().is_empty() {
        match lang {
            Language::Vi => {
                "Nhập từ khóa và nhấn Enter để tìm tin nhắn trên các phòng chat.".to_string()
            }
            Language::Ja => "キーワードを入力してEnterキーでメッセージを検索します。".to_string(),
            Language::En => {
                "Type keywords and press Enter to search messages across rooms.".to_string()
            }
        }
    } else {
        s.search_no_results.to_string()
    };

    body_col = body_col
        .push(
            text(status_text)
                .size(12)
                .color(palette.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        )
        .push(rule::horizontal(1).style(theme::subtle_rule));

    // Results list area (`Length::Fill` inside viewport-clamped modal so Footer never clips)
    let results_area: Element<'_, UiMessage> = if modal.loading {
        container(
            column![
                icons::icon_rotated(
                    icons::refresh(),
                    22.0,
                    palette.accent_primary,
                    state.animation_spin_radians(),
                ),
                text(s.loading)
                    .size(13)
                    .color(palette.text_secondary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into()
    } else if visible_hits.is_empty() {
        let empty_hint = if modal.query.trim().is_empty() {
            match lang {
                Language::Vi => "Gợi ý: Lọc theo phòng hiện tại hoặc chọn phòng cụ thể ở góc phải.",
                Language::Ja => "ヒント: 右上のドロップダウンで特定のルームに絞り込めます。",
                Language::En => {
                    "Tip: Narrow results by selecting the current room or any room on the right."
                }
            }
        } else {
            s.search_no_results
        };
        container(
            column![
                icons::icon(icons::search(), 28.0, palette.text_muted),
                text(empty_hint)
                    .size(13)
                    .color(palette.text_secondary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(8)
            .align_x(Alignment::Center)
            .max_width(480.0),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(16)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into()
    } else {
        let mut list = column![].spacing(6).width(Length::Fill);
        for hit in visible_hits {
            list = list.push(render_search_hit(state, hit, &modal.query, palette, lang));
        }
        scrollable(container(list).width(Length::Fill).padding(Padding {
            top: 2.0,
            right: 10.0,
            bottom: 4.0,
            left: 0.0,
        }))
        .height(Length::Fill)
        .width(Length::Fill)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .into()
    };

    body_col = body_col.push(
        container(results_area)
            .width(Length::Fill)
            .height(Length::Fill),
    );

    let footer_hint = match lang {
        Language::Vi => "Enter: Tìm • Bấm kết quả để nhảy tới tin nhắn • Esc: Đóng",
        Language::Ja => "Enter: 検索 • クリックで移動 • Esc: 閉じる",
        Language::En => "Enter: Search • Click a result to jump • Esc: Close",
    };

    let footer = row![
        container(
            text(footer_hint)
                .size(12)
                .color(palette.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill),
        button(text(s.close).size(13).shaping(text::Shaping::Advanced))
            .padding([7, 14])
            .style(theme::secondary_button)
            .on_press(UiMessage::CloseModal),
    ]
    .align_y(Alignment::Center)
    .spacing(10);

    modal_card(
        state,
        palette,
        header_title.into(),
        body_col.into(),
        Some(footer.into()),
        760.0,
        640.0,
    )
}

fn view_chatwork_ai<'a>(
    state: &'a NativeAppState,
    ai: &'a ChatworkAiSearch,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let lang = resolve_language(state);
    let s = resolve_strings(state);
    let (back, ask, placeholder, source_label) = match lang {
        Language::Vi => (
            "Tìm từ khóa",
            "Hỏi AI",
            "Nhập câu hỏi về tin nhắn Chatwork",
            "Tin nhắn nguồn",
        ),
        Language::En => (
            "Keyword search",
            "Ask AI",
            "Ask a question about Chatwork messages",
            "Source messages",
        ),
        Language::Ja => (
            "キーワード検索",
            "AIに質問",
            "Chatworkのメッセージについて質問する",
            "根拠メッセージ",
        ),
    };
    let header = row![
        button(
            row![
                icons::icon(icons::chevron_left(), 14.0, palette.accent_primary),
                text(back).size(12).shaping(text::Shaping::Advanced),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
        )
        .padding([6, 9])
        .style(theme::secondary_button)
        .on_press(UiMessage::CloseChatworkAiSearch),
        icons::icon(icons::sparkles(), 16.0, palette.accent_primary),
        text("Chatwork AI Search")
            .size(16)
            .font(theme::font_semibold()),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let loading = matches!(ai.status, ChatworkAiStatus::Loading { .. });
    let mut question = text_input(placeholder, &ai.question)
        .id(state.global_search_input_id.clone())
        .width(Length::Fill)
        .padding([8, 12])
        .size(14)
        .style(theme::search_input);
    if !loading {
        question = question.on_input(UiMessage::ChatworkAiQuestionChanged);
    }
    let mut submit = button(text(ask).shaping(text::Shaping::Advanced))
        .padding([8, 14])
        .style(theme::primary_button);
    if !loading && !ai.question.trim().is_empty() {
        question = question.on_submit(UiMessage::SubmitChatworkAiSearch);
        submit = submit.on_press(UiMessage::SubmitChatworkAiSearch);
    }
    let form = row![question, submit].spacing(8).align_y(Alignment::Center);
    let content: Element<'_, UiMessage> = match &ai.status {
        ChatworkAiStatus::Idle => space().height(Length::Fill).into(),
        ChatworkAiStatus::Loading { .. } => container(
            row![
                icons::icon_rotated(
                    icons::refresh(),
                    16.0,
                    palette.accent_primary,
                    state.animation_spin_radians(),
                ),
                text(s.loading).size(13).shaping(text::Shaping::Advanced),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .center(Length::Fill)
        .into(),
        ChatworkAiStatus::Failed(error) => container(
            text(error)
                .size(13)
                .color(palette.danger)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill)
        .padding([8, 12])
        .style(theme::danger_banner)
        .into(),
        ChatworkAiStatus::Ready(result) => {
            let mut answer = column![ai_text(&result.query).size(16).font(theme::font_semibold()),]
                .spacing(10)
                .width(Length::Fill);
            let mut has_blocks = false;
            for block in result.content.iter().flatten() {
                let (line, heading) = match block {
                    AnswerBlock::Heading { level, text } => (text.clone(), Some(*level)),
                    AnswerBlock::Paragraph { text } => (text.clone(), None),
                    AnswerBlock::List { ordered, items } => {
                        let lines = items
                            .iter()
                            .enumerate()
                            .map(|(index, item)| {
                                if *ordered {
                                    format!("{}. {item}", index + 1)
                                } else {
                                    format!("• {item}")
                                }
                            })
                            .collect::<Vec<_>>();
                        (lines.join("\n"), None)
                    }
                    AnswerBlock::Table { header, rows } => {
                        let lines = std::iter::once(header)
                            .chain(rows)
                            .map(|row| row.join("  |  "))
                            .collect::<Vec<_>>();
                        (lines.join("\n"), None)
                    }
                    AnswerBlock::Unsupported => continue,
                };
                if line.trim().is_empty() {
                    continue;
                }
                has_blocks = true;
                let mut label = ai_text(line);
                if let Some(level) = heading {
                    label = label
                        .size(if level == 1 { 16 } else { 14 })
                        .font(theme::font_semibold());
                }
                answer = answer.push(label);
            }
            if !has_blocks {
                answer = answer.push(ai_text(
                    result
                        .answer
                        .as_deref()
                        .filter(|value| !value.trim().is_empty())
                        .unwrap_or(s.search_no_results),
                ));
            }
            if !result.sources.is_empty() {
                answer = answer
                    .push(rule::horizontal(1).style(theme::subtle_rule))
                    .push(ai_text(source_label).font(theme::font_semibold()));
            }
            for source in &result.sources {
                let Ok(room_id) = source.room_id.parse::<u64>() else {
                    continue;
                };
                let room_name = state
                    .rooms
                    .iter()
                    .find(|room| room.room_id == room_id)
                    .map(|room| room.name.as_str())
                    .unwrap_or(source.room_id.as_str());
                for message in &source.messages {
                    let author = message
                        .account_id
                        .parse::<u64>()
                        .ok()
                        .map(|account_id| state.resolve_account_name(account_id));
                    let title = match author {
                        Some(author) => format!("{room_name} · {author}"),
                        None => room_name.to_owned(),
                    };
                    answer = answer.push(
                        button(
                            column![
                                ai_text(title)
                                    .size(12)
                                    .font(theme::font_semibold())
                                    .color(palette.accent_primary),
                                ai_text(&message.excerpt),
                            ]
                            .spacing(4)
                            .width(Length::Fill),
                        )
                        .width(Length::Fill)
                        .padding([8, 10])
                        .style(theme::ghost_button)
                        .on_press(UiMessage::JumpToMessage {
                            room_id,
                            message_id: message.message_id.clone(),
                        }),
                    );
                }
            }
            scrollable(container(answer).width(Length::Fill).padding([6, 12]))
                .width(Length::Fill)
                .height(Length::Fill)
                .direction(theme::thin_scrollbar())
                .style(theme::thin_scrollable)
                .into()
        }
    };
    let body = column![form, content]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill);
    modal_card(
        state,
        palette,
        header.into(),
        body.into(),
        None,
        900.0,
        700.0,
    )
}

fn ai_text<'a>(value: impl iced::widget::text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    text(value)
        .size(13)
        .wrapping(text::Wrapping::WordOrGlyph)
        .shaping(text::Shaping::Advanced)
}

fn render_search_hit<'a>(
    state: &'a NativeAppState,
    hit: &'a SearchHit,
    query: &'a str,
    palette: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let room_type = state
        .rooms
        .iter()
        .find(|r| r.room_id == hit.room_id)
        .map(|r| r.room_type)
        .unwrap_or(RoomType::Group);

    let room_icon = match room_type {
        RoomType::Group => icons::group(),
        RoomType::Direct => icons::user(),
        RoomType::My => icons::my_chat(),
    };

    let room_label = if hit.room_name.trim().is_empty() {
        state
            .rooms
            .iter()
            .find(|r| r.room_id == hit.room_id)
            .map(|r| r.name.as_str())
            .unwrap_or("Room")
    } else {
        hit.room_name.as_str()
    };

    let sender_name = if hit.sender_name.trim().is_empty() {
        state.resolve_account_name(hit.account_id)
    } else {
        hit.sender_name.clone()
    };

    let avatar_url = state.resolve_account_avatar_url(hit.account_id);
    let avatar: Element<'a, UiMessage> = if let Some(handle) = state.media_handle(&avatar_url) {
        image(handle.clone())
            .width(Length::Fixed(22.0))
            .height(Length::Fixed(22.0))
            .content_fit(ContentFit::Cover)
            .filter_method(image::FilterMethod::Linear)
            .into()
    } else {
        let bg = theme::avatar_color(hit.account_id);
        container(
            text(theme::initials(&sender_name))
                .size(10)
                .font(theme::font_bold())
                .color(theme::contrast_text_for(bg)),
        )
        .width(Length::Fixed(22.0))
        .height(Length::Fixed(22.0))
        .center_x(Length::Fixed(22.0))
        .center_y(Length::Fixed(22.0))
        .style(theme::avatar_circle(bg))
        .into()
    };

    let room_badge = container(
        row![
            icons::icon(room_icon, 11.0, palette.accent_primary),
            text(truncate_label(room_label, 28))
                .size(11)
                .font(theme::font_semibold())
                .color(palette.accent_primary)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([2, 7])
    .style(theme::reply_pill);

    let time_str = if hit.send_time > 0 {
        format_timestamp(hit.send_time)
    } else {
        String::new()
    };

    let meta_left = row![
        avatar,
        text(truncate_label(&sender_name, 26))
            .size(13)
            .font(theme::font_semibold())
            .color(palette.text_primary)
            .shaping(text::Shaping::Advanced),
        room_badge,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(4);

    let top_row = row![
        container(meta_left).width(Length::Fill),
        text(time_str).size(11).color(palette.text_muted),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let cleaned = bbcode::to_plain_text(&hit.snippet);
    let display_snippet = if cleaned.is_empty() {
        hit.snippet.trim().to_string()
    } else {
        cleaned
    };
    let display_snippet = truncate_label(&display_snippet.replace('\n', " "), 240);

    let snippet_el = highlighted_snippet(display_snippet, query, palette);

    let jump_label = match lang {
        Language::Vi => "Nhảy tới tin nhắn →",
        Language::Ja => "メッセージへ移動 →",
        Language::En => "Jump to message →",
    };

    let card_content = column![
        top_row,
        snippet_el,
        row![
            space::horizontal(),
            text(jump_label)
                .size(11)
                .color(palette.accent_primary)
                .shaping(text::Shaping::Advanced),
        ],
    ]
    .spacing(6)
    .width(Length::Fill);

    button(
        container(card_content)
            .width(Length::Fill)
            .padding([10, 12])
            .style(theme::card),
    )
    .width(Length::Fill)
    .padding(0)
    .style(theme::ghost_button)
    .on_press(UiMessage::JumpToMessage {
        room_id: hit.room_id,
        message_id: hit.message_id.clone(),
    })
    .into()
}

/// Renders `snippet` with case-insensitive highlighting for space-separated tokens in `query`.
fn highlighted_snippet<'a>(
    snippet: String,
    query: &str,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(normalize_search)
        .filter(|t| !t.is_empty())
        .collect();

    if tokens.is_empty() || snippet.is_empty() {
        return text(snippet)
            .size(13)
            .color(palette.text_secondary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced)
            .into();
    }

    // Build per-char match mask using accent-insensitive comparison on char-level chunks.
    let chars: Vec<char> = snippet.chars().collect();
    let mut norm_full = String::new();
    let mut norm_byte_to_char: Vec<usize> = Vec::new();
    for (idx, ch) in chars.iter().enumerate() {
        let mut s_buf = [0u8; 4];
        let piece = normalize_search(ch.encode_utf8(&mut s_buf));
        for _ in 0..piece.len() {
            norm_byte_to_char.push(idx);
        }
        norm_full.push_str(&piece);
    }

    let mut matched = vec![false; chars.len()];
    for tok in &tokens {
        let mut start = 0;
        while let Some(pos) = norm_full[start..].find(tok.as_str()) {
            let abs_start = start + pos;
            let abs_end = abs_start + tok.len();
            if abs_start < norm_byte_to_char.len() && abs_end <= norm_byte_to_char.len() {
                let c_start = norm_byte_to_char[abs_start];
                let c_end = norm_byte_to_char[abs_end - 1];
                for m in matched.iter_mut().take(c_end + 1).skip(c_start) {
                    *m = true;
                }
            }
            start = abs_end.max(abs_start + 1);
            if start >= norm_full.len() {
                break;
            }
        }
    }

    let mut spans: Vec<iced::widget::text::Span<'a, Never, Font>> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let is_hl = matched[i];
        let mut j = i + 1;
        while j < chars.len() && matched[j] == is_hl {
            j += 1;
        }
        let chunk: String = chars[i..j].iter().collect();
        if is_hl {
            spans.push(
                span(chunk)
                    .background(palette.timeline_highlight_bg)
                    .color(palette.text_primary)
                    .font(theme::font_semibold()),
            );
        } else {
            spans.push(span(chunk).color(palette.text_secondary));
        }
        i = j;
    }

    rich_text(spans)
        .on_link_click(iced::never)
        .size(13)
        .wrapping(text::Wrapping::WordOrGlyph)
        .into()
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}
