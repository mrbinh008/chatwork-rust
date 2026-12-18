//! Multiple Built-in Themes & External Custom Theme Plugin Engine (pure Rust, UI-independent).
//!
//! Provides 12 curated built-in themes (6 Dark, 6 Light — including exact 100% live Chatwork Web
//! Maruni Light & Dark themes) with WCAG 2.1 AA contrast verification,
//! hex color parsing/formatting, safe theme slug sanitization, and atomic JSON v1
//! plugin loading, importing, deleting, and exporting under `%APPDATA%\Chatwork\themes\`.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const THEME_PLUGIN_SCHEMA_VERSION: u32 = 1;
pub const MAX_THEME_PLUGIN_BYTES: usize = 256 * 1024;
pub const SYSTEM_THEME_ID: &str = "system";
pub const CHATWORK_LIGHT_ID: &str = "chatwork-light";
pub const CHATWORK_DARK_ID: &str = "chatwork-dark";
pub const PLUGIN_ID_PREFIX: &str = "plugin:";

const MAX_THEME_NAME_CHARS: usize = 80;
const MAX_THEME_SLUG_LEN: usize = 48;

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

const fn rgba(rgb: u32, a: f32) -> [f32; 4] {
    [
        ((rgb >> 16) & 0xFF) as f32 / 255.0,
        ((rgb >> 8) & 0xFF) as f32 / 255.0,
        (rgb & 0xFF) as f32 / 255.0,
        a,
    ]
}

const fn rgb(hex_rgb: u32) -> [f32; 4] {
    rgba(hex_rgb, 1.0)
}

fn srgb_to_linear(c: f32) -> f32 {
    let v = c.clamp(0.0, 1.0);
    if v <= 0.03928 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 2.1 relative luminance for an sRGB `[r, g, b, a]` color (`0.0..=1.0`).
pub fn relative_luminance(rgba: [f32; 4]) -> f32 {
    0.2126 * srgb_to_linear(rgba[0])
        + 0.7152 * srgb_to_linear(rgba[1])
        + 0.0722 * srgb_to_linear(rgba[2])
}

/// WCAG 2.1 contrast ratio (`1.0..=21.0`) between foreground and background sRGB colors.
pub fn contrast_ratio(fg: [f32; 4], bg: [f32; 4]) -> f32 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

/// Select crisp white (`#FFFFFF`) or near-black (`#0F141A`) text — whichever yields
/// strictly higher WCAG 2.1 contrast ratio against `bg`.
pub fn best_contrast_text_rgba(bg: [f32; 4]) -> [f32; 4] {
    const WHITE: [f32; 4] = rgb(0xFFFFFF);
    const DARK: [f32; 4] = rgb(0x0F141A);
    if contrast_ratio(WHITE, bg) > contrast_ratio(DARK, bg) {
        WHITE
    } else {
        DARK
    }
}

/// Five representative swatches used to draw theme cards in Settings -> Appearance.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemePreviewSwatches {
    pub header_bg: [f32; 4],
    pub sidebar_bg: [f32; 4],
    pub timeline_bg: [f32; 4],
    pub accent_primary: [f32; 4],
    pub text_primary: [f32; 4],
}

/// Metadata & preview swatches for a built-in curated theme.
#[derive(Debug, Clone, PartialEq)]
pub struct BuiltinThemeSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub description_vi: &'static str,
    pub description_en: &'static str,
    pub is_dark: bool,
    pub preview: ThemePreviewSwatches,
}

fn default_schema_version() -> u32 {
    THEME_PLUGIN_SCHEMA_VERSION
}

fn default_base_theme() -> String {
    "dark".to_string()
}

/// On-disk JSON v1 schema for external custom theme plugins (`themes/<slug>.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemePluginManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_base_theme")]
    pub base: String,
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
}

/// Validated, parsed custom theme plugin ready for `ChatworkPalette` overlay.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedThemePlugin {
    /// Always `format!("plugin:{slug}")`.
    pub id: String,
    pub slug: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    pub base: String,
    pub is_dark: bool,
    pub colors: HashMap<String, [f32; 4]>,
    pub preview: ThemePreviewSwatches,
    pub file_path: PathBuf,
}

const LIGHT_PREVIEW: ThemePreviewSwatches = ThemePreviewSwatches {
    header_bg: rgb(0x13202F),
    sidebar_bg: rgb(0xF5F5F4),
    timeline_bg: rgb(0xFFFFFF),
    accent_primary: rgb(0x006699),
    text_primary: rgb(0x1F2328),
};

const DARK_PREVIEW: ThemePreviewSwatches = ThemePreviewSwatches {
    header_bg: rgb(0x12161B),
    sidebar_bg: rgb(0x1B1F24),
    timeline_bg: rgb(0x161A1E),
    accent_primary: rgb(0x2374C2),
    text_primary: rgb(0xE6EDF3),
};

static BUILTIN_THEMES: &[BuiltinThemeSpec] = &[
    BuiltinThemeSpec {
        id: "chatwork-web-100",
        name: "Chatwork Web 100%",
        description_vi: "Giao diện sáng chuẩn 100% Chatwork bản Web (Maruni Light).",
        description_en: "100% authentic live Chatwork Web Maruni Light UI palette.",
        is_dark: false,
        preview: ThemePreviewSwatches {
            header_bg: rgb(0x13202F),
            sidebar_bg: rgb(0xEBEFF4),
            timeline_bg: rgb(0xF8FAFC),
            accent_primary: rgb(0x1A51B7),
            text_primary: rgb(0x242424),
        },
    },
    BuiltinThemeSpec {
        id: "chatwork-web-dark-100",
        name: "Chatwork Web Dark 100%",
        description_vi: "Giao diện tối chuẩn 100% Chatwork bản Web (Maruni Dark).",
        description_en: "100% authentic live Chatwork Web Maruni Dark UI palette.",
        is_dark: true,
        preview: ThemePreviewSwatches {
            header_bg: rgb(0x13202F),
            sidebar_bg: rgb(0x0D1723),
            timeline_bg: rgb(0x13202F),
            accent_primary: rgb(0x78A7FF),
            text_primary: rgb(0xDCE0E5),
        },
    },
    BuiltinThemeSpec {
        id: CHATWORK_LIGHT_ID,
        name: "Chatwork Light",
        description_vi: "Giao diện sáng chuẩn Chatwork Web chính thức.",
        description_en: "Official Chatwork Web Light interface.",
        is_dark: false,
        preview: LIGHT_PREVIEW,
    },
    BuiltinThemeSpec {
        id: CHATWORK_DARK_ID,
        name: "Chatwork Dark",
        description_vi: "Giao diện tối chuẩn Chatwork dịu mắt.",
        description_en: "Official Chatwork Dark interface.",
        is_dark: true,
        preview: DARK_PREVIEW,
    },
    BuiltinThemeSpec {
        id: "tokyo-night",
        name: "Tokyo Night",
        description_vi: "Tông xanh đêm hiện đại lấy cảm hứng từ Tokyo Night.",
        description_en: "Modern midnight indigo inspired by Tokyo Night.",
        is_dark: true,
        preview: ThemePreviewSwatches {
            header_bg: rgb(0x16161E),
            sidebar_bg: rgb(0x1A1B26),
            timeline_bg: rgb(0x1F2335),
            accent_primary: rgb(0x7AA2F7),
            text_primary: rgb(0xC8D3FA),
        },
    },
    BuiltinThemeSpec {
        id: "catppuccin-mocha",
        name: "Catppuccin Mocha",
        description_vi: "Bảng màu tối pastel êm dịu phong cách Catppuccin Mocha.",
        description_en: "Soothing pastel dark palette by Catppuccin Mocha.",
        is_dark: true,
        preview: ThemePreviewSwatches {
            header_bg: rgb(0x11111B),
            sidebar_bg: rgb(0x181825),
            timeline_bg: rgb(0x1E1E2E),
            accent_primary: rgb(0x89B4FA),
            text_primary: rgb(0xCDD6F4),
        },
    },
    BuiltinThemeSpec {
        id: "dracula",
        name: "Dracula",
        description_vi: "Tông tối tương phản cao với điểm nhấn tím Dracula.",
        description_en: "High-contrast dark theme with Dracula purple accents.",
        is_dark: true,
        preview: ThemePreviewSwatches {
            header_bg: rgb(0x191A21),
            sidebar_bg: rgb(0x21222C),
            timeline_bg: rgb(0x282A36),
            accent_primary: rgb(0xBD93F9),
            text_primary: rgb(0xF8F8F2),
        },
    },
    BuiltinThemeSpec {
        id: "nord",
        name: "Nord Frost",
        description_vi: "Tông xám Bắc Cực mát dịu với điểm nhấn xanh băng.",
        description_en: "Arctic north-bluish palette with frost cyan accents.",
        is_dark: true,
        preview: ThemePreviewSwatches {
            header_bg: rgb(0x242933),
            sidebar_bg: rgb(0x292E39),
            timeline_bg: rgb(0x2E3440),
            accent_primary: rgb(0x88C0D0),
            text_primary: rgb(0xECEFF4),
        },
    },
    BuiltinThemeSpec {
        id: "gruvbox-dark",
        name: "Gruvbox Dark",
        description_vi: "Tông nâu trầm ấm cổ điển với điểm nhấn vàng hổ phách.",
        description_en: "Warm retro groove dark palette with amber gold accents.",
        is_dark: true,
        preview: ThemePreviewSwatches {
            header_bg: rgb(0x1D2021),
            sidebar_bg: rgb(0x242424),
            timeline_bg: rgb(0x282828),
            accent_primary: rgb(0xFABD2F),
            text_primary: rgb(0xEBDBB2),
        },
    },
    BuiltinThemeSpec {
        id: "github-light",
        name: "GitHub Clean",
        description_vi: "Giao diện sáng sắc nét, sạch sẽ phong cách GitHub.",
        description_en: "Crisp, high-clarity light theme inspired by GitHub.",
        is_dark: false,
        preview: ThemePreviewSwatches {
            header_bg: rgb(0x24292F),
            sidebar_bg: rgb(0xF6F8FA),
            timeline_bg: rgb(0xFFFFFF),
            accent_primary: rgb(0x0969DA),
            text_primary: rgb(0x1F2328),
        },
    },
    BuiltinThemeSpec {
        id: "catppuccin-latte",
        name: "Catppuccin Latte",
        description_vi: "Giao diện sáng pastel nhẹ mắt với thanh tiêu đề tối.",
        description_en: "Gentle pastel light surfaces with crisp dark header.",
        is_dark: false,
        preview: ThemePreviewSwatches {
            header_bg: rgb(0x303446),
            sidebar_bg: rgb(0xE6E9EF),
            timeline_bg: rgb(0xEFF1F5),
            accent_primary: rgb(0x1A5CE0),
            text_primary: rgb(0x2D3045),
        },
    },
    BuiltinThemeSpec {
        id: "solarized-light",
        name: "Solarized Light",
        description_vi: "Tông giấy kem ấm giảm chói mắt khi làm việc lâu.",
        description_en: "Warm parchment light palette designed to reduce eye strain.",
        is_dark: false,
        preview: ThemePreviewSwatches {
            header_bg: rgb(0x073642),
            sidebar_bg: rgb(0xEEE8D5),
            timeline_bg: rgb(0xFDF6E3),
            accent_primary: rgb(0x146EAA),
            text_primary: rgb(0x073642),
        },
    },
];

