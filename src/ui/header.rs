//! 48px Global Header Bar matching Web Chatwork (`#13202F` Light / `#12161B` Dark)
//! with Inspiring Quotes on the left, ergonomic dead-center Search (`Ctrl+Shift+K` / `⌘⇧K`),
//! right-aligned Chatwork action bar + Shortcuts Guide button, and floating Account Profile dropdown.

use std::sync::LazyLock;
use std::time::Duration;

use iced::alignment::{Horizontal, Vertical};
use iced::widget::{
    button, column, container, image, mouse_area, opaque, row, rule, space, svg, text, text_input,
    tooltip,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Padding, Shadow};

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

/// Authentic Chatwork Web red 4-petal emblem (`#F03748`) shown in the top-left
/// of the 48px Maruni navy Global Header when Chatwork Web 100% UI mode is active.
static CHATWORK_WEB_BRAND_MARK: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">"##,
            r##"<path d="M6.9 2.9a4 4 0 1 0 0 8h4v-4a4 4 0 0 0-4-4Z" fill="#F03748"/>"##,
            r##"<path d="M17.1 2.9a4 4 0 0 0-4 4v4h4a4 4 0 1 0 0-8Z" fill="#F03748"/>"##,
            r##"<path d="M17.1 21.1a4 4 0 1 0 0-8h-4v4a4 4 0 0 0 4 4Z" fill="#F03748"/>"##,
            r##"<path d="M6.9 21.1a4 4 0 0 0 4-4v-4h-4a4 4 0 1 0 0 8Z" fill="#F03748"/>"##,
            r#"</svg>"#,
        )
        .as_bytes(),
    )
});

fn chatwork_web_brand_mark() -> svg::Handle {
    CHATWORK_WEB_BRAND_MARK.clone()
}

/// Inline monochrome `panel-left-close` SVG shown when the left sidebar is open (click to hide).
static SIDEBAR_LEFT_CLOSE_ICON: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<rect x="3" y="3" width="18" height="18" rx="2"/>"##,
            r##"<line x1="9" y1="3" x2="9" y2="21"/>"##,
            r##"<polyline points="16 15 13 12 16 9"/>"##,
            r#"</svg>"#,
        )
        .as_bytes(),
    )
});

/// Inline monochrome `panel-left-open` SVG shown when the left sidebar is collapsed (click to show).
static SIDEBAR_LEFT_OPEN_ICON: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
            r##"<rect x="3" y="3" width="18" height="18" rx="2"/>"##,
            r##"<line x1="9" y1="3" x2="9" y2="21"/>"##,
            r##"<polyline points="14 9 17 12 14 15"/>"##,
            r#"</svg>"#,
        )
        .as_bytes(),
    )
});

fn sidebar_toggle_icon(collapsed: bool) -> svg::Handle {
    if collapsed {
        SIDEBAR_LEFT_OPEN_ICON.clone()
    } else {
        SIDEBAR_LEFT_CLOSE_ICON.clone()
    }
}

fn left_sidebar_toggle_tooltip(lang: Language, collapsed: bool) -> &'static str {
    match (lang, collapsed) {
        (Language::Vi, false) => "Ẩn sidebar trái",
        (Language::Vi, true) => "Hiện sidebar trái",
        (Language::En, false) => "Hide left sidebar",
        (Language::En, true) => "Show left sidebar",
        (Language::Ja, false) => "左サイドバーを隠す",
        (Language::Ja, true) => "左サイドバーを表示",
    }
}

/// Whether the subtle inspiring quote pill fits cleanly beside the Chatwork brand wordmark
/// and navigation cluster in Chatwork Web 100% UI mode without clipping.
fn should_show_web_ui_quote(left_wing_est_w: f32, left_reserved_px: f32) -> bool {
    (left_wing_est_w - left_reserved_px) >= 96.0
}

/// Right-side header utility icon tint: live Chatwork Web Maruni soft-blue `#CADAF7` in Web UI mode,
/// `p.header_text` for all other themes.
fn header_utility_icon_color(web_ui: bool, p: theme::ChatworkPalette) -> Color {
    if web_ui {
        theme::hex(0xCADAF7)
    } else {
        p.header_text
    }
}

