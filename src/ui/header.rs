//! 48px Global Header Bar matching Web Chatwork (`#13202F` Light / `#12161B` Dark)
//! with Inspiring Quotes on the left, ergonomic dead-center Search (`Ctrl+Shift+K` / `⌘⇧K`),
//! right-aligned Chatwork action bar + Shortcuts Guide button, and floating Account Profile dropdown.

use std::time::Duration;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{
    button, column, container, image, mouse_area, opaque, row, rule, space, text, tooltip,
};
use iced::{Alignment, ContentFit, Element, Length, Padding};

use crate::app::{APP_NAME, APP_VERSION};
use crate::domain::i18n::{self, Language, LanguageSetting};
use crate::ui::icons;
use crate::ui::state::{
    NativeAppState, SettingsTab, SyncStatus, TasksGlobalTab, UiMessage,
};
use crate::ui::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Quote {
    text: &'static str,
    author: &'static str,
}

const QUOTES_VI: &[Quote] = &[
    Quote { text: "Tập trung sâu tạo nên những dòng code bền vững.", author: "Cal Newport" },
    Quote { text: "Làm cho chạy đúng, làm cho sạch, rồi hãy tối ưu.", author: "Kent Beck" },
    Quote { text: "Đơn giản là đỉnh cao của sự tinh tế.", author: "Leonardo da Vinci" },
    Quote { text: "Tiến bộ mỗi ngày 1% tạo nên bước nhảy lớn sau một năm.", author: "James Clear" },
    Quote { text: "Code được đọc nhiều hơn viết rất nhiều lần.", author: "Guido van Rossum" },
    Quote { text: "Muốn đi nhanh hãy đi một mình, muốn đi xa hãy đi cùng nhau.", author: "Tục ngữ" },
    Quote { text: "Đừng chờ hoàn hảo mới bắt đầu — hãy bắt đầu để hoàn thiện.", author: "Khuyết danh" },
    Quote { text: "Mỗi lỗi được sửa hôm nay là bài học quý cho ngày mai.", author: "Tư duy kỹ thuật" },
    Quote { text: "Rõ ràng trong giao tiếp giúp cả đội ngũ đi nhanh gấp đôi.", author: "Nguyên tắc nhóm" },
    Quote { text: "Kỷ luật nhỏ lặp lại đều đặn tạo nên kết quả phi thường.", author: "Jim Rohn" },
    Quote { text: "Cách tốt nhất để dự đoán tương lai là tự tay xây dựng nó.", author: "Alan Kay" },
    Quote { text: "Sự tò mò là nhiên liệu giúp kỹ sư không bao giờ cũ kỹ.", author: "Khuyết danh" },
    Quote { text: "Một thiết kế tốt giúp người kế tiếp hiểu ngay trong năm giây.", author: "Clean Code" },
    Quote { text: "Chất lượng không phải là hành động, mà là thói quen mỗi ngày.", author: "Aristotle" },
    Quote { text: "Bình tĩnh trước sự cố là siêu năng lực của người làm phần mềm.", author: "SRE Mindset" },
    Quote { text: "Chia nhỏ việc lớn thành bước nhỏ, rồi hoàn thành từng bước một.", author: "Khuyết danh" },
    Quote { text: "Hoàn thành rõ ràng luôn tốt hơn dang dở cầu toàn.", author: "Sheryl Sandberg" },
    Quote { text: "Học sâu bản chất một lần, áp dụng linh hoạt cả sự nghiệp.", author: "Khuyết danh" },
    Quote { text: "Tôn trọng thời gian của đồng đội bắt đầu từ tin nhắn ngắn gọn.", author: "Văn hóa làm việc" },
    Quote { text: "Mọi hệ thống lớn đều bắt đầu từ một hệ thống nhỏ chạy tốt.", author: "John Gall" },
    Quote { text: "Kiên trì vượt qua chỗ khó là nơi năng lực thật sự tăng trưởng.", author: "Carol Dweck" },
    Quote { text: "Viết code như thể người bảo trì sau này là chính bạn tháng tới.", author: "John Woods" },
    Quote { text: "Năng lượng tích cực trong đội nhóm lan tỏa nhanh hơn mọi công cụ.", author: "Teamwork" },
    Quote { text: "Giữ tâm trí gọn gàng để giải quyết những bài toán xứng đáng.", author: "Greg McKeown" },
    Quote { text: "Không ngừng đặt câu hỏi 'Tại sao?' để tìm ra giải pháp gốc rễ.", author: "Taiichi Ohno" },
];