/// Return all 12 curated built-in themes.
pub fn builtin_themes() -> &'static [BuiltinThemeSpec] {
    BUILTIN_THEMES
}

/// Look up a built-in theme specification by ID (case-insensitive).
pub fn builtin_theme_by_id(id: &str) -> Option<&'static BuiltinThemeSpec> {
    let norm = id.trim();
    BUILTIN_THEMES
        .iter()
        .find(|spec| spec.id.eq_ignore_ascii_case(norm))
}

/// Return `(base_kind_dark_or_light, is_dark, token_overrides)` for any of the 12 built-in themes.
pub fn builtin_theme_overrides(id: &str) -> Option<(&'static str, bool, Vec<(&'static str, [f32; 4])>)> {
    let norm = id.trim().to_ascii_lowercase();
    match norm.as_str() {
        "chatwork-web-100" => Some((
            "light",
            false,
            vec![
                ("header_bg", rgb(0x13202F)),
                ("header_item_hover", rgb(0x1E3651)),
                ("header_item_active", rgb(0x153458)),
                ("header_input_bg", rgb(0x182D46)),
                ("header_text", rgb(0xFFFFFF)),
                ("header_text_muted", rgb(0xB0BECE)),
                ("sidebar_bg", rgb(0xEBEFF4)),
                ("sidebar_item_hover", rgb(0xFFFFFF)),
                ("sidebar_item_active", rgb(0xDBE6F3)),
                ("sidebar_folder_bg", rgb(0xE1E7F0)),
                ("timeline_bg", rgb(0xF8FAFC)),
                ("timeline_msg_hover", rgb(0xFFFFFF)),
                ("timeline_mention_bg", rgb(0xE4F6F3)),
                ("timeline_highlight_bg", rgb(0xDCF0FA)),
                ("room_info_bg", rgb(0xEBEFF4)),
                ("surface_elevated", rgb(0xFFFFFF)),
                ("surface_subtle", rgb(0xEBEFF4)),
                ("surface_hover", rgb(0xE1E7F0)),
                ("border_subtle", rgb(0xD2DBE5)),
                ("border_strong", rgb(0xA9BACE)),
                ("text_primary", rgb(0x242424)),
                ("text_secondary", rgb(0x474747)),
                ("text_muted", rgb(0x5C646E)),
                ("text_on_accent", rgb(0xFFFFFF)),
                ("accent_primary", rgb(0x1A51B7)),
                ("accent_hover", rgb(0x255FD0)),
                ("accent_soft", rgb(0xDBE6F3)),
                ("badge_unread", rgb(0x436475)),
                ("badge_mention", rgb(0xD10013)),
                ("tag_to_bg", rgb(0x57CAB3)),
                ("tag_to_fg", rgb(0x004235)),
                ("tag_reply_bg", rgb(0xDBE6F3)),
                ("tag_reply_fg", rgb(0x1A50B7)),
                ("info_box_border", rgb(0xB8C2CC)),
                ("info_box_bg", rgb(0xFFFFFF)),
                ("info_title_bg", rgb(0xEBEFF4)),
                ("code_bg", rgb(0xE6EBF0)),
                ("code_border", rgb(0xD2DBE5)),
                ("quote_border", rgb(0x436475)),
                ("quote_bg", rgb(0xF1F5F9)),
                ("reaction_bg", rgb(0xF8FAFC)),
                ("reaction_active_bg", rgb(0xDCE8F7)),
                ("reaction_active_border", rgb(0x2E5190)),
                ("translation_bg", rgb(0xEDF5FD)),
                ("translation_border", rgb(0xA9C8EB)),
                ("unread_divider", rgb(0xC42760)),
                ("quick_leave_bg", rgb(0xE4F6F3)),
                ("quick_leave_border", rgb(0x57CAB3)),
                ("edit_banner_bg", rgb(0xFFF6D6)),
                ("task_overdue", rgb(0xC42760)),
                ("success", rgb(0x197A00)),
                ("warning", rgb(0x8A5400)),
                ("danger", rgb(0xD10013)),
                ("danger_soft", rgb(0xFCE8EA)),
                ("backdrop", rgba(0x13202F, 0.45)),
                ("shadow_color", rgba(0x13202F, 0.14)),
                ("scrollbar_thumb", rgba(0x436475, 0.32)),
                ("scrollbar_thumb_hover", rgba(0x436475, 0.56)),
            ],
        )),
        "chatwork-web-dark-100" => Some((
            "dark",
            true,
            vec![
                ("header_bg", rgb(0x13202F)),
                ("header_item_hover", rgb(0x1E3651)),
                ("header_item_active", rgb(0x153458)),
                ("header_input_bg", rgb(0x182D46)),
                ("header_text", rgb(0xFFFFFF)),
                ("header_text_muted", rgb(0xB0BECE)),
                ("sidebar_bg", rgb(0x0D1723)),
                ("sidebar_item_hover", rgb(0x16273B)),
                ("sidebar_item_active", rgb(0x09275A)),
                ("sidebar_folder_bg", rgb(0x111F30)),
                ("timeline_bg", rgb(0x13202F)),
                ("timeline_msg_hover", rgb(0x18283B)),
                ("timeline_mention_bg", rgb(0x013738)),
                ("timeline_highlight_bg", rgb(0x1A3A5C)),
                ("room_info_bg", rgb(0x0D1723)),
                ("surface_elevated", rgb(0x182D46)),
                ("surface_subtle", rgb(0x142336)),
                ("surface_hover", rgb(0x1F3552)),
                ("border_subtle", rgb(0x203650)),
                ("border_strong", rgb(0x36506E)),
                ("text_primary", rgb(0xDCE0E5)),
                ("text_secondary", rgb(0xB8C0CA)),
                ("text_muted", rgb(0x92A6B8)),
                ("text_on_accent", rgb(0x0B1524)),
                ("accent_primary", rgb(0x78A7FF)),
                ("accent_hover", rgb(0x94BAFF)),
                ("accent_soft", rgb(0x16305A)),
                ("badge_unread", rgb(0x86A9BB)),
                ("badge_mention", rgb(0xF25C69)),
                ("tag_to_bg", rgb(0x007A61)),
                ("tag_to_fg", rgb(0xFFFFFF)),
                ("tag_reply_bg", rgb(0x153052)),
                ("tag_reply_fg", rgb(0x89B4FF)),
                ("info_box_border", rgb(0x36506E)),
                ("info_box_bg", rgb(0x1D2A39)),
                ("info_title_bg", rgb(0x0D1723)),
                ("code_bg", rgb(0x0E1823)),
                ("code_border", rgb(0x243A54)),
                ("quote_border", rgb(0x86A9BB)),
                ("quote_bg", rgb(0x162436)),
                ("reaction_bg", rgb(0x182D46)),
                ("reaction_active_bg", rgb(0x0F2E5C)),
                ("reaction_active_border", rgb(0x78A7FF)),
                ("translation_bg", rgb(0x162840)),
                ("translation_border", rgb(0x2E5190)),
                ("unread_divider", rgb(0xF25C69)),
                ("quick_leave_bg", rgb(0x013738)),
                ("quick_leave_border", rgb(0x00856A)),
                ("edit_banner_bg", rgb(0x2D2A1A)),
                ("task_overdue", rgb(0xFF7A85)),
                ("success", rgb(0x52D273)),
                ("warning", rgb(0xF2C94C)),
                ("danger", rgb(0xFF7A85)),
                ("danger_soft", rgb(0x3A1A22)),
                ("backdrop", rgba(0x060C14, 0.66)),
                ("shadow_color", rgba(0x000000, 0.45)),
                ("scrollbar_thumb", rgba(0x86A9BB, 0.30)),
                ("scrollbar_thumb_hover", rgba(0x86A9BB, 0.54)),
            ],
        )),
        "chatwork-light" => Some(("light", false, Vec::new())),
        "chatwork-dark" => Some(("dark", true, Vec::new())),
        "tokyo-night" => Some((
            "dark",
            true,
            vec![
                ("header_bg", rgb(0x16161E)),
                ("header_item_hover", rgb(0x222436)),
                ("header_item_active", rgb(0x2F3549)),
                ("header_input_bg", rgb(0x1F2335)),
                ("header_text", rgb(0xC0CAF5)),
                ("header_text_muted", rgb(0x8A93B8)),
                ("sidebar_bg", rgb(0x1A1B26)),
                ("sidebar_item_hover", rgb(0x24283B)),
                ("sidebar_item_active", rgb(0x283457)),
                ("sidebar_folder_bg", rgb(0x1F2335)),
                ("timeline_bg", rgb(0x1F2335)),
                ("timeline_msg_hover", rgb(0x24283B)),
                ("timeline_mention_bg", rgb(0x1D302A)),
                ("timeline_highlight_bg", rgb(0x3B3420)),
                ("room_info_bg", rgb(0x16161E)),
                ("surface_elevated", rgb(0x24283B)),
                ("surface_subtle", rgb(0x292E42)),
                ("surface_hover", rgb(0x333A56)),
                ("border_subtle", rgb(0x292E42)),
                ("border_strong", rgb(0x3B4261)),
                ("text_primary", rgb(0xC8D3FA)),
                ("text_secondary", rgb(0xAEB7DC)),
                ("text_muted", rgb(0x98A0C0)),
                ("text_on_accent", rgb(0x16161E)),
                ("accent_primary", rgb(0x7AA2F7)),
                ("accent_hover", rgb(0x89B4FA)),
                ("accent_soft", rgb(0x253356)),
                ("badge_unread", rgb(0x3D59A1)),
                ("badge_mention", rgb(0xF7768E)),
                ("tag_to_bg", rgb(0x1C332B)),
                ("tag_to_fg", rgb(0x9ECE6A)),
                ("tag_reply_bg", rgb(0x223154)),
                ("tag_reply_fg", rgb(0x7AA2F7)),
                ("info_box_border", rgb(0x3B4261)),
                ("info_box_bg", rgb(0x1A1E2E)),
                ("info_title_bg", rgb(0x242B42)),
                ("code_bg", rgb(0x16161E)),
                ("code_border", rgb(0x292E42)),
                ("quote_border", rgb(0x565F89)),
                ("quote_bg", rgb(0x1B1F30)),
                ("reaction_bg", rgb(0x24283B)),
                ("reaction_active_bg", rgb(0x283457)),
                ("reaction_active_border", rgb(0x7AA2F7)),
                ("translation_bg", rgb(0x1B2338)),
                ("translation_border", rgb(0x394B70)),
                ("unread_divider", rgb(0xF7768E)),
                ("quick_leave_bg", rgb(0x1A2E28)),
                ("quick_leave_border", rgb(0x3B6E5C)),
                ("edit_banner_bg", rgb(0x332B1D)),
                ("task_overdue", rgb(0xF7768E)),
                ("success", rgb(0x9ECE6A)),
                ("warning", rgb(0xE0AF68)),
                ("danger", rgb(0xF7768E)),
                ("danger_soft", rgb(0x381E27)),
                ("backdrop", rgba(0x0B0C12, 0.66)),
                ("shadow_color", rgba(0x000000, 0.44)),
                ("scrollbar_thumb", rgba(0x565F89, 0.34)),
                ("scrollbar_thumb_hover", rgba(0x7AA2F7, 0.56)),
            ],
        )),
        "catppuccin-mocha" => Some((
            "dark",
            true,
            vec![
                ("header_bg", rgb(0x11111B)),
                ("header_item_hover", rgb(0x1E1E2E)),
                ("header_item_active", rgb(0x313244)),
                ("header_input_bg", rgb(0x181825)),
                ("header_text", rgb(0xCDD6F4)),
                ("header_text_muted", rgb(0x9399B2)),
                ("sidebar_bg", rgb(0x181825)),
                ("sidebar_item_hover", rgb(0x252536)),
                ("sidebar_item_active", rgb(0x2A3550)),
                ("sidebar_folder_bg", rgb(0x1E1E2E)),
                ("timeline_bg", rgb(0x1E1E2E)),
                ("timeline_msg_hover", rgb(0x262637)),
                ("timeline_mention_bg", rgb(0x1F332B)),
                ("timeline_highlight_bg", rgb(0x3B3420)),
                ("room_info_bg", rgb(0x181825)),
                ("surface_elevated", rgb(0x252536)),
                ("surface_subtle", rgb(0x2B2B3D)),
                ("surface_hover", rgb(0x36364C)),
                ("border_subtle", rgb(0x313244)),
                ("border_strong", rgb(0x45475A)),
                ("text_primary", rgb(0xCDD6F4)),
                ("text_secondary", rgb(0xB4BCD8)),
                ("text_muted", rgb(0x979DB8)),
                ("text_on_accent", rgb(0x11111B)),
                ("accent_primary", rgb(0x89B4FA)),
                ("accent_hover", rgb(0xB4BEFE)),
                ("accent_soft", rgb(0x26334D)),
                ("badge_unread", rgb(0x3A6EA5)),
                ("badge_mention", rgb(0xF38BA8)),
                ("tag_to_bg", rgb(0x1F352B)),
                ("tag_to_fg", rgb(0xA6E3A1)),
                ("tag_reply_bg", rgb(0x25324D)),
                ("tag_reply_fg", rgb(0x89B4FA)),
                ("info_box_border", rgb(0x45475A)),
                ("info_box_bg", rgb(0x181825)),
                ("info_title_bg", rgb(0x252538)),
                ("code_bg", rgb(0x11111B)),
                ("code_border", rgb(0x313244)),
                ("quote_border", rgb(0x585B70)),
                ("quote_bg", rgb(0x1A1A28)),
                ("reaction_bg", rgb(0x262637)),
                ("reaction_active_bg", rgb(0x2B3854)),
                ("reaction_active_border", rgb(0x89B4FA)),
                ("translation_bg", rgb(0x1D253B)),
                ("translation_border", rgb(0x3E527A)),
                ("unread_divider", rgb(0xF38BA8)),
                ("quick_leave_bg", rgb(0x1C3028)),
                ("quick_leave_border", rgb(0x427A5E)),
                ("edit_banner_bg", rgb(0x332B1E)),
                ("task_overdue", rgb(0xF38BA8)),
                ("success", rgb(0xA6E3A1)),
                ("warning", rgb(0xF9E2AF)),
                ("danger", rgb(0xF38BA8)),
                ("danger_soft", rgb(0x3B1F29)),
                ("backdrop", rgba(0x09090F, 0.66)),
                ("shadow_color", rgba(0x000000, 0.44)),
                ("scrollbar_thumb", rgba(0x6C7086, 0.34)),
                ("scrollbar_thumb_hover", rgba(0x89B4FA, 0.56)),
            ],
        )),
        "dracula" => Some((
            "dark",
            true,
            vec![
                ("header_bg", rgb(0x191A21)),
                ("header_item_hover", rgb(0x282A36)),
                ("header_item_active", rgb(0x383A59)),
                ("header_input_bg", rgb(0x21222C)),
                ("header_text", rgb(0xF8F8F2)),
                ("header_text_muted", rgb(0x9BA6C9)),
                ("sidebar_bg", rgb(0x21222C)),
                ("sidebar_item_hover", rgb(0x2C2E3C)),
                ("sidebar_item_active", rgb(0x3B3459)),
                ("sidebar_folder_bg", rgb(0x262834)),
                ("timeline_bg", rgb(0x282A36)),
                ("timeline_msg_hover", rgb(0x313442)),
                ("timeline_mention_bg", rgb(0x1F382B)),
                ("timeline_highlight_bg", rgb(0x443D21)),
                ("room_info_bg", rgb(0x21222C)),
                ("surface_elevated", rgb(0x2E303E)),
                ("surface_subtle", rgb(0x343746)),
                ("surface_hover", rgb(0x3E4154)),
                ("border_subtle", rgb(0x3B3E52)),
                ("border_strong", rgb(0x505470)),
                ("text_primary", rgb(0xF8F8F2)),
                ("text_secondary", rgb(0xC6CEE9)),
                ("text_muted", rgb(0xA1ABCE)),
                ("text_on_accent", rgb(0x191A21)),
                ("accent_primary", rgb(0xBD93F9)),
                ("accent_hover", rgb(0xCAA9FA)),
                ("accent_soft", rgb(0x382D54)),
                ("badge_unread", rgb(0x6272A4)),
                ("badge_mention", rgb(0xFF5555)),
                ("tag_to_bg", rgb(0x1E3A2C)),
                ("tag_to_fg", rgb(0x50FA7B)),
                ("tag_reply_bg", rgb(0x352B52)),
                ("tag_reply_fg", rgb(0xCAA9FA)),
                ("info_box_border", rgb(0x4D5170)),
                ("info_box_bg", rgb(0x232530)),
                ("info_title_bg", rgb(0x323449)),
                ("code_bg", rgb(0x191A21)),
                ("code_border", rgb(0x3B3E52)),
                ("quote_border", rgb(0x6272A4)),
                ("quote_bg", rgb(0x242632)),
                ("reaction_bg", rgb(0x313442)),
                ("reaction_active_bg", rgb(0x3D325B)),
                ("reaction_active_border", rgb(0xBD93F9)),
                ("translation_bg", rgb(0x292640)),
                ("translation_border", rgb(0x574880)),
                ("unread_divider", rgb(0xFF5555)),
                ("quick_leave_bg", rgb(0x1D3529)),
                ("quick_leave_border", rgb(0x3A7D56)),
                ("edit_banner_bg", rgb(0x3D3620)),
                ("task_overdue", rgb(0xFF6E6E)),
                ("success", rgb(0x50FA7B)),
                ("warning", rgb(0xF1FA8C)),
                ("danger", rgb(0xFF6E6E)),
                ("danger_soft", rgb(0x422026)),
                ("backdrop", rgba(0x0E0F14, 0.66)),
                ("shadow_color", rgba(0x000000, 0.44)),
                ("scrollbar_thumb", rgba(0x6272A4, 0.36)),
                ("scrollbar_thumb_hover", rgba(0xBD93F9, 0.56)),
            ],
        )),
        "nord" => Some((
            "dark",
            true,
            vec![
                ("header_bg", rgb(0x242933)),
                ("header_item_hover", rgb(0x2E3440)),
                ("header_item_active", rgb(0x3B4252)),
                ("header_input_bg", rgb(0x292E39)),
                ("header_text", rgb(0xECEFF4)),
                ("header_text_muted", rgb(0x9BA6B8)),
                ("sidebar_bg", rgb(0x292E39)),
                ("sidebar_item_hover", rgb(0x343B49)),
                ("sidebar_item_active", rgb(0x35485C)),
                ("sidebar_folder_bg", rgb(0x2E3440)),
                ("timeline_bg", rgb(0x2E3440)),
                ("timeline_msg_hover", rgb(0x353C4A)),
                ("timeline_mention_bg", rgb(0x273A34)),
                ("timeline_highlight_bg", rgb(0x433D2A)),
                ("room_info_bg", rgb(0x252A34)),
                ("surface_elevated", rgb(0x343B49)),
                ("surface_subtle", rgb(0x3B4252)),
                ("surface_hover", rgb(0x434C5E)),
                ("border_subtle", rgb(0x3B4252)),
                ("border_strong", rgb(0x4C566A)),
                ("text_primary", rgb(0xECEFF4)),
                ("text_secondary", rgb(0xCBD3E0)),
                ("text_muted", rgb(0xAEBACD)),
                ("text_on_accent", rgb(0x1D222B)),
                ("accent_primary", rgb(0x88C0D0)),
                ("accent_hover", rgb(0x8FBCBB)),
                ("accent_soft", rgb(0x2E4350)),
                ("badge_unread", rgb(0x5E81AC)),
                ("badge_mention", rgb(0xB54F59)),
                ("tag_to_bg", rgb(0x293D34)),
                ("tag_to_fg", rgb(0xA3BE8C)),
                ("tag_reply_bg", rgb(0x2D4050)),
                ("tag_reply_fg", rgb(0x88C0D0)),
                ("info_box_border", rgb(0x4C566A)),
                ("info_box_bg", rgb(0x292E39)),
                ("info_title_bg", rgb(0x363E4D)),
                ("code_bg", rgb(0x242933)),
                ("code_border", rgb(0x3B4252)),
                ("quote_border", rgb(0x5E81AC)),
                ("quote_bg", rgb(0x2B303B)),
                ("reaction_bg", rgb(0x363D4C)),
                ("reaction_active_bg", rgb(0x324859)),
                ("reaction_active_border", rgb(0x88C0D0)),
                ("translation_bg", rgb(0x293746)),
                ("translation_border", rgb(0x4C6B8A)),
                ("unread_divider", rgb(0xBF616A)),
                ("quick_leave_bg", rgb(0x283A33)),
                ("quick_leave_border", rgb(0x587A5C)),
                ("edit_banner_bg", rgb(0x3F3928)),
                ("task_overdue", rgb(0xE88890)),
                ("success", rgb(0xA3BE8C)),
                ("warning", rgb(0xEBCB8B)),
                ("danger", rgb(0xE88890)),
                ("danger_soft", rgb(0x3F272B)),
                ("backdrop", rgba(0x171A21, 0.66)),
                ("shadow_color", rgba(0x000000, 0.40)),
                ("scrollbar_thumb", rgba(0x4C566A, 0.45)),
                ("scrollbar_thumb_hover", rgba(0x88C0D0, 0.56)),
            ],
        )),
        "gruvbox-dark" => Some((
            "dark",
            true,
            vec![
                ("header_bg", rgb(0x1D2021)),
                ("header_item_hover", rgb(0x2C2A28)),
                ("header_item_active", rgb(0x3C3836)),
                ("header_input_bg", rgb(0x242424)),
                ("header_text", rgb(0xEBDBB2)),
                ("header_text_muted", rgb(0xA89984)),
                ("sidebar_bg", rgb(0x242424)),
                ("sidebar_item_hover", rgb(0x32302F)),
                ("sidebar_item_active", rgb(0x463925)),
                ("sidebar_folder_bg", rgb(0x2B2928)),
                ("timeline_bg", rgb(0x282828)),
                ("timeline_msg_hover", rgb(0x32302F)),
                ("timeline_mention_bg", rgb(0x2A3525)),
                ("timeline_highlight_bg", rgb(0x4A3E1D)),
                ("room_info_bg", rgb(0x1D2021)),
                ("surface_elevated", rgb(0x32302F)),
                ("surface_subtle", rgb(0x3C3836)),
                ("surface_hover", rgb(0x494340)),
                ("border_subtle", rgb(0x3C3836)),
                ("border_strong", rgb(0x504945)),
                ("text_primary", rgb(0xEBDBB2)),
                ("text_secondary", rgb(0xD1C3A8)),
                ("text_muted", rgb(0xB8A99A)),
                ("text_on_accent", rgb(0x1D2021)),
                ("accent_primary", rgb(0xFABD2F)),
                ("accent_hover", rgb(0xFAC748)),
                ("accent_soft", rgb(0x45381F)),
                ("badge_unread", rgb(0x3B767A)),
                ("badge_mention", rgb(0xCC241D)),
                ("tag_to_bg", rgb(0x2A3723)),
                ("tag_to_fg", rgb(0xB8BB26)),
                ("tag_reply_bg", rgb(0x2A3838)),
                ("tag_reply_fg", rgb(0x8EC0A8)),
                ("info_box_border", rgb(0x504945)),
                ("info_box_bg", rgb(0x232221)),
                ("info_title_bg", rgb(0x35312E)),
                ("code_bg", rgb(0x1D2021)),
                ("code_border", rgb(0x3C3836)),
                ("quote_border", rgb(0x7C6F64)),
                ("quote_bg", rgb(0x252423)),
                ("reaction_bg", rgb(0x343230)),
                ("reaction_active_bg", rgb(0x473A21)),
                ("reaction_active_border", rgb(0xFABD2F)),
                ("translation_bg", rgb(0x263232)),
                ("translation_border", rgb(0x4E6E66)),
                ("unread_divider", rgb(0xFB4934)),
                ("quick_leave_bg", rgb(0x283422)),
                ("quick_leave_border", rgb(0x687A3A)),
                ("edit_banner_bg", rgb(0x3E331C)),
                ("task_overdue", rgb(0xFF6B57)),
                ("success", rgb(0xB8BB26)),
                ("warning", rgb(0xFABD2F)),
                ("danger", rgb(0xFF6B57)),
                ("danger_soft", rgb(0x42211E)),
                ("backdrop", rgba(0x121415, 0.66)),
                ("shadow_color", rgba(0x000000, 0.44)),
                ("scrollbar_thumb", rgba(0x665C54, 0.45)),
                ("scrollbar_thumb_hover", rgba(0xFABD2F, 0.56)),
            ],
        )),
        "github-light" => Some((
            "light",
            false,
            vec![
                ("header_bg", rgb(0x24292F)),
                ("header_item_hover", rgb(0x32383F)),
                ("header_item_active", rgb(0x424A53)),
                ("header_input_bg", rgb(0x32383F)),
                ("header_text", rgb(0xFFFFFF)),
                ("header_text_muted", rgb(0xAFB8C1)),
                ("sidebar_bg", rgb(0xF6F8FA)),
                ("sidebar_item_hover", rgb(0xEAEEF2)),
                ("sidebar_item_active", rgb(0xDDF4FF)),
                ("sidebar_folder_bg", rgb(0xEFF2F5)),
                ("timeline_bg", rgb(0xFFFFFF)),
                ("timeline_msg_hover", rgb(0xF6F8FA)),
                ("timeline_mention_bg", rgb(0xDAFBE1)),
                ("timeline_highlight_bg", rgb(0xFFF8C5)),
                ("room_info_bg", rgb(0xF6F8FA)),
                ("surface_elevated", rgb(0xFFFFFF)),
                ("surface_subtle", rgb(0xF3F5F7)),
                ("surface_hover", rgb(0xEAEEF2)),
                ("border_subtle", rgb(0xD0D7DE)),
                ("border_strong", rgb(0xAFB8C1)),
                ("text_primary", rgb(0x1F2328)),
                ("text_secondary", rgb(0x4B535C)),
                ("text_muted", rgb(0x5E6771)),
                ("text_on_accent", rgb(0xFFFFFF)),
                ("accent_primary", rgb(0x0969DA)),
                ("accent_hover", rgb(0x0550AE)),
                ("accent_soft", rgb(0xDDF4FF)),
                ("badge_unread", rgb(0x0969DA)),
                ("badge_mention", rgb(0xCF222E)),
                ("tag_to_bg", rgb(0xDAFBE1)),
                ("tag_to_fg", rgb(0x116329)),
                ("tag_reply_bg", rgb(0xDDF4FF)),
                ("tag_reply_fg", rgb(0x0550AE)),
                ("info_box_border", rgb(0xB6D7F6)),
                ("info_box_bg", rgb(0xF8FBFF)),
                ("info_title_bg", rgb(0xE6F2FE)),
                ("code_bg", rgb(0xF6F8FA)),
                ("code_border", rgb(0xD0D7DE)),
                ("quote_border", rgb(0x8C959F)),
                ("quote_bg", rgb(0xF6F8FA)),
                ("reaction_bg", rgb(0xF3F5F7)),
                ("reaction_active_bg", rgb(0xDDF4FF)),
                ("reaction_active_border", rgb(0x0969DA)),
                ("translation_bg", rgb(0xF0F7FF)),
                ("translation_border", rgb(0xB6D7F6)),
                ("unread_divider", rgb(0xCF222E)),
                ("quick_leave_bg", rgb(0xDAFBE1)),
                ("quick_leave_border", rgb(0x82C99B)),
                ("edit_banner_bg", rgb(0xFFF8C5)),
                ("task_overdue", rgb(0xCF222E)),
                ("success", rgb(0x1A7F37)),
                ("warning", rgb(0x9A6700)),
                ("danger", rgb(0xCF222E)),
                ("danger_soft", rgb(0xFFEBE9)),
                ("backdrop", rgba(0x1F2328, 0.44)),
                ("shadow_color", rgba(0x1F2328, 0.14)),
                ("scrollbar_thumb", rgba(0x6E7781, 0.30)),
                ("scrollbar_thumb_hover", rgba(0x57606A, 0.55)),
            ],
        )),
        "catppuccin-latte" => Some((
            "light",
            false,
            vec![
                ("header_bg", rgb(0x303446)),
                ("header_item_hover", rgb(0x414559)),
                ("header_item_active", rgb(0x51576D)),
                ("header_input_bg", rgb(0x414559)),
                ("header_text", rgb(0xFFFFFF)),
                ("header_text_muted", rgb(0xB5BFE2)),
                ("sidebar_bg", rgb(0xE6E9EF)),
                ("sidebar_item_hover", rgb(0xDCE0E8)),
                ("sidebar_item_active", rgb(0xD2DDF7)),
                ("sidebar_folder_bg", rgb(0xDFE3EB)),
                ("timeline_bg", rgb(0xEFF1F5)),
                ("timeline_msg_hover", rgb(0xE6E9EF)),
                ("timeline_mention_bg", rgb(0xDCF0DF)),
                ("timeline_highlight_bg", rgb(0xF9ECCB)),
                ("room_info_bg", rgb(0xDCE0E8)),
                ("surface_elevated", rgb(0xFFFFFF)),
                ("surface_subtle", rgb(0xE6E9EF)),
                ("surface_hover", rgb(0xD8DCE6)),
                ("border_subtle", rgb(0xCCD0DA)),
                ("border_strong", rgb(0xBCC0CC)),
                ("text_primary", rgb(0x2D3045)),
                ("text_secondary", rgb(0x42455B)),
                ("text_muted", rgb(0x53566B)),
                ("text_on_accent", rgb(0xFFFFFF)),
                ("accent_primary", rgb(0x1A5CE0)),
                ("accent_hover", rgb(0x1349B8)),
                ("accent_soft", rgb(0xD7E4FD)),
                ("badge_unread", rgb(0x1A5CE0)),
                ("badge_mention", rgb(0xBE0E34)),
                ("tag_to_bg", rgb(0xD8F0DC)),
                ("tag_to_fg", rgb(0x266B1A)),
                ("tag_reply_bg", rgb(0xD8E5FC)),
                ("tag_reply_fg", rgb(0x1653CC)),
                ("info_box_border", rgb(0xB4C5E8)),
                ("info_box_bg", rgb(0xF4F6FA)),
                ("info_title_bg", rgb(0xE2E8F5)),
                ("code_bg", rgb(0xE6E9EF)),
                ("code_border", rgb(0xCCD0DA)),
                ("quote_border", rgb(0x8C8FA1)),
                ("quote_bg", rgb(0xE9ECF2)),
                ("reaction_bg", rgb(0xE6E9EF)),
                ("reaction_active_bg", rgb(0xD7E4FD)),
                ("reaction_active_border", rgb(0x1A5CE0)),
                ("translation_bg", rgb(0xE8EFFC)),
                ("translation_border", rgb(0xB0C6F2)),
                ("unread_divider", rgb(0xBE0E34)),
                ("quick_leave_bg", rgb(0xDCEFE0)),
                ("quick_leave_border", rgb(0x88C494)),
                ("edit_banner_bg", rgb(0xFBF0D3)),
                ("task_overdue", rgb(0xBE0E34)),
                ("success", rgb(0x266B1A)),
                ("warning", rgb(0x965700)),
                ("danger", rgb(0xBE0E34)),
                ("danger_soft", rgb(0xFADCE3)),
                ("backdrop", rgba(0x303446, 0.44)),
                ("shadow_color", rgba(0x303446, 0.14)),
                ("scrollbar_thumb", rgba(0x7C7F93, 0.34)),
                ("scrollbar_thumb_hover", rgba(0x5C5F77, 0.55)),
            ],
        )),
        "solarized-light" => Some((
            "light",
            false,
            vec![
                ("header_bg", rgb(0x073642)),
                ("header_item_hover", rgb(0x0D4655)),
                ("header_item_active", rgb(0x145668)),
                ("header_input_bg", rgb(0x0D4655)),
                ("header_text", rgb(0xFDF6E3)),
                ("header_text_muted", rgb(0xB0C0C0)),
                ("sidebar_bg", rgb(0xEEE8D5)),
                ("sidebar_item_hover", rgb(0xE5DEC9)),
                ("sidebar_item_active", rgb(0xD7E6EE)),
                ("sidebar_folder_bg", rgb(0xE8E1CC)),
                ("timeline_bg", rgb(0xFDF6E3)),
                ("timeline_msg_hover", rgb(0xF5EEDB)),
                ("timeline_mention_bg", rgb(0xE5F0DB)),
                ("timeline_highlight_bg", rgb(0xF7E8B6)),
                ("room_info_bg", rgb(0xEEE8D5)),
                ("surface_elevated", rgb(0xFFFDF5)),
                ("surface_subtle", rgb(0xF3ECD9)),
                ("surface_hover", rgb(0xE6DFCB)),
                ("border_subtle", rgb(0xD8D0BA)),
                ("border_strong", rgb(0xBEB59E)),
                ("text_primary", rgb(0x073642)),
                ("text_secondary", rgb(0x384E55)),
                ("text_muted", rgb(0x4C6168)),
                ("text_on_accent", rgb(0xFFFFFF)),
                ("accent_primary", rgb(0x146EAA)),
                ("accent_hover", rgb(0x0F5B8E)),
                ("accent_soft", rgb(0xDCEBF2)),
                ("badge_unread", rgb(0x146EAA)),
                ("badge_mention", rgb(0xDC322F)),
                ("tag_to_bg", rgb(0xE4EED4)),
                ("tag_to_fg", rgb(0x4B6300)),
                ("tag_reply_bg", rgb(0xDCEAF2)),
                ("tag_reply_fg", rgb(0x165E94)),
                ("info_box_border", rgb(0xB8C8CC)),
                ("info_box_bg", rgb(0xF8F1DE)),
                ("info_title_bg", rgb(0xEAE3CE)),
                ("code_bg", rgb(0xEEE8D5)),
                ("code_border", rgb(0xD8D0BA)),
                ("quote_border", rgb(0x93A1A1)),
                ("quote_bg", rgb(0xF5EEDB)),
                ("reaction_bg", rgb(0xEFE8D5)),
                ("reaction_active_bg", rgb(0xDCEBF2)),
                ("reaction_active_border", rgb(0x146EAA)),
                ("translation_bg", rgb(0xE9F0EE)),
                ("translation_border", rgb(0xB0C9CF)),
                ("unread_divider", rgb(0xDC322F)),
                ("quick_leave_bg", rgb(0xE5EED7)),
                ("quick_leave_border", rgb(0x9EB576)),
                ("edit_banner_bg", rgb(0xF7EBCA)),
                ("task_overdue", rgb(0xB8221F)),
                ("success", rgb(0x4B6300)),
                ("warning", rgb(0x8B5E00)),
                ("danger", rgb(0xB8221F)),
                ("danger_soft", rgb(0xF9E1DC)),
                ("backdrop", rgba(0x073642, 0.44)),
                ("shadow_color", rgba(0x073642, 0.14)),
                ("scrollbar_thumb", rgba(0x839496, 0.34)),
                ("scrollbar_thumb_hover", rgba(0x586E75, 0.55)),
            ],
        )),
        _ => None,
    }
}

