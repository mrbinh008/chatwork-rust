//! Keyboard Shortcuts Guide modal (`Ctrl+/` / `⌘/` or `F1`) — localized (Vi/En/Ja),
//! OS-aware cheat-sheet displaying Navigation & App shortcuts, Messaging & Composer
//! controls (dynamically reflecting `send_on_enter`), and live customizable THK Toolkit
//! bindings read from `ShortcutMap`.

use iced::border::Border;
use iced::widget::{button, column, container, row, rule, scrollable, svg, text};
use iced::{Alignment, Background, Color, Element, Length, Padding, Shadow, Theme, Vector};

use crate::domain::i18n::Language;
use crate::domain::shortcuts::{KeyCombo, ShortcutAction, ShortcutMap};
use crate::ui::icons;
use crate::ui::modals::{modal_card, resolve_language, resolve_strings};
use crate::ui::state::{NativeAppState, SettingsTab, UiMessage};
use crate::ui::theme::{self, ChatworkPalette};

const fn primary_key_label(is_mac: bool) -> &'static str {
    if is_mac {
        "⌘"
    } else {
        "Ctrl"
    }
}

const fn alt_key_label(is_mac: bool) -> &'static str {
    if is_mac {
        "⌥"
    } else {
        "Alt"
    }
}

const fn shift_key_label(is_mac: bool) -> &'static str {
    if is_mac {
        "⇧"
    } else {
        "Shift"
    }
}

/// Convert a [`KeyCombo`] into individual embossed keycap token strings for display.
pub fn keycap_tokens_for_combo(combo: &KeyCombo, is_mac: bool) -> Vec<String> {
    let mut tokens = Vec::with_capacity(4);
    if combo.primary {
        tokens.push(primary_key_label(is_mac).to_string());
    }
    if combo.alt {
        tokens.push(alt_key_label(is_mac).to_string());
    }
    if combo.shift {
        tokens.push(shift_key_label(is_mac).to_string());
    }
    let key_display = match combo.key.as_str() {
        "Up" => "↑",
        "Down" => "↓",
        "Left" => "←",
        "Right" => "→",
        "Escape" => "Esc",
        other => other,
    };
    if !key_display.is_empty() {
        tokens.push(key_display.to_string());
    }
    tokens
}