const QUOTES_EN: &[Quote] = &[
    Quote { text: "Make it work, make it right, make it fast.", author: "Kent Beck" },
    Quote { text: "Simplicity is the ultimate sophistication.", author: "Leonardo da Vinci" },
    Quote { text: "Code is read far more often than it is written.", author: "Guido van Rossum" },
    Quote { text: "Deep focus turns ordinary hours into remarkable craft.", author: "Cal Newport" },
    Quote { text: "Small daily improvements compound into stunning results.", author: "James Clear" },
    Quote { text: "The best way to predict the future is to invent it.", author: "Alan Kay" },
    Quote { text: "Quality is not an act, it is a daily habit.", author: "Aristotle" },
    Quote { text: "Clear communication multiplies the speed of the whole team.", author: "Team Craft" },
    Quote { text: "Every bug fixed today strengthens tomorrow's foundation.", author: "Engineering" },
    Quote { text: "Alone we go fast; together we build things that last.", author: "Proverb" },
    Quote { text: "Complex systems that work evolved from simple ones that worked.", author: "John Gall" },
    Quote { text: "Stay curious; every hard problem hides a simpler mental model.", author: "Richard Feynman" },
    Quote { text: "Calm under pressure is a senior engineer's quiet superpower.", author: "SRE Mindset" },
    Quote { text: "Done with clarity beats perfect trapped in draft.", author: "Sheryl Sandberg" },
    Quote { text: "Leave the codebase a little cleaner than you found it.", author: "Robert C. Martin" },
    Quote { text: "Great software is built one thoughtful pull request at a time.", author: "Craftsmanship" },
    Quote { text: "First solve the problem, then write the cleanest code for it.", author: "John Johnson" },
    Quote { text: "Consistency outperforms intensity over the long run.", author: "Bruce Lee" },
    Quote { text: "Good design makes the right thing the easiest thing to do.", author: "Don Norman" },
    Quote { text: "Break big uncertainty into small verifiable steps.", author: "Pragmatic Dev" },
    Quote { text: "Respect your teammates' focus with crisp, actionable messages.", author: "Async Culture" },
    Quote { text: "Talk is cheap. Show me clean, tested code.", author: "Linus Torvalds" },
    Quote { text: "Growth lives just outside what already feels comfortable.", author: "Carol Dweck" },
    Quote { text: "Measure twice, ship confidently, learn continuously.", author: "Craftsmanship" },
    Quote { text: "Energy and kindness elevate every room you walk into.", author: "Teamwork" },
];

const QUOTES_JA: &[Quote] = &[
    Quote { text: "まず動かし、正しく整え、それから速くせよ。", author: "ケント・ベック" },
    Quote { text: "シンプルさは究極の洗練である。", author: "レオナルド・ダ・ヴィンチ" },
    Quote { text: "コードは書く時間より読む時間の方がずっと長い。", author: "グイド・ヴァンロッサム" },
    Quote { text: "毎日1%の改善が、一年後に大きな飛躍を生む。", author: "ジェームズ・クリアー" },
    Quote { text: "未来を予測する最善の方法は、自ら創り出すことだ。", author: "アラン・ケイ" },
    Quote { text: "品質は一度の行動ではなく、日々の習慣である。", author: "アリストテレス" },
    Quote { text: "速く行くなら一人、遠くへ行くなら仲間と共に。", author: "ことわざ" },
    Quote { text: "明快なコミュニケーションがチーム全体の速度を上げる。", author: "チームワーク" },
    Quote { text: "深い集中が、確かなものづくりを支える。", author: "カル・ニューポート" },
    Quote { text: "今日直したバグは、明日の信頼を築く土台になる。", author: "開発の心得" },
    Quote { text: "完璧を待つより、まず一歩を踏み出して磨いていこう。", author: "格言" },
    Quote { text: "複雑な成功システムは、動く小さなシステムから育つ。", author: "ジョン・ゴール" },
    Quote { text: "コードベースは来たときよりも少し綺麗にして去ろう。", author: "ボーイスカウトの規則" },
    Quote { text: "好奇心を保ち続ければ、技術はいつまでも面白い。", author: "リチャード・ファインマン" },
    Quote { text: "障害のときこそ冷静に、事実から一つずつ切り分けよう。", author: "SREの心得" },
    Quote { text: "大きな課題も小さな一歩に分ければ必ず前に進む。", author: "実践的思考" },
    Quote { text: "継続は瞬発力を超えて、確かな実力を育てる。", author: "継続の力" },
    Quote { text: "優れた設計は、正しい使い方を最も自然にする。", author: "ドン・ノーマン" },
    Quote { text: "相手の時間を大切にする姿勢は、簡潔な連絡から始まる。", author: "働き方の知恵" },
    Quote { text: "まず問題を理解し、それから最も素直なコードを書こう。", author: "ジョン・ジョンソン" },
    Quote { text: "「なぜ？」を五回問えば、本質的な解決にたどり着く。", author: "大野耐一" },
    Quote { text: "難所に挑む瞬間こそ、力が一番伸びるとき。", author: "キャロル・ドゥエック" },
    Quote { text: "丁寧なレビューの一つひとつが、プロダクトの品格を作る。", author: "ものづくり" },
    Quote { text: "前向きな言葉と感謝が、チームの空気を明るくする。", author: "チーム文化" },
    Quote { text: "心を整え、本当に価値のある仕事に集中しよう。", author: "エッセンシャル思考" },
];