/// Complete default token table for official Chatwork Light / Dark (used by template export & tests).
fn base_palette_tokens(is_dark: bool) -> Vec<(&'static str, [f32; 4])> {
    if is_dark {
        vec![
            ("header_bg", rgb(0x12161B)),
            ("header_item_hover", rgb(0x1E252D)),
            ("header_item_active", rgb(0x28323E)),
            ("header_input_bg", rgb(0x1B2129)),
            ("header_text", rgb(0xE6EDF3)),
            ("header_text_muted", rgb(0xA3B0BE)),
            ("sidebar_bg", rgb(0x1B1F24)),
            ("sidebar_item_hover", rgb(0x262C34)),
            ("sidebar_item_active", rgb(0x1F354D)),
            ("sidebar_folder_bg", rgb(0x21262D)),
            ("timeline_bg", rgb(0x161A1E)),
            ("timeline_msg_hover", rgb(0x1E242B)),
            ("timeline_mention_bg", rgb(0x1B2E22)),
            ("timeline_highlight_bg", rgb(0x3B3216)),
            ("room_info_bg", rgb(0x0D1723)),
            ("surface_elevated", rgb(0x21262D)),
            ("surface_subtle", rgb(0x22272E)),
            ("surface_hover", rgb(0x2C333D)),
            ("border_subtle", rgb(0x2D333B)),
            ("border_strong", rgb(0x404954)),
            ("text_primary", rgb(0xE6EDF3)),
            ("text_secondary", rgb(0xAAB6C4)),
            ("text_muted", rgb(0x8F9CA9)),
            ("text_on_accent", rgb(0xFFFFFF)),
            ("accent_primary", rgb(0x2374C2)),
            ("accent_hover", rgb(0x1D63A8)),
            ("accent_soft", rgb(0x193146)),
            ("badge_unread", rgb(0x216AD6)),
            ("badge_mention", rgb(0xD63638)),
            ("tag_to_bg", rgb(0x1B3B28)),
            ("tag_to_fg", rgb(0x63D971)),
            ("tag_reply_bg", rgb(0x1A3147)),
            ("tag_reply_fg", rgb(0x6CB6FF)),
            ("info_box_border", rgb(0x3B4A5E)),
            ("info_box_bg", rgb(0x1A2029)),
            ("info_title_bg", rgb(0x222E3D)),
            ("code_bg", rgb(0x0D1117)),
            ("code_border", rgb(0x30363D)),
            ("quote_border", rgb(0x4C627D)),
            ("quote_bg", rgb(0x1C222B)),
            ("reaction_bg", rgb(0x252B33)),
            ("reaction_active_bg", rgb(0x1C3752)),
            ("reaction_active_border", rgb(0x6CB6FF)),
            ("translation_bg", rgb(0x172230)),
            ("translation_border", rgb(0x2D4D70)),
            ("unread_divider", rgb(0xFF7B72)),
            ("quick_leave_bg", rgb(0x172B1F)),
            ("quick_leave_border", rgb(0x2E5C40)),
            ("edit_banner_bg", rgb(0x2F2715)),
            ("task_overdue", rgb(0xFF7B72)),
            ("success", rgb(0x4AC26B)),
            ("warning", rgb(0xE3B341)),
            ("danger", rgb(0xFF7B72)),
            ("danger_soft", rgb(0x3B1B1D)),
            ("backdrop", rgba(0x000000, 0.62)),
            ("shadow_color", rgba(0x000000, 0.42)),
            ("scrollbar_thumb", rgba(0x8B949E, 0.28)),
            ("scrollbar_thumb_hover", rgba(0x8B949E, 0.52)),
        ]
    } else {
        vec![
            ("header_bg", rgb(0x13202F)),
            ("header_item_hover", rgb(0x1E3248)),
            ("header_item_active", rgb(0x284360)),
            ("header_input_bg", rgb(0x1F3247)),
            ("header_text", rgb(0xFFFFFF)),
            ("header_text_muted", rgb(0xB4C5D8)),
            ("sidebar_bg", rgb(0xF5F5F4)),
            ("sidebar_item_hover", rgb(0xE8ECEF)),
            ("sidebar_item_active", rgb(0xDCE8F6)),
            ("sidebar_folder_bg", rgb(0xECEEEA)),
            ("timeline_bg", rgb(0xFFFFFF)),
            ("timeline_msg_hover", rgb(0xF7F9FB)),
            ("timeline_mention_bg", rgb(0xEDF7ED)),
            ("timeline_highlight_bg", rgb(0xFFF6CC)),
            ("room_info_bg", rgb(0xEBEFF4)),
            ("surface_elevated", rgb(0xFFFFFF)),
            ("surface_subtle", rgb(0xF1F3F5)),
            ("surface_hover", rgb(0xE6E9ED)),
            ("border_subtle", rgb(0xDCDFE4)),
            ("border_strong", rgb(0xC2C8D0)),
            ("text_primary", rgb(0x1F2328)),
            ("text_secondary", rgb(0x4D5560)),
            ("text_muted", rgb(0x5C6570)),
            ("text_on_accent", rgb(0xFFFFFF)),
            ("accent_primary", rgb(0x006699)),
            ("accent_hover", rgb(0x00527A)),
            ("accent_soft", rgb(0xE6F2F8)),
            ("badge_unread", rgb(0x1B66BD)),
            ("badge_mention", rgb(0xCF2B2B)),
            ("tag_to_bg", rgb(0xDFF3E5)),
            ("tag_to_fg", rgb(0x145C2D)),
            ("tag_reply_bg", rgb(0xE5F0FA)),
            ("tag_reply_fg", rgb(0x005A87)),
            ("info_box_border", rgb(0xB9C7D9)),
            ("info_box_bg", rgb(0xFAFBFD)),
            ("info_title_bg", rgb(0xE8EEF7)),
            ("code_bg", rgb(0xF4F6F8)),
            ("code_border", rgb(0xD8DEE4)),
            ("quote_border", rgb(0x94A9C4)),
            ("quote_bg", rgb(0xF7F9FC)),
            ("reaction_bg", rgb(0xF0F2F5)),
            ("reaction_active_bg", rgb(0xDCEEFF)),
            ("reaction_active_border", rgb(0x2174D0)),
            ("translation_bg", rgb(0xF2F7FF)),
            ("translation_border", rgb(0xBDD6F7)),
            ("unread_divider", rgb(0xCF2B2B)),
            ("quick_leave_bg", rgb(0xEEF7F0)),
            ("quick_leave_border", rgb(0xA4D4B4)),
            ("edit_banner_bg", rgb(0xFFF8E6)),
            ("task_overdue", rgb(0xC62828)),
            ("success", rgb(0x166F31)),
            ("warning", rgb(0x9A5B00)),
            ("danger", rgb(0xC62828)),
            ("danger_soft", rgb(0xFDECEC)),
            ("backdrop", rgba(0x000000, 0.45)),
            ("shadow_color", rgba(0x000000, 0.14)),
            ("scrollbar_thumb", rgba(0x666666, 0.30)),
            ("scrollbar_thumb_hover", rgba(0x666666, 0.55)),
        ]
    }
}