fn truncate_for_px_with_mono(input: &str, available_px: f32, font_px: f32, is_mono: bool) -> String {
    let single_line = input.replace(['\r', '\n'], " ");
    let trimmed = single_line.trim();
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

fn truncate_for_px(input: &str, available_px: f32, font_px: f32) -> String {
    let is_mono = !theme::is_proportional_ui_font();
    truncate_for_px_with_mono(input, available_px, font_px, is_mono)
}

/// Renders the 48px Global Navigation Header with balanced 3-zone ergonomic layout:
/// - Left wing: fixed sync status dot + Back/Forward arrows + clickable Inspiring Quote
/// - Dead-center: responsive Global Search bar (`Ctrl+K` / `Cmd+K`)
/// - Right wing: Chatwork action icons + Account profile trigger
pub fn view<'a>(state: &'a NativeAppState) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let web_ui = theme::is_chatwork_web_ui_mode();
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

    // 1. Far-left fixed controls: Sync Status indicator (animated when syncing) + Back/Forward navigation
    let is_syncing = matches!(
        state.sync_status,
        SyncStatus::Connecting | SyncStatus::Reconnecting { .. }
    );
    let (sync_color, sync_label, is_disconnected) = match &state.sync_status {
        SyncStatus::Connected => (p.success, s.connected, false),
        SyncStatus::Connecting => (p.warning, s.connecting, false),
        SyncStatus::Reconnecting { .. } => (p.warning, s.reconnecting, false),
        SyncStatus::Disconnected | SyncStatus::Error(_) => (p.danger, s.offline, true),
    };

    let sync_indicator: Element<'a, UiMessage> = if is_syncing {
        icons::icon_rotated(
            icons::refresh(),
            13.0,
            sync_color,
            state.animation_spin_radians(),
        )
        .into()
    } else {
        container(space().width(9).height(9))
            .style(theme::avatar_circle(sync_color))
            .into()
    };
    let sync_tooltip = format!("{sync_label} · {APP_NAME} v{APP_VERSION}");

    let sync_btn = tooltip(
        button(sync_indicator)
            .padding(if is_syncing { [5, 5] } else { [7, 7] })
            .style(theme::header_icon_button)
            .on_press(if is_disconnected {
                UiMessage::RetryReconnect
            } else {
                UiMessage::OpenAboutModal
            }),
        container(
            text(sync_tooltip)
                .size(11)
                .font(theme::active_ui_font())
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

    let mut left_row = row![].spacing(6).align_y(Alignment::Center);
    let mut left_reserved_px = 86.0f32;

    // Far-left Hide / Show Left Sidebar button (works across all classic & plugin themes)
    let sidebar_toggle_btn = tooltip(
        button(
            container(icons::icon(
                sidebar_toggle_icon(state.web_sidebar_collapsed),
                15.0,
                if state.web_sidebar_collapsed {
                    p.header_text
                } else {
                    header_utility_icon_color(web_ui, p)
                },
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .padding(0)
        .width(Length::Fixed(28.0))
        .height(Length::Fixed(28.0))
        .style(if state.web_sidebar_collapsed {
            theme::header_active_button
        } else {
            theme::header_icon_button
        })
        .on_press(UiMessage::WebToggleSidebarCollapsed),
        container(
            text(left_sidebar_toggle_tooltip(
                lang,
                state.web_sidebar_collapsed,
            ))
            .size(11)
            .font(theme::active_ui_font())
            .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    )
    .delay(Duration::from_millis(300));
    left_row = left_row.push(sidebar_toggle_btn);
    left_reserved_px += 32.0;

    if web_ui {
        // Authentic Chatwork Web compact brand mark + bold "Chatwork" wordmark on the far left
        let brand_btn = tooltip(
            button(
                row![
                    svg(chatwork_web_brand_mark())
                        .width(Length::Fixed(20.0))
                        .height(Length::Fixed(20.0))
                        .content_fit(ContentFit::Contain),
                    text("Chatwork")
                        .size(15)
                        .font(theme::font_bold())
                        .color(p.header_text)
                        .wrapping(text::Wrapping::None),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([4, 6])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenAboutModal),
            container(
                text(format!("Chatwork · {APP_NAME} v{APP_VERSION}"))
                    .size(11)
                    .font(theme::active_ui_font())
                    .shaping(text::Shaping::Advanced),
            )
            .padding([4, 8])
            .style(theme::tooltip_box),
            tooltip::Position::Bottom,
        );
        left_row = left_row.push(brand_btn);
        left_reserved_px += 114.0;
    }

    left_row = left_row.push(nav_cluster);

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

    // Inspiring Quote strip (in Web UI mode, shown cleanly after the brand wordmark when wide enough)
    let quote = quote_for(lang, state.header_quote_index);
    let left_wing_est_w = if is_wide {
        ((logical_w - search_w - 48.0) / 2.0).max(160.0)
    } else {
        (logical_w - search_w - if web_ui { 410.0 } else { 398.0 }).max(120.0)
    };
    let show_quote = !web_ui || should_show_web_ui_quote(left_wing_est_w, left_reserved_px);
    if show_quote {
        let quote_avail_px = (left_wing_est_w - left_reserved_px - 36.0).max(56.0);
        let display_quote = truncate_for_px(quote.text, quote_avail_px, 12.0);
        let quote_icon_color = if web_ui {
            p.header_text_muted
        } else {
            p.accent_primary
        };
        let quote_text_color = if web_ui {
            p.header_text_muted
        } else {
            p.header_text
        };

        let quote_pill = tooltip(
            button(
                row![
                    icons::icon(icons::quote(), 13.0, quote_icon_color),
                    container(
                        text(display_quote)
                            .size(12)
                            .font(theme::active_ui_font())
                            .color(quote_text_color)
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
                        .font(theme::active_ui_font())
                        .color(theme::contrast_text_for(if p.is_dark {
                            theme::hex(0x0B0E12)
                        } else {
                            theme::hex(0x1E2936)
                        }))
                        .shaping(text::Shaping::Advanced),
                    text(format!("— {}  ·  {}", quote.author, next_quote_hint(lang)))
                        .size(11)
                        .font(theme::active_ui_font())
                        .color(theme::hex(0xC8D4E3))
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
    }

    let left_wing = container(left_row.width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Vertical::Center)
        .clip(true);

    // 2. Dead-center ergonomic Live Global Search Bar (`Ctrl+Shift+K` / `⌘⇧K`)
    let search_shortcut_label = search_shortcut_badge();
    let has_search_query = !state.header_search_query.is_empty();
    let search_icon_msg = if !state.header_search_query.trim().is_empty() {
        UiMessage::HeaderSearchSubmit
    } else {
        UiMessage::OpenGlobalSearch
    };

    let search_icon_btn = tooltip(
        button(icons::icon(
            icons::search(),
            14.0,
            if has_search_query {
                p.header_text
            } else {
                p.header_text_muted
            },
        ))
        .padding([6, 6])
        .style(theme::header_icon_button)
        .on_press(search_icon_msg),
        container(
            text(format!(
                "{} ({search_shortcut_label})",
                s.global_search_placeholder.trim_end_matches(&['.', '…'][..])
            ))
            .size(11)
            .font(theme::active_ui_font())
            .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    )
    .delay(Duration::from_millis(350));

    let live_search_input = if web_ui {
        text_input(s.global_search_placeholder, &state.header_search_query)
            .id(state.header_search_input_id.clone())
            .on_input(UiMessage::HeaderSearchQueryChanged)
            .on_submit(UiMessage::HeaderSearchSubmit)
            .font(theme::active_ui_font())
            .size(13)
            .padding([4, 4])
            .width(Length::Fill)
            .style(move |theme_ref: &iced::Theme, _status: text_input::Status| {
                let pal = theme::palette_from_theme(theme_ref);
                text_input::Style {
                    background: Background::Color(Color::TRANSPARENT),
                    border: Border::default(),
                    icon: pal.header_text_muted,
                    placeholder: pal.header_text_muted,
                    value: pal.header_text,
                    selection: theme::hex(0x2E5190),
                }
            })
    } else {
        text_input(s.global_search_placeholder, &state.header_search_query)
            .id(state.header_search_input_id.clone())
            .on_input(UiMessage::HeaderSearchQueryChanged)
            .on_submit(UiMessage::HeaderSearchSubmit)
            .font(theme::active_ui_font())
            .size(13)
            .padding([4, 6])
            .width(Length::Fill)
            .style(theme::header_search_input)
    };

    let trailing_accessory: Element<'a, UiMessage> = if has_search_query {
        button(icons::icon(icons::close(), 12.0, p.header_text_muted))
            .padding(if web_ui { [4, 5] } else { [5, 6] })
            .style(theme::header_icon_button)
            .on_press(UiMessage::HeaderSearchQueryChanged(String::new()))
            .into()
    } else {
        button(
            container(
                text(search_shortcut_label)
                    .size(10)
                    .font(theme::font_mono())
                    .color(p.header_text_muted)
                    .wrapping(text::Wrapping::None),
            )
            .padding([2, 6])
            .style(move |_: &iced::Theme| container::Style {
                background: Some(Background::Color(if web_ui {
                    theme::hex(0x13202F)
                } else {
                    theme::hex_alpha(0xFFFFFF, 0.09)
                })),
                border: Border {
                    color: if web_ui {
                        theme::hex(0x36506E)
                    } else {
                        theme::hex_alpha(0xFFFFFF, 0.18)
                    },
                    width: 1.0,
                    radius: 4.0.into(),
                },
                snap: true,
                ..Default::default()
            }),
        )
        .padding(0)
        .style(theme::header_icon_button)
        .on_press(UiMessage::OpenGlobalSearch)
        .into()
    };

    let search_bar_el: Element<'a, UiMessage> = if web_ui {
        container(
            row![search_icon_btn, live_search_input, trailing_accessory]
                .spacing(2)
                .align_y(Alignment::Center)
                .width(Length::Fill),
        )
        .padding([0, 5])
        .width(Length::Fixed(search_w))
        .height(Length::Fixed(32.0))
        .align_y(Vertical::Center)
        .style(|_: &iced::Theme| container::Style {
            background: Some(Background::Color(theme::hex(0x182D46))),
            border: Border {
                color: theme::hex(0x36506E),
                width: 1.0,
                radius: 5.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
            ..Default::default()
        })
        .into()
    } else {
        row![search_icon_btn, live_search_input, trailing_accessory]
            .spacing(4)
            .align_y(Alignment::Center)
            .width(Length::Fixed(search_w))
            .into()
    };

    let center_zone = container(search_bar_el)
        .width(Length::Fixed(search_w))
        .height(Length::Fill)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center);

    // 3. Right Action Buttons matching Web Chatwork Header
    let utility_icon_color = header_utility_icon_color(web_ui, p);

    // New Group Chat (+)
    let new_group_btn = tooltip(
        button(icons::icon(icons::plus(), 17.0, utility_icon_color))
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenCreateGroupModal),
        container(text(s.new_group_chat).size(11).font(theme::active_ui_font()))
            .padding([4, 8])
            .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // My Tasks + badge
    let tasks_content = if state.total_my_tasks_count > 0 {
        row![
            icons::icon(icons::tasks(), 16.0, utility_icon_color),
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
        row![icons::icon(icons::tasks(), 16.0, utility_icon_color)].align_y(Alignment::Center)
    };
    let tasks_btn = tooltip(
        button(tasks_content)
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenTasksGlobalModal(
                TasksGlobalTab::AssignedToMe,
            )),
        container(text(s.my_tasks).size(11).font(theme::active_ui_font()))
            .padding([4, 8])
            .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // Contacts + incoming pending requests badge
    let pending_contacts = state.incoming_requests.len() as u32;
    let contacts_content = if pending_contacts > 0 {
        row![
            icons::icon(icons::contacts(), 16.0, utility_icon_color),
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
        row![icons::icon(icons::contacts(), 16.0, utility_icon_color)].align_y(Alignment::Center)
    };
    let contacts_btn = tooltip(
        button(contacts_content)
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenContactsModal),
        container(text(s.contacts).size(11).font(theme::active_ui_font()))
            .padding([4, 8])
            .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // Bookmarks
    let bookmarks_btn = tooltip(
        button(icons::icon(icons::bookmark(), 16.0, utility_icon_color))
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenTasksGlobalModal(TasksGlobalTab::Bookmarks)),
        container(text(s.bookmarks).size(11).font(theme::active_ui_font()))
            .padding([4, 8])
            .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // Scheduled Messages + pending count badge
    let pending_scheduled = state.total_pending_scheduled_count();
    let scheduled_content = if pending_scheduled > 0 {
        row![
            icons::icon(icons::clock(), 16.0, utility_icon_color),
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
        row![icons::icon(icons::clock(), 16.0, utility_icon_color)].align_y(Alignment::Center)
    };
    let scheduled_btn = tooltip(
        button(scheduled_content)
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenScheduledListModal),
        container(
            text(scheduled_messages_tooltip(lang, pending_scheduled))
                .size(11)
                .font(theme::active_ui_font())
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // Refresh (rotates smoothly while syncing/reconnecting)
    let refresh_icon = if is_syncing {
        icons::icon_rotated(
            icons::refresh(),
            15.0,
            utility_icon_color,
            state.animation_spin_radians(),
        )
    } else {
        icons::icon(icons::refresh(), 15.0, utility_icon_color)
    };
    let refresh_btn = tooltip(
        button(refresh_icon)
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::RefreshAllData),
        container(
            text(format!("{} ({})", s.refresh, refresh_shortcut_badge()))
                .size(11)
                .font(theme::active_ui_font())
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
            utility_icon_color,
        ))
        .padding([6, 8])
        .style(theme::header_icon_button)
        .on_press(UiMessage::QuickToggleTheme),
        container(
            text(theme_toggle_tooltip(lang, &active_theme_label))
                .size(11)
                .font(theme::active_ui_font())
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // Keyboard Shortcuts Guide
    let shortcuts_btn = tooltip(
        button(icons::icon(icons::keyboard(), 16.0, utility_icon_color))
            .padding([6, 8])
            .style(theme::header_icon_button)
            .on_press(UiMessage::OpenShortcutsGuideModal),
        container(
            text(shortcuts_guide_tooltip(lang))
                .size(11)
                .font(theme::active_ui_font())
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 8])
        .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    );

    // THK Settings Gear
    let settings_btn = tooltip(
        button(icons::icon(icons::settings(), 16.0, utility_icon_color))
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
            .font(theme::active_ui_font())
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

    let mut right_group = row![
        new_group_btn,
        tasks_btn,
        contacts_btn,
        bookmarks_btn,
        scheduled_btn,
        refresh_btn,
        theme_btn,
        shortcuts_btn,
        settings_btn,
    ]
    .spacing(3)
    .align_y(Alignment::Center);

    if web_ui {
        // Subtle 1px #36506E vertical divider (22px height) matching www.chatwork.com Maruni header
        let profile_divider = container(
            container(space().width(1).height(22))
                .width(Length::Fixed(1.0))
                .height(Length::Fixed(22.0))
                .style(|_: &iced::Theme| container::Style {
                    background: Some(Background::Color(theme::hex(0x36506E))),
                    snap: true,
                    ..Default::default()
                }),
        )
        .padding([0, 4]);
        right_group = right_group.push(profile_divider);
    }

    right_group = right_group.push(profile_btn);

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
                .font(theme::active_ui_font())
                .color(p.text_secondary),
        );
    }
    if !org.is_empty() {
        identity_col = identity_col.push(
            text(truncate_chars(org, 30))
                .size(11)
                .font(theme::active_ui_font())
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
                text(label)
                    .size(13)
                    .font(theme::active_ui_font())
                    .color(tint),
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
        .font(theme::active_ui_font())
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
                    .font(theme::active_ui_font())
                    .color(p.text_primary)
                    .wrapping(text::Wrapping::None)
                    .shaping(text::Shaping::Advanced),
            )
            .width(Length::Fill)
            .clip(true),
            text(truncate_chars(&active_theme_label, 14))
                .size(11)
                .font(theme::active_ui_font())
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
            .filter_method(image::FilterMethod::Linear)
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

    #[test]
    fn web_ui_header_brand_mark_quote_visibility_and_proportional_truncation() {
        let _mark = chatwork_web_brand_mark();

        // Live Maruni header utility icon tint (#CADAF7 in Web UI mode vs header_text elsewhere)
        let (_, web_light) = theme::resolve_builtin_palette("chatwork-web-100").unwrap();
        let (_, web_dark) = theme::resolve_builtin_palette("chatwork-web-dark-100").unwrap();
        assert_eq!(header_utility_icon_color(true, web_light), theme::hex(0xCADAF7));
        assert_eq!(header_utility_icon_color(true, web_dark), theme::hex(0xCADAF7));
        assert_eq!(
            header_utility_icon_color(false, theme::LIGHT),
            theme::LIGHT.header_text
        );

        // Narrow window hides subtle quote so Chatwork brand mark + nav never clip
        assert!(!should_show_web_ui_quote(210.0, 200.0));
        // Wide window shows subtle quote cleanly after brand wordmark + nav
        assert!(should_show_web_ui_quote(365.0, 200.0));
        assert!(should_show_web_ui_quote(440.0, 200.0));

        // Proportional sans-serif (Web UI mode) fits narrow Latin titles cleanly without premature truncation
        let sample = "Initial illumination list: III-111";
        let mono_trunc = truncate_for_px_with_mono(sample, 180.0, 12.0, true);
        let sans_trunc = truncate_for_px_with_mono(sample, 180.0, 12.0, false);
        assert!(mono_trunc.ends_with('…'));
        assert_eq!(sans_trunc, sample);

        // Far-left Hide/Show sidebar toggle icons & localized tooltips across all 3 languages
        let _open_icon = sidebar_toggle_icon(true);
        let _close_icon = sidebar_toggle_icon(false);
        assert_eq!(left_sidebar_toggle_tooltip(Language::Vi, false), "Ẩn sidebar trái");
        assert_eq!(left_sidebar_toggle_tooltip(Language::Vi, true), "Hiện sidebar trái");
        assert_eq!(left_sidebar_toggle_tooltip(Language::En, false), "Hide left sidebar");
        assert_eq!(left_sidebar_toggle_tooltip(Language::En, true), "Show left sidebar");
        assert_eq!(left_sidebar_toggle_tooltip(Language::Ja, false), "左サイドバーを隠す");
        assert_eq!(left_sidebar_toggle_tooltip(Language::Ja, true), "左サイドバーを表示");
    }
}