fn resolve_language(state: &NativeAppState) -> Language {
    let setting = LanguageSetting::from_code(state.config.language.code());
    Language::resolve(setting, state.config.local_language.as_deref())
}

fn quotes_for(lang: Language) -> &'static [Quote] {
    match lang {
        Language::Vi => QUOTES_VI,
        Language::En => QUOTES_EN,
        Language::Ja => QUOTES_JA,
    }
}

fn quote_for(lang: Language, index: usize) -> &'static Quote {
    let list = quotes_for(lang);
    &list[index % list.len()]
}

fn next_quote_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Bấm để đổi câu quote tiếp theo",
        Language::En => "Click for next quote",
        Language::Ja => "クリックで次の名言を表示",
    }
}

fn search_shortcut_badge() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "⌘⇧K"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Ctrl+Shift+K"
    }
}

fn refresh_shortcut_badge() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "⌘R"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Ctrl+R"
    }
}

fn settings_shortcut_badge() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "⌘,"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Ctrl+,"
    }
}

fn shortcuts_guide_tooltip(lang: Language) -> &'static str {
    #[cfg(target_os = "macos")]
    {
        match lang {
            Language::Vi => "Hướng dẫn phím tắt (⌘/ · F1)",
            Language::En => "Keyboard Shortcuts (⌘/ · F1)",
            Language::Ja => "ショートカット一覧 (⌘/ · F1)",
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        match lang {
            Language::Vi => "Hướng dẫn phím tắt (Ctrl+/ · F1)",
            Language::En => "Keyboard Shortcuts (Ctrl+/ · F1)",
            Language::Ja => "ショートカット一覧 (Ctrl+/ · F1)",
        }
    }
}

fn shortcuts_menu_label(lang: Language) -> &'static str {
    #[cfg(target_os = "macos")]
    {
        match lang {
            Language::Vi => "Phím tắt (⌘/)",
            Language::En => "Keyboard Shortcuts (⌘/)",
            Language::Ja => "ショートカット (⌘/)",
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        match lang {
            Language::Vi => "Phím tắt (Ctrl+/)",
            Language::En => "Keyboard Shortcuts (Ctrl+/)",
            Language::Ja => "ショートカット (Ctrl+/)",
        }
    }
}

fn scheduled_messages_tooltip(lang: Language, pending: usize) -> String {
    match lang {
        Language::Vi => {
            if pending > 0 {
                format!("Tin nhắn hẹn giờ ({pending} đang chờ)")
            } else {
                "Tin nhắn hẹn giờ".to_string()
            }
        }
        Language::En => {
            if pending > 0 {
                format!("Scheduled Messages ({pending} pending)")
            } else {
                "Scheduled Messages".to_string()
            }
        }
        Language::Ja => {
            if pending > 0 {
                format!("予約送信 ({pending}件待機中)")
            } else {
                "予約送信".to_string()
            }
        }
    }
}

fn active_theme_display_name(is_dark: bool, active_name: Option<String>) -> String {
    active_name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| {
            if is_dark {
                "Chatwork Dark".to_string()
            } else {
                "Chatwork Light".to_string()
            }
        })
}

fn theme_toggle_tooltip(lang: Language, theme_name: &str) -> String {
    match lang {
        Language::Vi => format!("Giao diện: {theme_name} — Nhấn để chuyển Sáng/Tối"),
        Language::En => format!("Theme: {theme_name} — Click to toggle Light/Dark"),
        Language::Ja => format!("テーマ: {theme_name} — クリックでライト/ダーク切替"),
    }
}

fn appearance_themes_menu_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Giao diện & Theme Plugin",
        Language::En => "Themes & Plugins",
        Language::Ja => "テーマ・プラグイン",
    }
}