/// Parse `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA` (optional `#`, whitespace-tolerant,
/// case-insensitive) into normalized `[r, g, b, a]` floats in `0.0..=1.0`.
pub fn parse_hex_color(raw: &str) -> Result<[f32; 4], String> {
    let trimmed = raw.trim();
    let hex_str = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if !hex_str.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("Invalid hex color '{raw}'"));
    }

    let (r, g, b, a) = match hex_str.len() {
        3 => {
            let r = u8::from_str_radix(&hex_str[0..1], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            let g = u8::from_str_radix(&hex_str[1..2], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            let b = u8::from_str_radix(&hex_str[2..3], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            (r * 17, g * 17, b * 17, 255)
        }
        4 => {
            let r = u8::from_str_radix(&hex_str[0..1], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            let g = u8::from_str_radix(&hex_str[1..2], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            let b = u8::from_str_radix(&hex_str[2..3], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            let a = u8::from_str_radix(&hex_str[3..4], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            (r * 17, g * 17, b * 17, a * 17)
        }
        6 => {
            let r = u8::from_str_radix(&hex_str[0..2], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            let g = u8::from_str_radix(&hex_str[2..4], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            let b = u8::from_str_radix(&hex_str[4..6], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            (r, g, b, 255)
        }
        8 => {
            let r = u8::from_str_radix(&hex_str[0..2], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            let g = u8::from_str_radix(&hex_str[2..4], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            let b = u8::from_str_radix(&hex_str[4..6], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            let a = u8::from_str_radix(&hex_str[6..8], 16).map_err(|_| format!("Invalid hex '{raw}'"))?;
            (r, g, b, a)
        }
        _ => {
            return Err(format!(
                "Invalid hex color '{raw}' (expected #RGB, #RGBA, #RRGGBB, or #RRGGBBAA)"
            ));
        }
    };

    Ok([
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        a as f32 / 255.0,
    ])
}

/// Format normalized `[r, g, b, a]` floats into `#RRGGBB` (when `a >= 0.996`) or `#RRGGBBAA`.
pub fn format_hex_color(rgba_val: [f32; 4]) -> String {
    let to_u8 = |v: f32| -> u8 {
        if !v.is_finite() {
            0
        } else {
            (v.clamp(0.0, 1.0) * 255.0).round() as u8
        }
    };
    let r = to_u8(rgba_val[0]);
    let g = to_u8(rgba_val[1]);
    let b = to_u8(rgba_val[2]);
    if rgba_val[3].is_finite() && rgba_val[3] >= 0.996 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        let a = to_u8(rgba_val[3]);
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

/// Sanitize a theme identifier into a safe filename slug:
/// lowercase ASCII `[a-z0-9_-]`, spaces & dots become `-`, repeated `-` collapsed,
/// leading/trailing `-`/`_` trimmed, capped at 48 chars; strictly forbids `..`, `/`, `\`.
pub fn sanitize_theme_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_THEME_SLUG_LEN));
    let mut last_dash = false;

    for ch in raw.chars() {
        let mapped = if ch.is_ascii_alphanumeric() {
            Some(ch.to_ascii_lowercase())
        } else if ch == '_' {
            Some('_')
        } else if ch.is_ascii_whitespace() || ch == '-' || ch == '.' {
            Some('-')
        } else {
            // Strictly drop '/', '\\', and non-ASCII/special characters
            None
        };

        let Some(c) = mapped else {
            continue;
        };

        if c == '-' {
            if out.is_empty() || last_dash {
                continue;
            }
            last_dash = true;
            out.push('-');
        } else {
            last_dash = false;
            out.push(c);
        }
    }

    let trimmed = out.trim_matches(|c| c == '-' || c == '_');
    let capped = if trimmed.len() > MAX_THEME_SLUG_LEN {
        &trimmed[..MAX_THEME_SLUG_LEN]
    } else {
        trimmed
    };
    capped.trim_matches(|c| c == '-' || c == '_').to_string()
}

/// Default directory for user-installed external theme plugins: `%APPDATA%\Chatwork\themes`.
pub fn themes_dir() -> PathBuf {
    themes_dir_in(&crate::config::AppConfig::data_dir())
}

/// Theme plugin directory inside a given application data directory.
pub fn themes_dir_in(data_dir: &Path) -> PathBuf {
    data_dir.join("themes")
}

fn resolve_base_theme(base: &str) -> Result<(String, bool, ThemePreviewSwatches), String> {
    let norm = base.trim().to_ascii_lowercase();
    if norm.is_empty() || norm == "dark" {
        return Ok(("dark".to_string(), true, DARK_PREVIEW));
    }
    if norm == "light" {
        return Ok(("light".to_string(), false, LIGHT_PREVIEW));
    }
    if let Some(spec) = builtin_theme_by_id(&norm) {
        return Ok((spec.id.to_string(), spec.is_dark, spec.preview.clone()));
    }
    Err(format!(
        "Unsupported base theme '{}' (expected 'light', 'dark', or a built-in theme ID)",
        base.trim()
    ))
}

/// Parse and validate a JSON v1 external theme plugin string into a `LoadedThemePlugin`.
pub fn parse_theme_plugin_json(
    raw: &str,
    fallback_slug: Option<&str>,
    file_path: PathBuf,
) -> Result<LoadedThemePlugin, String> {
    if raw.len() > MAX_THEME_PLUGIN_BYTES {
        return Err(format!(
            "Theme plugin exceeds maximum size of {} KiB ({} bytes)",
            MAX_THEME_PLUGIN_BYTES / 1024,
            raw.len()
        ));
    }

    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let manifest: ThemePluginManifest =
        serde_json::from_str(stripped).map_err(|err| format!("Invalid theme JSON: {err}"))?;

    if manifest.schema_version == 0 || manifest.schema_version > THEME_PLUGIN_SCHEMA_VERSION {
        return Err(format!(
            "Unsupported theme schema_version {} (max supported: {})",
            manifest.schema_version, THEME_PLUGIN_SCHEMA_VERSION
        ));
    }

    let name = manifest.name.trim().to_string();
    if name.is_empty() {
        return Err("Theme plugin 'name' must not be empty".to_string());
    }
    if name.chars().count() > MAX_THEME_NAME_CHARS {
        return Err(format!(
            "Theme plugin 'name' exceeds {} characters",
            MAX_THEME_NAME_CHARS
        ));
    }

    let id_candidate = manifest
        .id
        .trim()
        .strip_prefix(PLUGIN_ID_PREFIX)
        .unwrap_or(manifest.id.trim());
    let slug = {
        let from_id = sanitize_theme_slug(id_candidate);
        if !from_id.is_empty() {
            from_id
        } else if let Some(from_fallback) = fallback_slug
            .map(sanitize_theme_slug)
            .filter(|s| !s.is_empty())
        {
            from_fallback
        } else {
            sanitize_theme_slug(&name)
        }
    };
    if slug.is_empty() {
        return Err("Could not derive a valid theme slug from id, filename, or name".to_string());
    }

    let (base, is_dark, mut preview) = resolve_base_theme(&manifest.base)?;

    let mut colors = HashMap::with_capacity(manifest.colors.len());
    for (token_key, hex_val) in &manifest.colors {
        let key = token_key.trim();
        if key.is_empty() {
            continue;
        }
        let parsed = parse_hex_color(hex_val)
            .map_err(|err| format!("Invalid color for token '{key}': {err}"))?;
        colors.insert(key.to_string(), parsed);
    }

    if let Some(&c) = colors.get("header_bg") {
        preview.header_bg = c;
    }
    if let Some(&c) = colors.get("sidebar_bg") {
        preview.sidebar_bg = c;
    }
    if let Some(&c) = colors.get("timeline_bg") {
        preview.timeline_bg = c;
    }
    if let Some(&c) = colors.get("accent_primary") {
        preview.accent_primary = c;
    }
    if let Some(&c) = colors.get("text_primary") {
        preview.text_primary = c;
    }

    Ok(LoadedThemePlugin {
        id: format!("{PLUGIN_ID_PREFIX}{slug}"),
        slug,
        name,
        author: manifest.author.trim().to_string(),
        version: manifest.version.trim().to_string(),
        description: manifest.description.trim().to_string(),
        base,
        is_dark,
        colors,
        preview,
        file_path,
    })
}

/// Load all valid external theme plugins from `%APPDATA%\Chatwork\themes\`.
pub fn load_custom_theme_plugins() -> (Vec<LoadedThemePlugin>, Vec<String>) {
    load_custom_theme_plugins_in_dir(&themes_dir())
}

/// Load all valid external theme plugins (`*.json`) from `dir`.
/// Returns `(loaded_plugins, non_fatal_error_messages)`.
pub fn load_custom_theme_plugins_in_dir(dir: &Path) -> (Vec<LoadedThemePlugin>, Vec<String>) {
    if !dir.exists() {
        return (Vec::new(), Vec::new());
    }

    let entries = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(err) => {
            return (
                Vec::new(),
                vec![format!("Failed to read themes directory {}: {err}", dir.display())],
            );
        }
    };

    let mut json_paths: Vec<PathBuf> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    for entry_res in entries {
        match entry_res {
            Ok(entry) => {
                let path = entry.path();
                if path.is_dir() {
                    continue;
                }
                let is_json = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("json"))
                    .unwrap_or(false);
                if is_json {
                    json_paths.push(path);
                }
            }
            Err(err) => errors.push(format!("Failed to read directory entry: {err}")),
        }
    }

    json_paths.sort();

    let mut loaded: Vec<LoadedThemePlugin> = Vec::new();
    let mut seen_slugs: HashSet<String> = HashSet::new();

    for path in json_paths {
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("theme.json")
            .to_string();

        match std::fs::metadata(&path) {
            Ok(meta) if meta.len() as usize > MAX_THEME_PLUGIN_BYTES => {
                errors.push(format!(
                    "{filename}: exceeds max size of {} KiB",
                    MAX_THEME_PLUGIN_BYTES / 1024
                ));
                continue;
            }
            Ok(_) => {}
            Err(err) => {
                errors.push(format!("{filename}: failed to read metadata: {err}"));
                continue;
            }
        }

        let raw = match std::fs::read_to_string(&path) {
            Ok(content) => content,
            Err(err) => {
                errors.push(format!("{filename}: failed to read file: {err}"));
                continue;
            }
        };

        let stem = path.file_stem().and_then(|s| s.to_str());
        match parse_theme_plugin_json(&raw, stem, path.clone()) {
            Ok(plugin) => {
                if seen_slugs.insert(plugin.slug.clone()) {
                    loaded.push(plugin);
                } else {
                    errors.push(format!(
                        "{filename}: duplicate theme slug '{}' skipped",
                        plugin.slug
                    ));
                }
            }
            Err(err) => errors.push(format!("{filename}: {err}")),
        }
    }

    loaded.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.slug.cmp(&b.slug))
    });

    (loaded, errors)
}

/// Validate and atomically import a theme plugin JSON into `%APPDATA%\Chatwork\themes\<slug>.json`.
pub fn import_theme_plugin_json(
    raw: &str,
    source_filename: Option<&str>,
) -> Result<LoadedThemePlugin, String> {
    import_theme_plugin_json_in_dir(&themes_dir(), raw, source_filename)
}

/// Validate and atomically import a theme plugin JSON into `dir/<slug>.json`.
pub fn import_theme_plugin_json_in_dir(
    dir: &Path,
    raw: &str,
    source_filename: Option<&str>,
) -> Result<LoadedThemePlugin, String> {
    let fallback_slug = source_filename.and_then(|name| {
        Path::new(name)
            .file_stem()
            .and_then(|s| s.to_str())
    });

    let mut plugin = parse_theme_plugin_json(raw, fallback_slug, PathBuf::new())?;
    let target_path = dir.join(format!("{}.json", plugin.slug));

    std::fs::create_dir_all(dir)
        .map_err(|err| format!("Failed to create themes directory {}: {err}", dir.display()))?;

    let mut formatted_colors = BTreeMap::new();
    for (k, v) in &plugin.colors {
        formatted_colors.insert(k.clone(), format_hex_color(*v));
    }
    let normalized_manifest = ThemePluginManifest {
        schema_version: THEME_PLUGIN_SCHEMA_VERSION,
        id: plugin.slug.clone(),
        name: plugin.name.clone(),
        author: plugin.author.clone(),
        version: plugin.version.clone(),
        description: plugin.description.clone(),
        base: plugin.base.clone(),
        colors: formatted_colors,
    };
    let pretty = serde_json::to_string_pretty(&normalized_manifest)
        .map_err(|err| format!("Failed to serialize theme plugin: {err}"))?;

    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!("{}.{}.{seq}.tmp", plugin.slug, std::process::id()));
    std::fs::write(&tmp_path, pretty.as_bytes())
        .map_err(|err| format!("Failed to write temporary theme file: {err}"))?;
    if let Err(err) = std::fs::rename(&tmp_path, &target_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Failed to install theme plugin: {err}"));
    }

    plugin.file_path = target_path;
    Ok(plugin)
}

/// Delete a user-installed custom theme plugin from `%APPDATA%\Chatwork\themes\`.
pub fn delete_custom_theme_plugin(id_or_slug: &str) -> Result<(), String> {
    delete_custom_theme_plugin_in_dir(&themes_dir(), id_or_slug)
}

/// Delete a user-installed custom theme plugin (`<slug>.json`) from `dir`.
pub fn delete_custom_theme_plugin_in_dir(dir: &Path, id_or_slug: &str) -> Result<(), String> {
    let trimmed = id_or_slug.trim();
    let raw_slug = trimmed.strip_prefix(PLUGIN_ID_PREFIX).unwrap_or(trimmed);
    if raw_slug.is_empty()
        || raw_slug.contains('/')
        || raw_slug.contains('\\')
        || raw_slug.contains("..")
        || sanitize_theme_slug(raw_slug) != raw_slug
    {
        return Err(format!("Invalid theme plugin slug '{id_or_slug}'"));
    }

    let target = dir.join(format!("{raw_slug}.json"));
    if !target.exists() {
        return Err(format!("Theme plugin '{raw_slug}' not found"));
    }
    std::fs::remove_file(&target)
        .map_err(|err| format!("Failed to delete theme plugin '{raw_slug}': {err}"))
}

/// Export a complete, ready-to-edit `ThemePluginManifest` JSON v1 template containing
/// all palette color tokens overlaid with `colors`.
pub fn export_theme_plugin_json(
    id: &str,
    name: &str,
    is_dark: bool,
    colors: BTreeMap<String, String>,
) -> String {
    let mut full_colors = BTreeMap::new();
    for (token, rgba_val) in base_palette_tokens(is_dark) {
        full_colors.insert(token.to_string(), format_hex_color(rgba_val));
    }
    if let Some((_, _, overrides)) = builtin_theme_overrides(id) {
        for (token, rgba_val) in overrides {
            full_colors.insert(token.to_string(), format_hex_color(rgba_val));
        }
    }
    for (token, hex_val) in colors {
        let k = token.trim();
        let v = hex_val.trim();
        if !k.is_empty() && !v.is_empty() {
            full_colors.insert(k.to_string(), v.to_string());
        }
    }

    let clean_slug = {
        let raw = id.trim().strip_prefix(PLUGIN_ID_PREFIX).unwrap_or(id.trim());
        let s = sanitize_theme_slug(raw);
        if s.is_empty() {
            "custom-theme".to_string()
        } else {
            s
        }
    };
    let clean_name = if name.trim().is_empty() {
        "My Custom Theme".to_string()
    } else {
        name.trim().to_string()
    };

    let manifest = ThemePluginManifest {
        schema_version: THEME_PLUGIN_SCHEMA_VERSION,
        id: clean_slug,
        name: clean_name,
        author: "THK-Chat User".to_string(),
        version: "1.0.0".to_string(),
        description: "Custom THK-Chat theme plugin (schema v1). Edit any hex color and import in Settings -> Appearance.".to_string(),
        base: if is_dark { "dark" } else { "light" }.to_string(),
        colors: full_colors,
    };

    serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "{}".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_themes_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "thk_chat_themes_{tag}_{}_{}",
            std::process::id(),
            TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parse_and_format_hex_color_roundtrip() {
        let c6 = parse_hex_color("#7AA2F7").unwrap();
        assert_eq!(format_hex_color(c6), "#7AA2F7");

        let c6_no_hash = parse_hex_color("  1e66f5 ").unwrap();
        assert_eq!(format_hex_color(c6_no_hash), "#1E66F5");

        let c3 = parse_hex_color("#f0a").unwrap();
        assert_eq!(format_hex_color(c3), "#FF00AA");

        let c4 = parse_hex_color("#0f88").unwrap();
        assert_eq!(format_hex_color(c4), "#00FF8888");

        let c8_translucent = parse_hex_color("#12345680").unwrap();
        assert_eq!(format_hex_color(c8_translucent), "#12345680");

        let c8_opaque = parse_hex_color("#123456FF").unwrap();
        assert_eq!(format_hex_color(c8_opaque), "#123456");

        assert!(parse_hex_color("").is_err());
        assert!(parse_hex_color("#12").is_err());
        assert!(parse_hex_color("#12345").is_err());
        assert!(parse_hex_color("#GGGGGG").is_err());
    }

    #[test]
    fn sanitize_theme_slug_blocks_path_traversal_and_normalizes() {
        assert_eq!(sanitize_theme_slug("My Cool.Theme v1!"), "my-cool-theme-v1");
        assert_eq!(sanitize_theme_slug("  ---Tokyo_Night---  "), "tokyo_night");
        assert_eq!(sanitize_theme_slug("../../etc/passwd"), "etcpasswd");
        assert_eq!(sanitize_theme_slug("..\\..\\windows\\system32"), "windowssystem32");
        assert!(!sanitize_theme_slug("../a/b\\c..d").contains(".."));
        assert!(!sanitize_theme_slug("../a/b\\c..d").contains('/'));
        assert!(!sanitize_theme_slug("../a/b\\c..d").contains('\\'));
        assert_eq!(sanitize_theme_slug("///...---___"), "");
        assert!(sanitize_theme_slug(&"a".repeat(80)).len() <= MAX_THEME_SLUG_LEN);
    }

    #[test]
    fn all_ten_builtin_themes_have_unique_ids_and_wcag_readable_contrast() {
        let list = builtin_themes();
        assert_eq!(list.len(), 12);

        let mut seen = HashSet::new();
        for spec in list {
            assert!(seen.insert(spec.id), "duplicate builtin id {}", spec.id);
            let (base_kind, is_dark, overrides) =
                builtin_theme_overrides(spec.id).expect("overrides present");
            assert_eq!(is_dark, spec.is_dark);
            assert_eq!(base_kind, if is_dark { "dark" } else { "light" });

            let mut map: HashMap<&str, [f32; 4]> = base_palette_tokens(is_dark).into_iter().collect();
            for (k, v) in overrides {
                assert!(
                    map.contains_key(k),
                    "unknown palette token '{k}' in builtin theme '{}'",
                    spec.id
                );
                map.insert(k, v);
            }

            // Preview swatches must match resolved palette
            assert_eq!(spec.preview.header_bg, map["header_bg"]);
            assert_eq!(spec.preview.sidebar_bg, map["sidebar_bg"]);
            assert_eq!(spec.preview.timeline_bg, map["timeline_bg"]);
            assert_eq!(spec.preview.accent_primary, map["accent_primary"]);
            assert_eq!(spec.preview.text_primary, map["text_primary"]);

            // WCAG AA (>= 4.5:1) for all primary text surfaces & semantic tags
            let aa_pairs = [
                ("header_bg", "header_text"),
                ("sidebar_bg", "text_primary"),
                ("timeline_bg", "text_primary"),
                ("room_info_bg", "text_primary"),
                ("surface_elevated", "text_primary"),
                ("surface_subtle", "text_primary"),
                ("code_bg", "text_primary"),
                ("info_box_bg", "text_primary"),
                ("info_title_bg", "text_primary"),
                ("quote_bg", "text_primary"),
                ("tag_to_bg", "tag_to_fg"),
                ("tag_reply_bg", "tag_reply_fg"),
            ];
            for (bg, fg) in aa_pairs {
                let ratio = contrast_ratio(map[bg], map[fg]);
                assert!(
                    ratio >= 4.5,
                    "theme '{}' failed WCAG AA contrast ({ratio:.2} < 4.5) for {bg} vs {fg}",
                    spec.id
                );
            }

            // Calm, harmonious text_primary readability (>= 5.0:1) on ALL 10 tinted card surfaces across ALL 12 built-in themes
            let tinted_surfaces = [
                "sidebar_item_active",
                "accent_soft",
                "timeline_mention_bg",
                "timeline_highlight_bg",
                "edit_banner_bg",
                "translation_bg",
                "code_bg",
                "quote_bg",
                "info_box_bg",
                "info_title_bg",
            ];
            for surface in tinted_surfaces {
                let ratio = contrast_ratio(map["text_primary"], map[surface]);
                assert!(
                    ratio >= 5.0,
                    "theme '{}' failed tinted surface contrast ({ratio:.2} < 5.0) for text_primary on {surface}",
                    spec.id
                );
            }

            // Accent button label readability (>= 4.8:1 across all 12 built-in themes)
            for accent_bg in ["accent_primary", "accent_hover"] {
                let accent_ratio = contrast_ratio(map[accent_bg], map["text_on_accent"]);
                assert!(
                    accent_ratio >= 4.8,
                    "theme '{}' failed accent contrast ({accent_ratio:.2} < 4.8) for text_on_accent on {accent_bg}",
                    spec.id
                );
            }

            // Strict harmonious 3-tier ink & semantic contrast across all 10 override themes
            if spec.id != CHATWORK_LIGHT_ID && spec.id != CHATWORK_DARK_ID {
                let tiered_pairs: &[(&str, &str, f32)] = &[
                    ("timeline_bg", "text_primary", 10.0),
                    ("sidebar_bg", "text_primary", 10.0),
                    ("surface_elevated", "text_primary", 8.0),
                    ("surface_subtle", "text_primary", 7.0),
                    ("room_info_bg", "text_primary", 8.0),
                    ("timeline_bg", "text_secondary", 7.0),
                    ("sidebar_bg", "text_secondary", 7.0),
                    ("surface_elevated", "text_secondary", 6.5),
                    ("surface_subtle", "text_secondary", 6.5),
                    ("room_info_bg", "text_secondary", 6.5),
                    ("timeline_bg", "text_muted", 5.0),
                    ("sidebar_bg", "text_muted", 5.0),
                    ("surface_elevated", "text_muted", 5.0),
                    ("surface_subtle", "text_muted", 5.0),
                    ("room_info_bg", "text_muted", 5.0),
                    ("header_bg", "header_text", 5.0),
                    ("header_input_bg", "header_text", 5.0),
                    ("header_bg", "header_text_muted", 5.0),
                    ("header_input_bg", "header_text_muted", 5.0),
                    ("timeline_bg", "accent_primary", 4.5),
                    ("surface_elevated", "accent_primary", 4.5),
                    ("tag_to_bg", "tag_to_fg", 5.0),
                    ("tag_reply_bg", "tag_reply_fg", 5.0),
                    ("timeline_bg", "danger", 4.5),
                    ("danger_soft", "danger", 4.5),
                    ("timeline_bg", "warning", 4.5),
                    ("surface_elevated", "warning", 4.5),
                    ("timeline_bg", "success", 4.5),
                    ("surface_elevated", "success", 4.5),
                ];
                for &(bg, fg, min_ratio) in tiered_pairs {
                    let ratio = contrast_ratio(map[fg], map[bg]);
                    assert!(
                        ratio >= min_ratio,
                        "override theme '{}' failed harmonious contrast ({ratio:.2} < {min_ratio:.1}) for {fg} on {bg}",
                        spec.id
                    );
                }

                for badge_key in ["badge_unread", "badge_mention"] {
                    let bg = map[badge_key];
                    let fg = best_contrast_text_rgba(bg);
                    let ratio = contrast_ratio(fg, bg);
                    assert!(
                        ratio >= 4.5,
                        "override theme '{}' failed badge WCAG AA ({ratio:.2} < 4.5) for {badge_key}",
                        spec.id
                    );
                }
            }
        }
    }

    #[test]
    fn contrast_helpers_match_wcag_21_math_and_pick_highest_contrast_text() {
        let black = rgb(0x000000);
        let white = rgb(0xFFFFFF);
        assert!((relative_luminance(black) - 0.0).abs() < 1e-6);
        assert!((relative_luminance(white) - 1.0).abs() < 1e-6);
        assert!((contrast_ratio(white, black) - 21.0).abs() < 0.01);
        assert!((contrast_ratio(black, black) - 1.0).abs() < 0.01);

        // Dark background prefers crisp white; bright yellow/light background prefers near-black
        assert_eq!(best_contrast_text_rgba(rgb(0x16161E)), rgb(0xFFFFFF));
        assert_eq!(best_contrast_text_rgba(rgb(0xFABD2F)), rgb(0x0F141A));
        assert_eq!(best_contrast_text_rgba(rgb(0xFFFFFF)), rgb(0x0F141A));
    }

    #[test]
    fn parses_partial_override_plugin_and_rejects_invalid_plugins() {
        let json = r##"{
            "schema_version": 1,
            "id": "Cyber Mint",
            "name": "Cyber Mint",
            "author": "THK",
            "version": "1.0.0",
            "description": "Mint accent over Tokyo Night",
            "base": "tokyo-night",
            "colors": {
                "accent_primary": "#2EE6A6",
                "text_on_accent": "#0D1512"
            }
        }"##;
        let plugin =
            parse_theme_plugin_json(json, None, PathBuf::from("cyber-mint.json")).unwrap();
        assert_eq!(plugin.slug, "cyber-mint");
        assert_eq!(plugin.id, "plugin:cyber-mint");
        assert!(plugin.is_dark);
        assert_eq!(plugin.base, "tokyo-night");
        assert_eq!(plugin.colors.len(), 2);
        // Preview keeps tokyo-night header_bg and overlays accent_primary
        assert_eq!(format_hex_color(plugin.preview.header_bg), "#16161E");
        assert_eq!(format_hex_color(plugin.preview.accent_primary), "#2EE6A6");

        // Reject invalid hex citing token name
        let bad_hex = r#"{"name":"Bad","base":"dark","colors":{"accent_primary":"not-hex"}}"#;
        let err = parse_theme_plugin_json(bad_hex, None, PathBuf::new()).unwrap_err();
        assert!(err.contains("accent_primary"));

        // Reject schema_version > 1
        let bad_schema = r#"{"schema_version":2,"name":"Future","base":"dark"}"#;
        assert!(parse_theme_plugin_json(bad_schema, None, PathBuf::new()).is_err());

        // Reject unknown base
        let bad_base = r#"{"name":"UnknownBase","base":"mars-theme"}"#;
        assert!(parse_theme_plugin_json(bad_base, None, PathBuf::new()).is_err());

        // Reject oversized JSON (> 256 KiB)
        let huge = format!(
            "{{\"name\":\"Huge\",\"description\":\"{}\"}}",
            "x".repeat(MAX_THEME_PLUGIN_BYTES + 16)
        );
        assert!(parse_theme_plugin_json(&huge, None, PathBuf::new()).is_err());
    }

    #[test]
    fn import_load_export_and_delete_plugin_roundtrip_in_temp_dir() {
        let dir = temp_themes_dir("roundtrip");

        // Export full template and verify it parses & imports cleanly
        let mut custom = BTreeMap::new();
        custom.insert("accent_primary".to_string(), "#FF6B6B".to_string());
        let exported = export_theme_plugin_json("coral-night", "Coral Night", true, custom);
        let parsed_export: ThemePluginManifest = serde_json::from_str(&exported).unwrap();
        assert!(parsed_export.colors.len() >= 57);
        assert_eq!(
            parsed_export.colors.get("accent_primary").map(String::as_str),
            Some("#FF6B6B")
        );

        let imported =
            import_theme_plugin_json_in_dir(&dir, &exported, Some("coral-night.json")).unwrap();
        assert_eq!(imported.id, "plugin:coral-night");
        assert!(imported.file_path.exists());

        // Add a malformed file to verify loader returns both valid plugins and error notes
        std::fs::write(dir.join("broken.json"), "{invalid json").unwrap();

        let (loaded, errors) = load_custom_theme_plugins_in_dir(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "plugin:coral-night");
        assert_eq!(loaded[0].name, "Coral Night");
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("broken.json"));

        // Path traversal delete attempts are strictly rejected
        assert!(delete_custom_theme_plugin_in_dir(&dir, "../coral-night").is_err());
        assert!(delete_custom_theme_plugin_in_dir(&dir, "plugin:..\\evil").is_err());
        assert!(imported.file_path.exists());

        // Valid delete removes file cleanly
        delete_custom_theme_plugin_in_dir(&dir, "plugin:coral-night").unwrap();
        assert!(!imported.file_path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shipped_chatwork_web_100_theme_plugins_parse_with_all_58_valid_tokens() {
        let expected_keys: HashSet<&str> = base_palette_tokens(false)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(expected_keys.len(), 58);

        let shipped = [
            (
                "chatwork-web-100",
                false,
                include_str!("../../plugins/themes/chatwork-web-100.json"),
            ),
            (
                "chatwork-web-dark-100",
                true,
                include_str!("../../plugins/themes/chatwork-web-dark-100.json"),
            ),
        ];

        for (slug, expected_dark, raw_json) in shipped {
            let loaded = parse_theme_plugin_json(
                raw_json,
                Some(slug),
                PathBuf::from(format!("plugins/themes/{slug}.json")),
            )
            .unwrap_or_else(|e| panic!("failed to parse shipped theme {slug}: {e}"));

            assert_eq!(loaded.slug, slug);
            assert_eq!(loaded.id, format!("plugin:{slug}"));
            assert_eq!(loaded.is_dark, expected_dark);
            assert_eq!(
                loaded.colors.len(),
                58,
                "shipped theme {slug} must define all 58 color tokens"
            );
            for key in loaded.colors.keys() {
                assert!(
                    expected_keys.contains(key.as_str()),
                    "unexpected unknown token '{key}' in shipped theme {slug}"
                );
            }

            // Confirm parity with built-in override colors
            let (_, builtin_dark, overrides) =
                builtin_theme_overrides(slug).expect("matching builtin override");
            assert_eq!(builtin_dark, expected_dark);
            for (k, expected_rgba) in overrides {
                let got_rgba = loaded
                    .colors
                    .get(k)
                    .unwrap_or_else(|| panic!("missing token '{k}' in {slug}.json"));
                assert_eq!(
                    format_hex_color(*got_rgba),
                    format_hex_color(expected_rgba),
                    "color mismatch for token '{k}' in {slug}.json"
                );
            }
        }
    }
}