pub fn view<'a>(
    state: &'a NativeAppState,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let s = resolve_strings(state);
    let lang = resolve_language(state);
    let is_mac = cfg!(target_os = "macos");
    let primary = primary_key_label(is_mac);
    let shift = shift_key_label(is_mac);
    let alt = alt_key_label(is_mac);

    let title_text = match lang {
        Language::Vi => "Hướng dẫn phím tắt",
        Language::Ja => "キーボードショートカット一覧",
        Language::En => "Keyboard Shortcuts",
    };
    let toggle_badge = if is_mac { "⌘/ · F1" } else { "Ctrl+/ · F1" };

    let header_title = row![
        icons::icon(icons::keyboard(), 18.0, palette.accent_primary),
        text(title_text)
            .size(16)
            .font(theme::font_semibold())
            .color(palette.text_primary)
            .shaping(text::Shaping::Advanced),
        container(
            text(toggle_badge)
                .size(10.5)
                .font(theme::font_mono())
                .shaping(text::Shaping::Advanced),
        )
        .padding([2, 7])
        .style(theme::muted_badge),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // -------------------------------------------------------------------------
    // Section 1: Navigation & App
    // -------------------------------------------------------------------------
    let nav_title = match lang {
        Language::Vi => "Điều hướng & Ứng dụng",
        Language::Ja => "ナビゲーション・アプリ",
        Language::En => "Navigation & App",
    };
    let nav_badge = match lang {
        Language::Vi => "Hệ thống",
        Language::Ja => "組み込み",
        Language::En => "Built-in",
    };

    let nav_rows: Vec<Element<'a, UiMessage>> = vec![
        shortcut_row(
            icons::search(),
            palette.accent_primary,
            match lang {
                Language::Vi => "Tìm kiếm toàn cục",
                Language::Ja => "全体メッセージ検索",
                Language::En => "Global Search",
            },
            match lang {
                Language::Vi => "Tìm tin nhắn nhanh trên tất cả phòng chat hoặc phòng hiện tại",
                Language::Ja => "すべてのルームまたは現在のルームのメッセージを検索",
                Language::En => "Search messages across all rooms or the current room",
            },
            render_combo(&[primary, shift, "K"], palette),
            None,
            palette,
        ),
        shortcut_row(
            icons::keyboard(),
            palette.accent_primary,
            match lang {
                Language::Vi => "Mở / đóng Hướng dẫn phím tắt",
                Language::Ja => "ショートカット一覧を開閉",
                Language::En => "Toggle Shortcuts Guide",
            },
            match lang {
                Language::Vi => "Hiển thị nhanh toàn bộ phím tắt ứng dụng và THK Toolkit",
                Language::Ja => "アプリおよび THK Toolkit のショートカット一覧を表示",
                Language::En => "Show or hide this complete keyboard shortcuts reference",
            },
            render_combo_alternatives(&[&[primary, "/"], &["F1"]], "·", palette),
            None,
            palette,
        ),
        shortcut_row(
            icons::settings(),
            palette.text_secondary,
            match lang {
                Language::Vi => "Mở Cài đặt",
                Language::Ja => "設定を開く",
                Language::En => "Open Settings",
            },
            match lang {
                Language::Vi => "Cấu hình ngôn ngữ, giao diện, thanh công cụ, phím tắt và thư mục",
                Language::Ja => "言語・テーマ・ツールバー・ショートカット・フォルダ設定を開く",
                Language::En => "Configure language, theme, toolbar, shortcuts, and folders",
            },
            render_combo(&[primary, ","], palette),
            None,
            palette,
        ),
        shortcut_row(
            icons::refresh(),
            palette.text_secondary,
            match lang {
                Language::Vi => "Làm mới dữ liệu",
                Language::Ja => "データを再読み込み",
                Language::En => "Refresh Rooms & Messages",
            },
            match lang {
                Language::Vi => "Đồng bộ lại danh sách phòng chat, danh mục và tin nhắn mới nhất",
                Language::Ja => "ルーム一覧・カテゴリー・最新メッセージを再同期",
                Language::En => "Re-sync room list, categories, and active room messages",
            },
            render_combo(&[primary, "R"], palette),
            None,
            palette,
        ),
        shortcut_row(
            icons::chevron_left(),
            palette.text_secondary,
            match lang {
                Language::Vi => "Quay lại / Tiến tới phòng chat",
                Language::Ja => "前のルーム / 次のルームへ移動",
                Language::En => "Back / Forward Room History",
            },
            match lang {
                Language::Vi => "Di chuyển nhanh giữa các phòng chat vừa mở gần đây",
                Language::Ja => "最近開いたルーム履歴を前後に移動",
                Language::En => "Navigate backward and forward through recently visited rooms",
            },
            render_combo_alternatives(&[&[alt, "←"], &[alt, "→"]], "·", palette),
            None,
            palette,
        ),
        shortcut_row(
            icons::zoom_in(),
            palette.text_secondary,
            match lang {
                Language::Vi => "Phóng to giao diện",
                Language::Ja => "表示を拡大",
                Language::En => "Zoom In",
            },
            match lang {
                Language::Vi => "Tăng tỷ lệ hiển thị ứng dụng (tối đa 150%)",
                Language::Ja => "アプリの表示倍率を拡大（最大 150%）",
                Language::En => "Increase interface zoom scale (up to 150%)",
            },
            render_combo_alternatives(&[&[primary, "+"], &[primary, "="]], "/", palette),
            None,
            palette,
        ),
        shortcut_row(
            icons::zoom_out(),
            palette.text_secondary,
            match lang {
                Language::Vi => "Thu nhỏ giao diện",
                Language::Ja => "表示を縮小",
                Language::En => "Zoom Out",
            },
            match lang {
                Language::Vi => "Giảm tỷ lệ hiển thị ứng dụng (tối thiểu 50%)",
                Language::Ja => "アプリの表示倍率を縮小（最小 50%）",
                Language::En => "Decrease interface zoom scale (down to 50%)",
            },
            render_combo(&[primary, "-"], palette),
            None,
            palette,
        ),
        shortcut_row(
            icons::refresh(),
            palette.text_secondary,
            match lang {
                Language::Vi => "Đặt lại mức thu phóng (100%)",
                Language::Ja => "ズームを 100% にリセット",
                Language::En => "Reset Zoom to 100%",
            },
            match lang {
                Language::Vi => "Khôi phục tỷ lệ hiển thị mặc định 100%",
                Language::Ja => "表示倍率をデフォルトの 100% に戻す",
                Language::En => "Restore default 100% display scale",
            },
            render_combo(&[primary, "0"], palette),
            None,
            palette,
        ),
        shortcut_row(
            icons::close(),
            palette.text_secondary,
            match lang {
                Language::Vi => "Đóng hộp thoại / Hủy chọn",
                Language::Ja => "モーダルを閉じる / 選択解除",
                Language::En => "Close Modal / Clear Selection",
            },
            match lang {
                Language::Vi => "Đóng modal hiện tại, tắt bôi đen chữ, ẩn gợi ý @ hoặc thu gọn ô soạn tin",
                Language::Ja => "モーダルを閉じる・テキスト選択解除・@候補非表示・入力欄を縮小",
                Language::En => "Close active modal, exit text selection, dismiss @ popup, or collapse composer",
            },
            render_combo(&["Esc"], palette),
            None,
            palette,
        ),
    ];

    let nav_section = render_section_card(
        icons::search(),
        nav_title,
        Some(nav_badge),
        nav_rows,
        palette,
    );

    // -------------------------------------------------------------------------
    // Section 2: Messaging & Composer (reflects live state.config.send_on_enter)
    // -------------------------------------------------------------------------
    let msg_title = match lang {
        Language::Vi => "Soạn tin & Tin nhắn",
        Language::Ja => "メッセージ・入力欄",
        Language::En => "Messaging & Composer",
    };
    let send_mode_badge = if state.config.send_on_enter {
        match lang {
            Language::Vi => "Chế độ: Enter để gửi",
            Language::Ja => "設定中: Enter で送信",
            Language::En => "Mode: Enter to send",
        }
    } else if is_mac {
        match lang {
            Language::Vi => "Chế độ: ⌘+Enter để gửi",
            Language::Ja => "設定中: ⌘+Enter で送信",
            Language::En => "Mode: ⌘+Enter to send",
        }
    } else {
        match lang {
            Language::Vi => "Chế độ: Ctrl+Enter để gửi",
            Language::Ja => "設定中: Ctrl+Enter で送信",
            Language::En => "Mode: Ctrl+Enter to send",
        }
    };

    let send_keys_el = if state.config.send_on_enter {
        render_combo(&["Enter"], palette)
    } else {
        render_combo(&[primary, "Enter"], palette)
    };
    let newline_keys_el = if state.config.send_on_enter {
        render_combo(&[shift, "Enter"], palette)
    } else {
        render_combo(&["Enter"], palette)
    };

    let double_click_label = match lang {
        Language::Vi => "Nhấp đúp",
        Language::Ja => "ダブルクリック",
        Language::En => "2× Click",
    };
    let right_click_label = match lang {
        Language::Vi => "Chuột phải",
        Language::Ja => "右クリック",
        Language::En => "Right Click",
    };

    let msg_rows: Vec<Element<'a, UiMessage>> = vec![
        shortcut_row(
            icons::send(),
            palette.accent_primary,
            match lang {
                Language::Vi => "Gửi tin nhắn",
                Language::Ja => "メッセージを送信",
                Language::En => "Send Message",
            },
            match lang {
                Language::Vi => "Gửi nội dung đang soạn (tự động đồng bộ theo tùy chọn trong Cài đặt)",
                Language::Ja => "入力中のメッセージを送信（設定の送信キーに連動）",
                Language::En => "Send composer draft (automatically reflects your Settings preference)",
            },
            send_keys_el,
            None,
            palette,
        ),
        shortcut_row(
            icons::edit(),
            palette.text_secondary,
            match lang {
                Language::Vi => "Xuống dòng trong tin nhắn",
                Language::Ja => "改行を挿入",
                Language::En => "Insert New Line",
            },
            match lang {
                Language::Vi => "Chèn dòng mới mà không gửi tin nhắn",
                Language::Ja => "送信せずにメッセージ内で改行",
                Language::En => "Insert a line break without sending the draft",
            },
            newline_keys_el,
            None,
            palette,
        ),
        shortcut_row(
            icons::expand(),
            palette.text_secondary,
            match lang {
                Language::Vi => "Mở rộng / thu gọn ô soạn tin",
                Language::Ja => "入力欄を拡大 / 縮小",
                Language::En => "Expand / Collapse Composer",
            },
            match lang {
                Language::Vi => "Chuyển đổi chế độ soạn thảo lớn cho tin nhắn dài hoặc đoạn code",
                Language::Ja => "長文やコード入力向けに入力エリアを拡大・縮小",
                Language::En => "Toggle tall editor mode for long messages or code snippets",
            },
            render_combo(&[primary, shift, "E"], palette),
            None,
            palette,
        ),
        shortcut_row(
            icons::at_sign(),
            palette.accent_primary,
            match lang {
                Language::Vi => "Gợi ý gắn thẻ người dùng (@Mention)",
                Language::Ja => "メンション補完（@名前 / @ID）",
                Language::En => "Mention Autocomplete",
            },
            match lang {
                Language::Vi => "Gõ @tên hoặc @chatwork_id, chọn bằng ↑↓ rồi nhấn Enter hoặc Tab",
                Language::Ja => "@名前または@IDを入力し、↑↓で選択して Enter / Tab で確定",
                Language::En => "Type @name or @chatwork_id, navigate with ↑↓, confirm with Enter or Tab",
            },
            render_combo_alternatives(&[&["@"], &["↑↓"], &["Enter"], &["Tab"]], "·", palette),
            None,
            palette,
        ),
        shortcut_row(
            icons::copy(),
            palette.text_secondary,
            match lang {
                Language::Vi => "Chọn chữ, Sao chép hoặc Dịch đoạn tin nhắn",
                Language::Ja => "メッセージ内のテキスト選択・コピー・翻訳",
                Language::En => "Select, Copy & Translate Message Text",
            },
            match lang {
                Language::Vi => "Nhấp đúp hoặc chuột phải vào tin nhắn để bôi đen chữ, rồi nhấn Copy hoặc Dịch",
                Language::Ja => "メッセージをダブルクリックまたは右クリックして選択モードに入り、コピー・翻訳",
                Language::En => "Double-click or right-click any message to drag-select text, then Copy or Translate",
            },
            render_combo_alternatives(
                &[&[double_click_label], &[right_click_label], &[primary, "C"]],
                "·",
                palette,
            ),
            None,
            palette,
        ),
    ];

    let msg_section = render_section_card(
        icons::edit(),
        msg_title,
        Some(send_mode_badge),
        msg_rows,
        palette,
    );

    // -------------------------------------------------------------------------
    // Section 3: THK Toolkit (Live Customizable Shortcuts)
    // -------------------------------------------------------------------------
    let thk_title = match lang {
        Language::Vi => "THK Toolkit (Tùy chỉnh được)",
        Language::Ja => "THK Toolkit（カスタマイズ可能）",
        Language::En => "THK Toolkit (Customizable)",
    };
    let thk_count_badge = format!("{}", ShortcutAction::ALL.len());
    let shortcut_map = ShortcutMap::from_legacy_map(&state.config.custom_shortcuts);

    let custom_label = match lang {
        Language::Vi => "Tùy chỉnh",
        Language::Ja => "カスタム",
        Language::En => "Custom",
    };
    let conflict_label = match lang {
        Language::Vi => "Trùng phím",
        Language::Ja => "重複",
        Language::En => "Conflict",
    };

    let mut thk_rows: Vec<Element<'a, UiMessage>> = Vec::with_capacity(ShortcutAction::ALL.len());
    for action in ShortcutAction::ALL {
        let combo = shortcut_map.get(action);
        let tokens = keycap_tokens_for_combo(&combo, is_mac);
        let is_custom = shortcut_map.is_customized(action);
        let has_conflict = shortcut_map.find_conflict(action, &combo).is_some();

        let status_badge: Option<Element<'a, UiMessage>> = if has_conflict {
            Some(
                container(
                    text(conflict_label)
                        .size(10)
                        .font(theme::font_semibold())
                        .shaping(text::Shaping::Advanced),
                )
                .padding([2, 6])
                .style(conflict_badge_style)
                .into(),
            )
        } else if is_custom {
            Some(
                container(
                    text(custom_label)
                        .size(10)
                        .font(theme::font_semibold())
                        .shaping(text::Shaping::Advanced),
                )
                .padding([2, 6])
                .style(custom_badge_style)
                .into(),
            )
        } else {
            None
        };

        thk_rows.push(shortcut_row(
            action_icon(action),
            palette.accent_primary,
            action.label(lang),
            action_description(action, lang),
            render_owned_combo(&tokens, palette),
            status_badge,
            palette,
        ));
    }

    let thk_section = render_section_card(
        icons::code(),
        thk_title,
        Some(thk_count_badge.as_str()),
        thk_rows,
        palette,
    );

    // Scrollable main body containing all 3 sections
    let sections_col = column![nav_section, msg_section, thk_section]
        .spacing(12)
        .width(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: 10.0,
            bottom: 4.0,
            left: 0.0,
        });

    let body = scrollable(sections_col)
        .width(Length::Fill)
        .height(Length::Fill)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable);

    // Pinned footer: tip on left + "Customize shortcuts..." + "Close" on right
    let footer_hint = if is_mac {
        match lang {
            Language::Vi => "Mẹo: Nhấn ⌘/ hoặc F1 bất cứ lúc nào để mở/đóng bảng phím tắt.",
            Language::Ja => "ヒント: いつでも ⌘/ または F1 でこのガイドを開閉できます。",
            Language::En => "Tip: Press ⌘/ or F1 anytime to toggle this shortcuts guide.",
        }
    } else {
        match lang {
            Language::Vi => "Mẹo: Nhấn Ctrl+/ hoặc F1 bất cứ lúc nào để mở/đóng bảng phím tắt.",
            Language::Ja => "ヒント: いつでも Ctrl+/ または F1 でこのガイドを開閉できます。",
            Language::En => "Tip: Press Ctrl+/ or F1 anytime to toggle this shortcuts guide.",
        }
    };

    let customize_label = match lang {
        Language::Vi => "Tùy chỉnh phím tắt…",
        Language::Ja => "ショートカットを編集…",
        Language::En => "Customize shortcuts…",
    };

    let footer = row![
        container(
            text(footer_hint)
                .size(11.5)
                .color(palette.text_muted)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill),
        button(
            row![
                icons::icon(icons::settings(), 13.5, palette.text_primary),
                text(customize_label)
                    .size(12.5)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(theme::secondary_button)
        .on_press(UiMessage::OpenSettingsModal(SettingsTab::Shortcuts)),
        button(text(s.close).size(12.5).shaping(text::Shaping::Advanced))
            .padding([7, 16])
            .style(theme::primary_button)
            .on_press(UiMessage::CloseModal),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    modal_card(
        state,
        palette,
        header_title.into(),
        body.into(),
        Some(footer.into()),
        760.0,
        620.0,
    )
}

fn render_section_card<'a>(
    section_icon: svg::Handle,
    title: &str,
    badge: Option<&str>,
    rows: Vec<Element<'a, UiMessage>>,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let mut header = row![
        icons::icon(section_icon, 15.0, palette.accent_primary),
        text(title.to_string())
            .size(13.5)
            .font(theme::font_semibold())
            .color(palette.text_primary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if let Some(badge_text) = badge {
        header = header.push(
            container(
                text(badge_text.to_string())
                    .size(10.5)
                    .color(palette.text_secondary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([2, 7])
            .style(theme::muted_badge),
        );
    }

    let mut content = column![header, rule::horizontal(1).style(theme::subtle_rule)]
        .spacing(8)
        .width(Length::Fill);

    let total = rows.len();
    for (idx, row_el) in rows.into_iter().enumerate() {
        content = content.push(row_el);
        if idx + 1 < total {
            content = content.push(rule::horizontal(1).style(theme::subtle_rule));
        }
    }

    container(content)
        .width(Length::Fill)
        .padding([12, 14])
        .style(theme::card)
        .into()
}

fn shortcut_row<'a>(
    icon_handle: svg::Handle,
    icon_color: Color,
    title: &str,
    description: &str,
    keycaps: Element<'a, UiMessage>,
    status_badge: Option<Element<'a, UiMessage>>,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let mut title_line = row![
        text(title.to_string())
            .size(12.5)
            .font(theme::font_semibold())
            .color(palette.text_primary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if let Some(badge) = status_badge {
        title_line = title_line.push(badge);
    }

    let left_col = column![
        title_line,
        text(description.to_string())
            .size(11.5)
            .color(palette.text_secondary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(2)
    .width(Length::Fill);

    row![
        icons::icon(icon_handle, 14.5, icon_color),
        container(left_col).width(Length::Fill),
        container(keycaps).align_y(Alignment::Center),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .padding([2, 0])
    .width(Length::Fill)
    .into()
}

fn kbd_chip<'a>(label: String, palette: &ChatworkPalette) -> Element<'a, UiMessage> {
    container(
        text(label)
            .size(11)
            .font(theme::font_mono())
            .color(palette.text_primary)
            .shaping(text::Shaping::Advanced),
    )
    .padding([3, 7])
    .style(kbd_chip_style)
    .into()
}

fn render_combo<'a>(keys: &[&str], palette: &ChatworkPalette) -> Element<'a, UiMessage> {
    let mut r = row![].spacing(4).align_y(Alignment::Center);
    for (idx, k) in keys.iter().enumerate() {
        if idx > 0 {
            r = r.push(
                text("+")
                    .size(10.5)
                    .color(palette.text_muted)
                    .shaping(text::Shaping::Advanced),
            );
        }
        r = r.push(kbd_chip((*k).to_string(), palette));
    }
    r.into()
}

fn render_owned_combo<'a>(keys: &[String], palette: &ChatworkPalette) -> Element<'a, UiMessage> {
    let mut r = row![].spacing(4).align_y(Alignment::Center);
    for (idx, k) in keys.iter().enumerate() {
        if idx > 0 {
            r = r.push(
                text("+")
                    .size(10.5)
                    .color(palette.text_muted)
                    .shaping(text::Shaping::Advanced),
            );
        }
        r = r.push(kbd_chip(k.clone(), palette));
    }
    r.into()
}

fn render_combo_alternatives<'a>(
    combos: &[&[&str]],
    separator: &str,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let mut r = row![].spacing(5).align_y(Alignment::Center);
    for (idx, combo) in combos.iter().enumerate() {
        if idx > 0 {
            r = r.push(
                text(separator.to_string())
                    .size(11)
                    .color(palette.text_muted)
                    .shaping(text::Shaping::Advanced),
            );
        }
        r = r.push(render_combo(combo, palette));
    }
    r.into()
}

fn action_icon(action: ShortcutAction) -> svg::Handle {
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

fn action_description(action: ShortcutAction, lang: Language) -> &'static str {
    match (action, lang) {
        (ShortcutAction::Info, Language::Vi) => "Bọc đoạn chọn hoặc chèn khối [info]...[/info]",
        (ShortcutAction::Info, Language::Ja) => "選択範囲またはカーソル位置に [info]...[/info] を挿入",
        (ShortcutAction::Info, Language::En) => "Wrap selection or insert an [info]...[/info] box",

        (ShortcutAction::InfoTitle, Language::Vi) => {
            "Chèn khối thông tin có tiêu đề [info][title]...[/title]...[/info]"
        }
        (ShortcutAction::InfoTitle, Language::Ja) => {
            "タイトル付き [info][title]...[/title]...[/info] を挿入"
        }
        (ShortcutAction::InfoTitle, Language::En) => {
            "Insert titled [info][title]...[/title]...[/info] block"
        }

        (ShortcutAction::Code, Language::Vi) => "Bọc đoạn chọn hoặc chèn khối mã [code]...[/code]",
        (ShortcutAction::Code, Language::Ja) => "選択範囲またはカーソル位置に [code]...[/code] を挿入",
        (ShortcutAction::Code, Language::En) => "Wrap selection or insert a [code]...[/code] block",

        (ShortcutAction::Hr, Language::Vi) => "Chèn đường kẻ ngang phân tách [hr]",
        (ShortcutAction::Hr, Language::Ja) => "水平線区切り [hr] を挿入",
        (ShortcutAction::Hr, Language::En) => "Insert horizontal divider [hr]",

        (ShortcutAction::Leave, Language::Vi) => {
            "Mở biểu mẫu xin nghỉ nhanh (mặc định bật ở phòng Attendance)"
        }
        (ShortcutAction::Leave, Language::Ja) => {
            "休暇申請テンプレートを開く（Attendance ルームで既定有効）"
        }
        (ShortcutAction::Leave, Language::En) => {
            "Open Quick Leave template (enabled by default in Attendance rooms)"
        }

        (ShortcutAction::Preview, Language::Vi) => {
            "Xem trước tin nhắn BBCode trực quan trước khi gửi"
        }
        (ShortcutAction::Preview, Language::Ja) => {
            "送信前に BBCode メッセージをライブプレビュー"
        }
        (ShortcutAction::Preview, Language::En) => {
            "Open live BBCode preview of your draft before sending"
        }

        (ShortcutAction::PullRequest, Language::Vi) => {
            "Chèn mẫu yêu cầu review Pull Request (mặc định bật ở phòng Code Review)"
        }
        (ShortcutAction::PullRequest, Language::Ja) => {
            "Pull Request レビュー依頼テンプレートを挿入"
        }
        (ShortcutAction::PullRequest, Language::En) => {
            "Insert Pull Request review template (default in Code Review rooms)"
        }

        (ShortcutAction::Files, Language::Vi) => {
            "Mở trình quản lý & xem trước file của phòng chat hiện tại"
        }
        (ShortcutAction::Files, Language::Ja) => {
            "現在のルームのファイル管理・プレビューを開く"
        }
        (ShortcutAction::Files, Language::En) => {
            "Open Room File Manager & in-app file previewer"
        }

        (ShortcutAction::TranslatePage, Language::Vi) => {
            "Dịch hàng loạt tin nhắn trong phòng chat sang tiếng Việt"
        }
        (ShortcutAction::TranslatePage, Language::Ja) => {
            "現在のルーム内のメッセージを一括翻訳"
        }
        (ShortcutAction::TranslatePage, Language::En) => {
            "Batch-translate visible room messages into Vietnamese"
        }
    }
}

fn kbd_chip_style(t: &Theme) -> container::Style {
    let p = theme::palette_from_theme(t);
    container::Style {
        background: Some(Background::Color(if p.is_dark {
            p.surface_hover
        } else {
            p.surface_elevated
        })),
        text_color: Some(p.text_primary),
        border: Border {
            color: p.border_strong,
            width: 1.0,
            radius: 5.0.into(),
        },
        shadow: Shadow {
            color: if p.is_dark {
                theme::hex_alpha(0x000000, 0.55)
            } else {
                theme::hex_alpha(0x0F172A, 0.16)
            },
            offset: Vector::new(0.0, 1.5),
            blur_radius: 0.0,
        },
        snap: true,
    }
}

fn custom_badge_style(t: &Theme) -> container::Style {
    let p = theme::palette_from_theme(t);
    container::Style {
        background: Some(Background::Color(p.accent_soft)),
        text_color: Some(p.accent_primary),
        border: Border {
            color: p.accent_primary,
            width: 0.75,
            radius: 999.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

fn conflict_badge_style(t: &Theme) -> container::Style {
    let p = theme::palette_from_theme(t);
    container::Style {
        background: Some(Background::Color(p.danger_soft)),
        text_color: Some(p.danger),
        border: Border {
            color: p.danger,
            width: 0.75,
            radius: 999.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn keycap_tokens_render_windows_and_macos_correctly() {
        let combo = KeyCombo::new(true, true, false, "K");
        assert_eq!(
            keycap_tokens_for_combo(&combo, false),
            vec!["Ctrl", "Shift", "K"]
        );
        assert_eq!(keycap_tokens_for_combo(&combo, true), vec!["⌘", "⇧", "K"]);

        let arrow = KeyCombo::new(false, false, true, "Left");
        assert_eq!(keycap_tokens_for_combo(&arrow, false), vec!["Alt", "←"]);
        assert_eq!(keycap_tokens_for_combo(&arrow, true), vec!["⌥", "←"]);

        // All default THK actions yield non-empty unique combos
        let map = ShortcutMap::new();
        let mut seen = HashSet::new();
        for action in ShortcutAction::ALL {
            let c = map.get(action);
            let toks = keycap_tokens_for_combo(&c, false);
            assert!(!toks.is_empty());
            assert!(
                seen.insert(c.format_canonical()),
                "duplicate default THK combo for {action:?}"
            );
        }
    }
}