fn format_badge_count(count: u32) -> String {
    if count > 99 {
        "99+".to_string()
    } else {
        count.to_string()
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn char_width_units(c: char, is_mono: bool) -> f32 {
    let cp = c as u32;
    if (0x1100..=0x115F).contains(&cp)
        || (0x2E80..=0xA4CF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFE10..=0xFE6F).contains(&cp)
        || (0xFF00..=0xFF60).contains(&cp)
        || (0x1F000..=0x3FFFF).contains(&cp)
    {
        1.85
    } else if is_mono {
        1.0
    } else if matches!(c, 'M' | 'W' | '@' | '%') {
        1.30
    } else if matches!(
        c,
        'i' | 'l' | 'I' | '1' | '.' | ',' | ':' | ';' | '!' | '|' | '\'' | ' ' | '-' | '/'
    ) {
        0.55
    } else {
        1.0
    }
}

fn truncate_for_px(input: &str, available_px: f32, font_px: f32) -> String {
    let single_line = input.replace(['\r', '\n'], " ");
    let trimmed = single_line.trim();
    let is_mono = theme::active_font_preset_id() != theme::FONT_PRESET_SYSTEM;
    let unit_px = (font_px * if is_mono { 0.61 } else { 0.56 }).max(5.0);
    let max_units = (available_px / unit_px).max(4.0);

    let total_units: f32 = trimmed.chars().map(|c| char_width_units(c, is_mono)).sum();
    if total_units <= max_units {
        return trimmed.to_string();
    }

    let budget = (max_units - 1.0).max(2.0);
    let mut acc = 0.0f32;
    let mut out = String::new();
    for ch in trimmed.chars() {
        let w = char_width_units(ch, is_mono);
        if acc + w > budget && !out.is_empty() {
            break;
        }
        out.push(ch);
        acc += w;
    }
    format!("{}…", out.trim_end())
}

/// Renders the 48px Global Navigation Header with balanced 3-zone ergonomic layout:
/// - Left wing: fixed sync status dot + Back/Forward arrows + clickable Inspiring Quote
/// - Dead-center: responsive Global Search bar (`Ctrl+K` / `Cmd+K`)
/// - Right wing: Chatwork action icons + Account profile trigger
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let lang = resolve_language(state);
    let s = i18n::strings(lang);

    let zoom = (state.config.zoom_factor as f32).clamp(0.5, 2.0);
    let logical_w = (state.window_size.width / zoom).max(720.0);
    let is_wide = logical_w >= 1080.0;
    let search_w = if is_wide {
        (logical_w * 0.28).clamp(210.0, 380.0)
    } else {
        (logical_w * 0.28).clamp(210.0, 240.0)
    };

    // 1. Far-left fixed controls: Sync Status Dot + Back/Forward navigation
    let (sync_color, sync_label, is_disconnected) = match &state.sync_status {
        SyncStatus::Connected => (p.success, s.connected, false),
        SyncStatus::Connecting => (p.warning, s.connecting, false),
        SyncStatus::Reconnecting { .. } => (p.warning, s.reconnecting, false),
        SyncStatus::Disconnected | SyncStatus::Error(_) => (p.danger, s.offline, true),
    };

    let sync_dot = container(space().width(9).height(9)).style(theme::avatar_circle(sync_color));
    let sync_tooltip = format!("{sync_label} · {APP_NAME} v{APP_VERSION}");

    let sync_btn = tooltip(
        button(sync_dot)
            .padding([7, 7])
            .style(theme::header_icon_button)
            .on_press(if is_disconnected {
                UiMessage::RetryReconnect
            } else {
                UiMessage::OpenAboutModal
            }),
        container(
            text(sync_tooltip)
                .size(11)
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    let back_btn = {
        let mut b = button(icons::icon(
            icons::chevron_left(),
            15.0,
            if state.room_history_back.is_empty() {
                p.header_text_muted
            } else {
                p.header_text
            },
        ))
        .padding([5, 5])
        .style(theme::header_icon_button);
        if !state.room_history_back.is_empty() {
            b = b.on_press(UiMessage::NavigateBack);
        }
        b
    };

    let fwd_btn = {
        let mut b = button(icons::icon(
            icons::chevron_right(),
            15.0,
            if state.room_history_forward.is_empty() {
                p.header_text_muted
            } else {
                p.header_text
            },
        ))
        .padding([5, 5])
        .style(theme::header_icon_button);
        if !state.room_history_forward.is_empty() {
            b = b.on_press(UiMessage::NavigateForward);
        }
        b
    };

    let nav_cluster = row![sync_btn, back_btn, fwd_btn]
        .spacing(2)
        .align_y(Alignment::Center);

    let mut left_row = row![nav_cluster].spacing(6).align_y(Alignment::Center);

    let mut left_reserved_px = 86.0f32;
    if state.offline_preview_mode {
        left_reserved_px += 58.0;
        left_row = left_row.push(
            container(
                text(s.offline)
                    .size(10)
                    .font(theme::font_semibold())
                    .color(p.header_text)
                    .wrapping(text::Wrapping::None),
            )
            .padding([2, 6])
            .style(theme::mention_badge),
        );
    }

    // Inspiring Quote strip replacing the old top-left brand logo
    let quote = quote_for(lang, state.header_quote_index);
    let left_wing_est_w = if is_wide {
        ((logical_w - search_w - 48.0) / 2.0).max(160.0)
    } else {
        (logical_w - search_w - 398.0).max(120.0)
    };
    let quote_avail_px = (left_wing_est_w - left_reserved_px - 36.0).max(56.0);
    let display_quote = truncate_for_px(quote.text, quote_avail_px, 12.0);

    let quote_pill = tooltip(
        button(
            row![
                icons::icon(icons::quote(), 13.0, p.accent_primary),
                container(
                    text(display_quote)
                        .size(12)
                        .color(p.header_text)
                        .wrapping(text::Wrapping::None)
                        .shaping(text::Shaping::Advanced),
                )
                .width(Length::Fill)
                .clip(true),
            ]
            .spacing(7)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
        .padding([5, 9])
        .width(Length::Fill)
        .style(theme::header_icon_button)
        .on_press(UiMessage::NextHeaderQuote),
        container(
            column![
                text(format!("“{}”", quote.text))
                    .size(12)
                    .color(theme::hex(0xFFFFFF))
                    .shaping(text::Shaping::Advanced),
                text(format!("— {}  ·  {}", quote.author, next_quote_hint(lang)))
                    .size(11)
                    .color(p.header_text_muted)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(4)
            .max_width(360.0),
        )
        .padding([8, 11])
        .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    )
    .delay(Duration::from_millis(250));

    left_row = left_row.push(quote_pill);

    let left_wing = container(left_row.width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Vertical::Center)
        .clip(true);

    // 2. Dead-center ergonomic Global Search Bar (`Ctrl+Shift+K` / `⌘⇧K`)
    let search_shortcut_label = search_shortcut_badge();

    let search_bar = tooltip(
        button(
            container(
                row![
                    icons::icon(icons::search(), 14.0, p.header_text_muted),
                    container(
                        text(s.global_search_placeholder)
                            .size(12)
                            .color(p.header_text_muted)
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced),
                    )
                    .width(Length::Fill)
                    .clip(true),
                    container(
                        text(search_shortcut_label)
                            .size(10)
                            .font(theme::font_mono())
                            .color(p.header_text_muted)
                            .wrapping(text::Wrapping::None),
                    )
                    .padding([2, 6])
                    .style(move |_: &iced::Theme| iced::widget::container::Style {
                        background: Some(iced::Background::Color(theme::hex_alpha(0xFFFFFF, 0.09))),
                        border: iced::Border {
                            color: theme::hex_alpha(0xFFFFFF, 0.18),
                            width: 1.0,
                            radius: 4.0.into(),
                        },
                        snap: true,
                        ..Default::default()
                    }),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .padding([6, 12])
            .width(Length::Fixed(search_w))
            .style(move |_: &iced::Theme| iced::widget::container::Style {
                background: Some(iced::Background::Color(p.header_input_bg)),
                border: iced::Border {
                    color: theme::hex_alpha(0xFFFFFF, 0.16),
                    width: 1.0,
                    radius: 8.0.into(),
                },
                snap: true,
                ..Default::default()
            }),
        )
        .padding(0)
        .style(theme::header_icon_button)
        .on_press(UiMessage::OpenGlobalSearch),
        container(
            text(format!(
                "{} ({search_shortcut_label})",
                s.global_search_placeholder.trim_end_matches(&['.', '…'][..])
            ))
            .size(11)
            .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    )
    .delay(Duration::from_millis(350));

    let center_zone = container(search_bar)
        .width(Length::Fixed(search_w))
        .height(Length::Fill)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center);

    // 3. Right Action Buttons matching Web Chatwork Header
    // New Group Chat (+)
    let new_group_btn = tooltip(
        button(icons::icon(icons::plus(), 17.0, p.header_text))
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenCreateGroupModal),
        container(text(s.new_group_chat).size(11))
            .padding([4, 8])
            .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // My Tasks + badge
    let tasks_content = if state.total_my_tasks_count > 0 {
        row![
            icons::icon(icons::tasks(), 16.0, p.header_text),
            container(
                text(format_badge_count(state.total_my_tasks_count))
                    .size(10)
                    .font(theme::font_bold())
            )
            .padding([1, 5])
            .style(theme::unread_badge),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
    } else {
        row![icons::icon(icons::tasks(), 16.0, p.header_text)].align_y(Alignment::Center)
    };
    let tasks_btn = tooltip(
        button(tasks_content)
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenTasksGlobalModal(
                TasksGlobalTab::AssignedToMe,
            )),
        container(text(s.my_tasks).size(11))
            .padding([4, 8])
            .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // Contacts + incoming pending requests badge
    let pending_contacts = state.incoming_requests.len() as u32;
    let contacts_content = if pending_contacts > 0 {
        row![
            icons::icon(icons::contacts(), 16.0, p.header_text),
            container(
                text(format_badge_count(pending_contacts))
                    .size(10)
                    .font(theme::font_bold())
            )
            .padding([1, 5])
            .style(theme::mention_badge),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
    } else {
        row![icons::icon(icons::contacts(), 16.0, p.header_text)].align_y(Alignment::Center)
    };
    let contacts_btn = tooltip(
        button(contacts_content)
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenContactsModal),
        container(text(s.contacts).size(11))
            .padding([4, 8])
            .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // Bookmarks
    let bookmarks_btn = tooltip(
        button(icons::icon(icons::bookmark(), 16.0, p.header_text))
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenTasksGlobalModal(TasksGlobalTab::Bookmarks)),
        container(text(s.bookmarks).size(11))
            .padding([4, 8])
            .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // Scheduled Messages + pending count badge
    let pending_scheduled = state.total_pending_scheduled_count();
    let scheduled_content = if pending_scheduled > 0 {
        row![
            icons::icon(icons::clock(), 16.0, p.header_text),
            container(
                text(format_badge_count(
                    pending_scheduled.min(u32::MAX as usize) as u32
                ))
                .size(10)
                .font(theme::font_bold())
            )
            .padding([1, 5])
            .style(theme::unread_badge),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
    } else {
        row![icons::icon(icons::clock(), 16.0, p.header_text)].align_y(Alignment::Center)
    };
    let scheduled_btn = tooltip(
        button(scheduled_content)
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenScheduledListModal),
        container(
            text(scheduled_messages_tooltip(lang, pending_scheduled))
                .size(11)
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // Refresh
    let refresh_btn = tooltip(
        button(icons::icon(icons::refresh(), 15.0, p.header_text))
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::RefreshAllData),
        container(
            text(format!("{} ({})", s.refresh, refresh_shortcut_badge()))
                .size(11)
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // Light / Dark quick toggle (tooltip displays currently active theme name)
    let is_dark = state.is_dark();
    let active_theme_label = active_theme_display_name(is_dark, theme::active_theme_name());
    let theme_btn = tooltip(
        button(icons::icon(
            if is_dark {
                icons::sun()
            } else {
                icons::moon()
            },
            16.0,
            p.header_text,
        ))
        .padding([6, 8])
        .style(theme::header_icon_button)
        .on_press(UiMessage::QuickToggleTheme),
        container(
            text(theme_toggle_tooltip(lang, &active_theme_label))
                .size(11)
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // Keyboard Shortcuts Guide
    let shortcuts_btn = tooltip(
        button(icons::icon(icons::keyboard(), 16.0, p.header_text))
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenShortcutsGuideModal),
        container(
            text(shortcuts_guide_tooltip(lang))
                .size(11)
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // THK Settings Gear
    let settings_btn = tooltip(
        button(icons::icon(icons::settings(), 16.0, p.header_text))
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenSettingsModal(SettingsTab::General)),
        container(
            text(format!(
                "{} ({})",
                s.settings_title,
                settings_shortcut_badge()
            ))
            .size(11)
            .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // Account Avatar & Profile Menu trigger
    let profile_name = state
        .my_profile
        .as_ref()
        .map(|u| u.name.as_str())
        .filter(|n| !n.is_empty())
        .unwrap_or(s.profile);
    let profile_id = state.my_account_id();
    let profile_avatar_url = state
        .my_profile
        .as_ref()
        .map(|u| u.avatar_url.as_str())
        .unwrap_or("");

    let avatar_el = render_avatar(state, profile_avatar_url, profile_name, profile_id, 28.0);
    let profile_btn = button(
        row![
            avatar_el,
            icons::icon(icons::chevron_down(), 13.0, p.header_text_muted),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([3, 6])
    .style(if state.show_header_profile_menu {
        theme::header_active_button
    } else {
        theme::header_icon_button
    })
    .on_press(UiMessage::ToggleHeaderProfileMenu);

    let right_group = row![
        new_group_btn,
        tasks_btn,
        contacts_btn,
        bookmarks_btn,
        scheduled_btn,
        refresh_btn,
        theme_btn,
        shortcuts_btn,
        settings_btn,
        profile_btn,
    ]
    .spacing(3)
    .align_y(Alignment::Center);

    let right_wing = container(right_group)
        .width(if is_wide { Length::Fill } else { Length::Shrink })
        .height(Length::Fill)
        .align_x(Horizontal::Right)
        .align_y(Vertical::Center);

    container(
        row![left_wing, center_zone, right_wing]
            .spacing(12)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .padding([0, 12])
    .width(Length::Fill)
    .height(Length::Fixed(48.0))
    .style(theme::header_bar)
    .into()
}

/// Optional floating Profile / Account dropdown rendered on top of the main workspace
/// when `state.show_header_profile_menu` is `true`.
pub fn profile_menu_overlay<'a>(state: &'a NativeAppState) -> Option<Element<'a, UiMessage>> {
    if !state.show_header_profile_menu {
        return None;
    }

    let p = theme::palette(state.is_dark());
    let lang = resolve_language(state);
    let s = i18n::strings(lang);

    let profile_name = state
        .my_profile
        .as_ref()
        .map(|u| u.name.as_str())
        .filter(|n| !n.is_empty())
        .unwrap_or(s.profile);
    let chatwork_id = state
        .my_profile
        .as_ref()
        .map(|u| u.chatwork_id.as_str())
        .unwrap_or("");
    let org = state
        .my_profile
        .as_ref()
        .map(|u| u.organization_name.as_str())
        .unwrap_or("");
    let avatar_url = state
        .my_profile
        .as_ref()
        .map(|u| u.avatar_url.as_str())
        .unwrap_or("");
    let my_id = state.my_account_id();

    let mut identity_col = column![
        text(truncate_chars(profile_name, 28))
            .size(13)
            .font(theme::font_bold())
            .color(p.text_primary),
    ]
    .spacing(2);

    if !chatwork_id.is_empty() {
        identity_col = identity_col.push(
            text(format!("@{chatwork_id}"))
                .size(11)
                .color(p.text_secondary),
        );
    }
    if !org.is_empty() {
        identity_col = identity_col.push(
            text(truncate_chars(org, 30))
                .size(11)
                .color(p.text_muted),
        );
    }

    let profile_header = row![
        render_avatar(state, avatar_url, profile_name, my_id, 36.0),
        identity_col,
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let menu_item = |icon_handle: iced::widget::svg::Handle,
                     label: &'a str,
                     tint: iced::Color,
                     msg: UiMessage| {
        button(
            row![
                icons::icon(icon_handle, 15.0, tint),
                text(label).size(13).color(tint),
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
        .padding([7, 10])
        .width(Length::Fill)
        .style(theme::ghost_button)
        .on_press(msg)
    };

    let host_badge = text(state.host_url.trim_start_matches("https://"))
        .size(10)
        .color(p.text_muted);

    let is_dark = state.is_dark();
    let active_theme_label = active_theme_display_name(is_dark, theme::active_theme_name());
    let themes_menu_item = button(
        row![
            icons::icon(
                if is_dark { icons::moon() } else { icons::sun() },
                15.0,
                p.text_primary,
            ),
            container(
                text(appearance_themes_menu_label(lang))
                    .size(13)
                    .color(p.text_primary)
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced),
            )
            .width(Length::Fill)
            .clip(true),
            text(truncate_chars(&active_theme_label, 14))
                .size(11)
                .color(p.text_muted)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding([7, 10])
    .width(Length::Fill)
    .style(theme::ghost_button)
    .on_press(UiMessage::OpenSettingsModal(SettingsTab::Appearance));

    let menu_card = container(
        column![
            profile_header,
            host_badge,
            rule::horizontal(1).style(theme::subtle_rule),
            menu_item(
                icons::settings(),
                s.settings_title,
                p.text_primary,
                UiMessage::OpenSettingsModal(SettingsTab::General),
            ),
            themes_menu_item,
            menu_item(
                icons::keyboard(),
                shortcuts_menu_label(lang),
                p.text_primary,
                UiMessage::OpenShortcutsGuideModal,
            ),
            menu_item(
                icons::tasks(),
                s.my_tasks,
                p.text_primary,
                UiMessage::OpenTasksGlobalModal(TasksGlobalTab::AssignedToMe),
            ),
            menu_item(
                icons::bookmark(),
                s.bookmarks,
                p.text_primary,
                UiMessage::OpenTasksGlobalModal(TasksGlobalTab::Bookmarks),
            ),
            menu_item(
                icons::refresh(),
                s.check_updates,
                p.text_primary,
                UiMessage::OpenUpdateModal,
            ),
            menu_item(
                icons::info_box(),
                APP_NAME,
                p.text_primary,
                UiMessage::OpenAboutModal,
            ),
            rule::horizontal(1).style(theme::subtle_rule),
            menu_item(
                icons::logout(),
                s.logout,
                p.danger,
                UiMessage::LogoutRequested,
            ),
        ]
        .spacing(4)
        .width(Length::Fill),
    )
    .padding(10)
    .width(Length::Fixed(288.0))
    .style(theme::popover_card);

    // Absorb clicks on the card itself; dismiss when clicking anywhere outside
    let positioned = container(opaque(menu_card))
        .padding(Padding {
            top: 52.0,
            right: 12.0,
            bottom: 0.0,
            left: 0.0,
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Right)
        .align_y(Vertical::Top);

    Some(
        mouse_area(positioned)
            .on_press(UiMessage::ToggleHeaderProfileMenu)
            .into(),
    )
}

fn render_avatar<'a>(
    state: &'a NativeAppState,
    url: &str,
    name: &str,
    seed_id: u64,
    size: f32,
) -> Element<'a, UiMessage> {
    if let Some(handle) = state.media_handle(url) {
        image(handle.clone())
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .content_fit(ContentFit::Cover)
            .border_radius(size / 2.0)
            .into()
    } else {
        container(
            text(theme::initials(name))
                .size((size * 0.40).max(10.0))
                .font(theme::font_bold()),
        )
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .style(theme::avatar_circle(theme::avatar_color(seed_id)))
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspiring_quotes_are_populated_and_wrap_across_all_languages() {
        for lang in [Language::Vi, Language::En, Language::Ja] {
            let list = quotes_for(lang);
            assert!(
                list.len() >= 24,
                "expected >= 24 quotes for {lang:?}, got {}",
                list.len()
            );
            for q in list {
                assert!(!q.text.trim().is_empty());
                assert!(!q.author.trim().is_empty());
            }
            assert_eq!(quote_for(lang, 0), quote_for(lang, list.len()));
            assert_eq!(quote_for(lang, 3), quote_for(lang, list.len() * 4 + 3));
            let _ = quote_for(lang, usize::MAX);
            assert!(!next_quote_hint(lang).is_empty());
        }
    }

    #[test]
    fn quote_truncation_handles_vietnamese_and_japanese_cleanly() {
        let short_vi = truncate_for_px("Tập trung sâu tạo nên những dòng code bền vững.", 110.0, 12.0);
        assert!(short_vi.ends_with('…'));

        let short_ja = truncate_for_px("明快なコミュニケーションがチーム全体の速度を上げる。", 90.0, 12.0);
        assert!(short_ja.ends_with('…'));

        let fits = truncate_for_px("Make it work.", 200.0, 12.0);
        assert_eq!(fits, "Make it work.");
    }

    #[test]
    fn header_shortcut_badges_match_actual_app_bindings() {
        let search = search_shortcut_badge();
        assert!(
            search == "Ctrl+Shift+K" || search == "⌘⇧K",
            "Global Search badge must use Shift+K (never Ctrl+K): {search}"
        );
        for lang in [Language::Vi, Language::En, Language::Ja] {
            assert!(shortcuts_guide_tooltip(lang).contains("F1"));
            assert!(!shortcuts_menu_label(lang).is_empty());
            assert!(!scheduled_messages_tooltip(lang, 0).is_empty());
            assert!(scheduled_messages_tooltip(lang, 3).contains('3'));
        }
    }

    #[test]
    fn theme_tooltip_and_menu_helpers_include_active_theme_name() {
        assert_eq!(active_theme_display_name(true, None), "Chatwork Dark");
        assert_eq!(active_theme_display_name(false, None), "Chatwork Light");
        assert_eq!(
            active_theme_display_name(false, Some("   ".to_string())),
            "Chatwork Light"
        );
        assert_eq!(
            active_theme_display_name(true, Some("Tokyo Night".to_string())),
            "Tokyo Night"
        );

        for lang in [Language::Vi, Language::En, Language::Ja] {
            assert!(theme_toggle_tooltip(lang, "Tokyo Night").contains("Tokyo Night"));
            assert!(!appearance_themes_menu_label(lang).is_empty());
        }
    }
}
