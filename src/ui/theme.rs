//! Chatwork Web Light & Dark Design System for Iced 0.14.
//!
//! Centralized color tokens, typography helpers, and reusable widget styles
//! matching 100% Web Chatwork (Light & Dark mode) plus THK Toolkit accents.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{OnceLock, RwLock};

use iced::border::{self, Border, Radius};
use iced::overlay::menu;
use iced::widget::{
    button, checkbox, container, pick_list, progress_bar, rule, scrollable, svg, text_editor,
    text_input,
};
use iced::{font, Background, Color, Font, Shadow, Theme, Vector};

use crate::config::ThemeMode;
use crate::domain::themes::{
    best_contrast_text_rgba, builtin_theme_by_id, builtin_theme_overrides, contrast_ratio,
    format_hex_color, LoadedThemePlugin, CHATWORK_DARK_ID, CHATWORK_LIGHT_ID, PLUGIN_ID_PREFIX,
    SYSTEM_THEME_ID,
};

/// Construct an opaque [`Color`] from a 24-bit `0xRRGGBB` hex literal.
pub const fn hex(rgb: u32) -> Color {
    Color {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}

/// Construct a translucent [`Color`] from a 24-bit `0xRRGGBB` hex literal and alpha `0.0..=1.0`.
pub const fn hex_alpha(rgb: u32, a: f32) -> Color {
    Color {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

/// Convert an Iced [`Color`] into normalized `[r, g, b, a]` floats.
pub fn color_to_rgba(c: Color) -> [f32; 4] {
    [c.r, c.g, c.b, c.a]
}

/// Select crisp white (`#FFFFFF`) or near-black (`#0F141A`) text — whichever achieves
/// strictly higher WCAG 2.1 contrast ratio against `bg`.
pub fn contrast_text_for(bg: Color) -> Color {
    ChatworkPalette::color_from_rgba(best_contrast_text_rgba(color_to_rgba(bg)))
}

/// Select the most readable accent foreground color on `bg`, preferring `p.accent_primary` or
/// `p.tag_reply_fg` (whichever yields higher contrast >= 4.5:1) and falling back to
/// [`contrast_text_for`] so links, active toolbar buttons, and reacted pills stay crisp on both
/// deep-ocean-blue dark themes and bright pastel themes.
pub fn readable_accent_fg(p: &ChatworkPalette, bg: Color) -> Color {
    let bg_rgba = color_to_rgba(bg);
    let accent_r = contrast_ratio(color_to_rgba(p.accent_primary), bg_rgba);
    let reply_r = contrast_ratio(color_to_rgba(p.tag_reply_fg), bg_rgba);
    if p.is_dark {
        if reply_r >= accent_r && reply_r >= 4.5 {
            p.tag_reply_fg
        } else if accent_r >= 4.5 {
            p.accent_primary
        } else {
            contrast_text_for(bg)
        }
    } else if accent_r >= 4.5 {
        p.accent_primary
    } else if reply_r >= 4.5 {
        p.tag_reply_fg
    } else {
        contrast_text_for(bg)
    }
}

/// Complete Chatwork Web + THK Toolkit color palette.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChatworkPalette {
    pub is_dark: bool,

    // Global Header (48px)
    pub header_bg: Color,
    pub header_item_hover: Color,
    pub header_item_active: Color,
    pub header_input_bg: Color,
    pub header_text: Color,
    pub header_text_muted: Color,

    // Left Sidebar
    pub sidebar_bg: Color,
    pub sidebar_item_hover: Color,
    pub sidebar_item_active: Color,
    pub sidebar_folder_bg: Color,

    // Center Timeline
    pub timeline_bg: Color,
    pub timeline_msg_hover: Color,
    pub timeline_mention_bg: Color,
    pub timeline_highlight_bg: Color,

    // Right Room Info & Elevated Surfaces
    pub room_info_bg: Color,
    pub surface_elevated: Color,
    pub surface_subtle: Color,
    pub surface_hover: Color,

    // Borders
    pub border_subtle: Color,
    pub border_strong: Color,

    // Text
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub text_on_accent: Color,

    // Accents & Badges
    pub accent_primary: Color,
    pub accent_hover: Color,
    pub accent_soft: Color,
    pub badge_unread: Color,
    pub badge_mention: Color,

    // BBCode & Chatwork Semantic Cards
    pub tag_to_bg: Color,
    pub tag_to_fg: Color,
    pub tag_reply_bg: Color,
    pub tag_reply_fg: Color,
    pub info_box_border: Color,
    pub info_box_bg: Color,
    pub info_title_bg: Color,
    pub code_bg: Color,
    pub code_border: Color,
    pub quote_border: Color,
    pub quote_bg: Color,

    // Reactions, Translations, Statuses
    pub reaction_bg: Color,
    pub reaction_active_bg: Color,
    pub reaction_active_border: Color,
    pub translation_bg: Color,
    pub translation_border: Color,
    pub unread_divider: Color,
    pub quick_leave_bg: Color,
    pub quick_leave_border: Color,
    pub edit_banner_bg: Color,

    // Semantic Status
    pub task_overdue: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub danger_soft: Color,

    // Shadows & Overlays
    pub backdrop: Color,
    pub shadow_color: Color,
    pub scrollbar_thumb: Color,
    pub scrollbar_thumb_hover: Color,
}

/// Official Chatwork Web Light palette.
pub const LIGHT: ChatworkPalette = ChatworkPalette {
    is_dark: false,

    header_bg: hex(0x13202F),
    header_item_hover: hex(0x1E3248),
    header_item_active: hex(0x284360),
    header_input_bg: hex(0x1F3247),
    header_text: hex(0xFFFFFF),
    header_text_muted: hex(0xB4C5D8),

    sidebar_bg: hex(0xF5F5F4),
    sidebar_item_hover: hex(0xE8ECEF),
    sidebar_item_active: hex(0xDCE8F6),
    sidebar_folder_bg: hex(0xECEEEA),

    timeline_bg: hex(0xFFFFFF),
    timeline_msg_hover: hex(0xF7F9FB),
    timeline_mention_bg: hex(0xEDF7ED),
    timeline_highlight_bg: hex(0xFFF6CC),

    room_info_bg: hex(0xEBEFF4),
    surface_elevated: hex(0xFFFFFF),
    surface_subtle: hex(0xF1F3F5),
    surface_hover: hex(0xE6E9ED),

    border_subtle: hex(0xDCDFE4),
    border_strong: hex(0xC2C8D0),

    text_primary: hex(0x1F2328),
    text_secondary: hex(0x4D5560),
    text_muted: hex(0x5C6570),
    text_on_accent: hex(0xFFFFFF),

    accent_primary: hex(0x006699),
    accent_hover: hex(0x00527A),
    accent_soft: hex(0xE6F2F8),
    badge_unread: hex(0x1B66BD),
    badge_mention: hex(0xCF2B2B),

    tag_to_bg: hex(0xDFF3E5),
    tag_to_fg: hex(0x145C2D),
    tag_reply_bg: hex(0xE5F0FA),
    tag_reply_fg: hex(0x005A87),
    info_box_border: hex(0xB9C7D9),
    info_box_bg: hex(0xFAFBFD),
    info_title_bg: hex(0xE8EEF7),
    code_bg: hex(0xF4F6F8),
    code_border: hex(0xD8DEE4),
    quote_border: hex(0x94A9C4),
    quote_bg: hex(0xF7F9FC),

    reaction_bg: hex(0xF0F2F5),
    reaction_active_bg: hex(0xDCEEFF),
    reaction_active_border: hex(0x2174D0),
    translation_bg: hex(0xF2F7FF),
    translation_border: hex(0xBDD6F7),
    unread_divider: hex(0xCF2B2B),
    quick_leave_bg: hex(0xEEF7F0),
    quick_leave_border: hex(0xA4D4B4),
    edit_banner_bg: hex(0xFFF8E6),

    task_overdue: hex(0xC62828),
    success: hex(0x166F31),
    warning: hex(0x9A5B00),
    danger: hex(0xC62828),
    danger_soft: hex(0xFDECEC),

    backdrop: hex_alpha(0x000000, 0.45),
    shadow_color: hex_alpha(0x000000, 0.14),
    scrollbar_thumb: hex_alpha(0x666666, 0.30),
    scrollbar_thumb_hover: hex_alpha(0x666666, 0.55),
};

/// Official Chatwork Web Dark palette.
pub const DARK: ChatworkPalette = ChatworkPalette {
    is_dark: true,

    header_bg: hex(0x12161B),
    header_item_hover: hex(0x1E252D),
    header_item_active: hex(0x28323E),
    header_input_bg: hex(0x1B2129),
    header_text: hex(0xE6EDF3),
    header_text_muted: hex(0xA3B0BE),

    sidebar_bg: hex(0x1B1F24),
    sidebar_item_hover: hex(0x262C34),
    sidebar_item_active: hex(0x1F354D),
    sidebar_folder_bg: hex(0x21262D),

    timeline_bg: hex(0x161A1E),
    timeline_msg_hover: hex(0x1E242B),
    timeline_mention_bg: hex(0x1B2E22),
    timeline_highlight_bg: hex(0x3B3216),

    room_info_bg: hex(0x0D1723),
    surface_elevated: hex(0x21262D),
    surface_subtle: hex(0x22272E),
    surface_hover: hex(0x2C333D),

    border_subtle: hex(0x2D333B),
    border_strong: hex(0x404954),

    text_primary: hex(0xE6EDF3),
    text_secondary: hex(0xAAB6C4),
    text_muted: hex(0x8F9CA9),
    text_on_accent: hex(0xFFFFFF),

    accent_primary: hex(0x2374C2),
    accent_hover: hex(0x1D63A8),
    accent_soft: hex(0x193146),
    badge_unread: hex(0x216AD6),
    badge_mention: hex(0xD63638),

    tag_to_bg: hex(0x1B3B28),
    tag_to_fg: hex(0x63D971),
    tag_reply_bg: hex(0x1A3147),
    tag_reply_fg: hex(0x6CB6FF),
    info_box_border: hex(0x3B4A5E),
    info_box_bg: hex(0x1A2029),
    info_title_bg: hex(0x222E3D),
    code_bg: hex(0x0D1117),
    code_border: hex(0x30363D),
    quote_border: hex(0x4C627D),
    quote_bg: hex(0x1C222B),

    reaction_bg: hex(0x252B33),
    reaction_active_bg: hex(0x1C3752),
    reaction_active_border: hex(0x6CB6FF),
    translation_bg: hex(0x172230),
    translation_border: hex(0x2D4D70),
    unread_divider: hex(0xFF7B72),
    quick_leave_bg: hex(0x172B1F),
    quick_leave_border: hex(0x2E5C40),
    edit_banner_bg: hex(0x2F2715),

    task_overdue: hex(0xFF7B72),
    success: hex(0x4AC26B),
    warning: hex(0xE3B341),
    danger: hex(0xFF7B72),
    danger_soft: hex(0x3B1B1D),

    backdrop: hex_alpha(0x000000, 0.62),
    shadow_color: hex_alpha(0x000000, 0.42),
    scrollbar_thumb: hex_alpha(0x8B949E, 0.28),
    scrollbar_thumb_hover: hex_alpha(0x8B949E, 0.52),
};

impl ChatworkPalette {
    /// Convert normalized `[r, g, b, a]` floats into an Iced [`Color`].
    pub fn color_from_rgba(rgba: [f32; 4]) -> Color {
        Color::from_rgba(
            rgba[0].clamp(0.0, 1.0),
            rgba[1].clamp(0.0, 1.0),
            rgba[2].clamp(0.0, 1.0),
            rgba[3].clamp(0.0, 1.0),
        )
    }

    /// Apply a single named color token override (all 58 `Color` fields supported).
    /// Returns `true` if `key` matched a known token.
    pub fn apply_token_rgba(&mut self, key: &str, rgba: [f32; 4]) -> bool {
        let c = Self::color_from_rgba(rgba);
        match key {
            "header_bg" => self.header_bg = c,
            "header_item_hover" => self.header_item_hover = c,
            "header_item_active" => self.header_item_active = c,
            "header_input_bg" => self.header_input_bg = c,
            "header_text" => self.header_text = c,
            "header_text_muted" => self.header_text_muted = c,
            "sidebar_bg" => self.sidebar_bg = c,
            "sidebar_item_hover" => self.sidebar_item_hover = c,
            "sidebar_item_active" => self.sidebar_item_active = c,
            "sidebar_folder_bg" => self.sidebar_folder_bg = c,
            "timeline_bg" => self.timeline_bg = c,
            "timeline_msg_hover" => self.timeline_msg_hover = c,
            "timeline_mention_bg" => self.timeline_mention_bg = c,
            "timeline_highlight_bg" => self.timeline_highlight_bg = c,
            "room_info_bg" => self.room_info_bg = c,
            "surface_elevated" => self.surface_elevated = c,
            "surface_subtle" => self.surface_subtle = c,
            "surface_hover" => self.surface_hover = c,
            "border_subtle" => self.border_subtle = c,
            "border_strong" => self.border_strong = c,
            "text_primary" => self.text_primary = c,
            "text_secondary" => self.text_secondary = c,
            "text_muted" => self.text_muted = c,
            "text_on_accent" => self.text_on_accent = c,
            "accent_primary" => self.accent_primary = c,
            "accent_hover" => self.accent_hover = c,
            "accent_soft" => self.accent_soft = c,
            "badge_unread" => self.badge_unread = c,
            "badge_mention" => self.badge_mention = c,
            "tag_to_bg" => self.tag_to_bg = c,
            "tag_to_fg" => self.tag_to_fg = c,
            "tag_reply_bg" => self.tag_reply_bg = c,
            "tag_reply_fg" => self.tag_reply_fg = c,
            "info_box_border" => self.info_box_border = c,
            "info_box_bg" => self.info_box_bg = c,
            "info_title_bg" => self.info_title_bg = c,
            "code_bg" => self.code_bg = c,
            "code_border" => self.code_border = c,
            "quote_border" => self.quote_border = c,
            "quote_bg" => self.quote_bg = c,
            "reaction_bg" => self.reaction_bg = c,
            "reaction_active_bg" => self.reaction_active_bg = c,
            "reaction_active_border" => self.reaction_active_border = c,
            "translation_bg" => self.translation_bg = c,
            "translation_border" => self.translation_border = c,
            "unread_divider" => self.unread_divider = c,
            "quick_leave_bg" => self.quick_leave_bg = c,
            "quick_leave_border" => self.quick_leave_border = c,
            "edit_banner_bg" => self.edit_banner_bg = c,
            "task_overdue" => self.task_overdue = c,
            "success" => self.success = c,
            "warning" => self.warning = c,
            "danger" => self.danger = c,
            "danger_soft" => self.danger_soft = c,
            "backdrop" => self.backdrop = c,
            "shadow_color" => self.shadow_color = c,
            "scrollbar_thumb" => self.scrollbar_thumb = c,
            "scrollbar_thumb_hover" => self.scrollbar_thumb_hover = c,
            _ => return false,
        }
        true
    }

    /// Apply a sequence of `(token_name, rgba)` overrides onto this palette.
    pub fn apply_overrides<'a, I>(&mut self, iter: I)
    where
        I: IntoIterator<Item = (&'a str, [f32; 4])>,
    {
        for (key, rgba) in iter {
            let _ = self.apply_token_rgba(key, rgba);
        }
    }

    /// Export all 58 color tokens of this palette as a sorted `#RRGGBB`/`#RRGGBBAA` map.
    #[allow(dead_code)]
    pub fn to_hex_map(&self) -> BTreeMap<String, String> {
        let fmt = |c: Color| format_hex_color([c.r, c.g, c.b, c.a]);
        let entries: [(&str, Color); 58] = [
            ("header_bg", self.header_bg),
            ("header_item_hover", self.header_item_hover),
            ("header_item_active", self.header_item_active),
            ("header_input_bg", self.header_input_bg),
            ("header_text", self.header_text),
            ("header_text_muted", self.header_text_muted),
            ("sidebar_bg", self.sidebar_bg),
            ("sidebar_item_hover", self.sidebar_item_hover),
            ("sidebar_item_active", self.sidebar_item_active),
            ("sidebar_folder_bg", self.sidebar_folder_bg),
            ("timeline_bg", self.timeline_bg),
            ("timeline_msg_hover", self.timeline_msg_hover),
            ("timeline_mention_bg", self.timeline_mention_bg),
            ("timeline_highlight_bg", self.timeline_highlight_bg),
            ("room_info_bg", self.room_info_bg),
            ("surface_elevated", self.surface_elevated),
            ("surface_subtle", self.surface_subtle),
            ("surface_hover", self.surface_hover),
            ("border_subtle", self.border_subtle),
            ("border_strong", self.border_strong),
            ("text_primary", self.text_primary),
            ("text_secondary", self.text_secondary),
            ("text_muted", self.text_muted),
            ("text_on_accent", self.text_on_accent),
            ("accent_primary", self.accent_primary),
            ("accent_hover", self.accent_hover),
            ("accent_soft", self.accent_soft),
            ("badge_unread", self.badge_unread),
            ("badge_mention", self.badge_mention),
            ("tag_to_bg", self.tag_to_bg),
            ("tag_to_fg", self.tag_to_fg),
            ("tag_reply_bg", self.tag_reply_bg),
            ("tag_reply_fg", self.tag_reply_fg),
            ("info_box_border", self.info_box_border),
            ("info_box_bg", self.info_box_bg),
            ("info_title_bg", self.info_title_bg),
            ("code_bg", self.code_bg),
            ("code_border", self.code_border),
            ("quote_border", self.quote_border),
            ("quote_bg", self.quote_bg),
            ("reaction_bg", self.reaction_bg),
            ("reaction_active_bg", self.reaction_active_bg),
            ("reaction_active_border", self.reaction_active_border),
            ("translation_bg", self.translation_bg),
            ("translation_border", self.translation_border),
            ("unread_divider", self.unread_divider),
            ("quick_leave_bg", self.quick_leave_bg),
            ("quick_leave_border", self.quick_leave_border),
            ("edit_banner_bg", self.edit_banner_bg),
            ("task_overdue", self.task_overdue),
            ("success", self.success),
            ("warning", self.warning),
            ("danger", self.danger),
            ("danger_soft", self.danger_soft),
            ("backdrop", self.backdrop),
            ("shadow_color", self.shadow_color),
            ("scrollbar_thumb", self.scrollbar_thumb),
            ("scrollbar_thumb_hover", self.scrollbar_thumb_hover),
        ];
        let mut map = BTreeMap::new();
        for (k, c) in entries {
            map.insert(k.to_string(), fmt(c));
        }
        map
    }
}

static ACTIVE_THEME: OnceLock<RwLock<Option<(String, ChatworkPalette)>>> = OnceLock::new();
static CHATWORK_WEB_UI_MODE: AtomicBool = AtomicBool::new(false);

fn active_theme_lock() -> &'static RwLock<Option<(String, ChatworkPalette)>> {
    ACTIVE_THEME.get_or_init(|| RwLock::new(None))
}

/// Returns `true` when the active theme enables 100% original Chatwork Web (Maruni) UI framing,
/// proportional sans-serif typography, and surface geometry (`chatwork-web-100` / `chatwork-web-dark-100`).
pub fn is_chatwork_web_ui_mode() -> bool {
    CHATWORK_WEB_UI_MODE.load(Ordering::Relaxed)
}

/// Explicitly enable or disable 100% Chatwork Web UI mode.
pub fn set_chatwork_web_ui_mode(enabled: bool) {
    CHATWORK_WEB_UI_MODE.store(enabled, Ordering::Relaxed);
}

fn is_web_ui_theme_id(id: &str) -> bool {
    let trimmed = id.trim();
    trimmed.eq_ignore_ascii_case("chatwork-web-100")
        || trimmed.eq_ignore_ascii_case("chatwork-web-dark-100")
}

/// Returns `true` when `theme_id` is `"chatwork-web-100"`, `"chatwork-web-dark-100"`, or a custom
/// plugin whose `base` inherits from either official Chatwork Web 100% theme.
pub fn theme_id_uses_web_ui(theme_id: &str, plugins: &[LoadedThemePlugin]) -> bool {
    let trimmed = theme_id.trim();
    if is_web_ui_theme_id(trimmed) {
        return true;
    }
    let bare_slug = trimmed.strip_prefix(PLUGIN_ID_PREFIX).unwrap_or(trimmed);
    if let Some(plugin) = plugins.iter().find(|p| {
        p.id.eq_ignore_ascii_case(trimmed) || p.slug.eq_ignore_ascii_case(bare_slug)
    }) {
        return is_web_ui_theme_id(&plugin.base);
    }
    false
}

/// Set the active runtime theme name and [`ChatworkPalette`] used across all UI widgets.
#[allow(dead_code)]
pub fn set_active_theme(name: &str, palette: ChatworkPalette) {
    let trimmed = name.trim();
    if trimmed.eq_ignore_ascii_case("Chatwork Web 100%")
        || trimmed.eq_ignore_ascii_case("Chatwork Web Dark 100%")
        || is_web_ui_theme_id(trimmed)
    {
        set_chatwork_web_ui_mode(true);
    } else if crate::domain::themes::builtin_themes()
        .iter()
        .any(|spec| spec.name.eq_ignore_ascii_case(trimmed) || spec.id.eq_ignore_ascii_case(trimmed))
    {
        set_chatwork_web_ui_mode(false);
    }
    if let Ok(mut guard) = active_theme_lock().write() {
        *guard = Some((name.to_string(), palette));
    }
}

/// Clear the active runtime theme override (useful for test isolation).
#[allow(dead_code)]
pub fn reset_active_theme() {
    set_chatwork_web_ui_mode(false);
    if let Ok(mut guard) = active_theme_lock().write() {
        *guard = None;
    }
}

/// Return the display name of the currently installed runtime theme, if any.
#[allow(dead_code)]
pub fn active_theme_name() -> Option<String> {
    active_theme_lock()
        .read()
        .ok()
        .and_then(|g| g.as_ref().map(|(n, _)| n.clone()))
}

/// Resolve one of the 12 curated built-in themes into `(display_name, ChatworkPalette)`.
pub fn resolve_builtin_palette(id: &str) -> Option<(String, ChatworkPalette)> {
    let spec = builtin_theme_by_id(id)?;
    let (base_kind, is_dark, overrides) = builtin_theme_overrides(spec.id)?;
    let mut pal = if base_kind.eq_ignore_ascii_case("dark") {
        DARK
    } else {
        LIGHT
    };
    pal.is_dark = is_dark;
    pal.apply_overrides(overrides);
    Some((spec.name.to_string(), pal))
}

/// Resolve `(effective_id, display_name, ChatworkPalette)` from `active_theme_id`,
/// legacy `fallback_mode`, OS `system_is_dark`, and loaded external `custom_plugins`.
pub fn resolve_theme_palette(
    active_theme_id: &str,
    fallback_mode: ThemeMode,
    system_is_dark: bool,
    custom_plugins: &[LoadedThemePlugin],
) -> (String, String, ChatworkPalette) {
    let fallback = |dark: bool| -> (String, String, ChatworkPalette) {
        if dark {
            (
                CHATWORK_DARK_ID.to_string(),
                "Chatwork Dark".to_string(),
                DARK,
            )
        } else {
            (
                CHATWORK_LIGHT_ID.to_string(),
                "Chatwork Light".to_string(),
                LIGHT,
            )
        }
    };

    let trimmed = active_theme_id.trim();
    if trimmed.is_empty() {
        return fallback(fallback_mode.is_dark(system_is_dark));
    }
    if trimmed.eq_ignore_ascii_case(SYSTEM_THEME_ID) {
        return fallback(system_is_dark);
    }
    if let Some((name, pal)) = resolve_builtin_palette(trimmed) {
        let canonical = builtin_theme_by_id(trimmed)
            .map(|s| s.id.to_string())
            .unwrap_or_else(|| trimmed.to_ascii_lowercase());
        return (canonical, name, pal);
    }

    let bare_slug = trimmed.strip_prefix(PLUGIN_ID_PREFIX).unwrap_or(trimmed);
    if let Some(plugin) = custom_plugins.iter().find(|p| {
        p.id.eq_ignore_ascii_case(trimmed) || p.slug.eq_ignore_ascii_case(bare_slug)
    }) {
        let base_trim = plugin.base.trim();
        let mut pal = if base_trim.eq_ignore_ascii_case("light") {
            LIGHT
        } else if base_trim.is_empty() || base_trim.eq_ignore_ascii_case("dark") {
            DARK
        } else if let Some((_, builtin_pal)) = resolve_builtin_palette(base_trim) {
            builtin_pal
        } else if plugin.is_dark {
            DARK
        } else {
            LIGHT
        };
        pal.is_dark = plugin.is_dark;
        pal.apply_overrides(plugin.colors.iter().map(|(k, &v)| (k.as_str(), v)));
        return (plugin.id.clone(), plugin.name.clone(), pal);
    }

    fallback(fallback_mode.is_dark(system_is_dark))
}

/// Returns the active [`ChatworkPalette`] for Light or Dark mode (preferring the active runtime theme when its dark/light polarity matches).
pub fn palette(is_dark: bool) -> ChatworkPalette {
    if let Ok(guard) = active_theme_lock().read() {
        if let Some((_, active)) = guard.as_ref() {
            if active.is_dark == is_dark {
                return *active;
            }
        }
    }
    if is_dark {
        DARK
    } else {
        LIGHT
    }
}

/// Extracts [`ChatworkPalette`] from the active runtime theme (or falls back to the Iced [`Theme`] polarity).
pub fn palette_from_theme(theme: &Theme) -> ChatworkPalette {
    if let Ok(guard) = active_theme_lock().read() {
        if let Some((_, active)) = guard.as_ref() {
            return *active;
        }
    }
    palette(theme.extended_palette().is_dark)
}

/// Builds the custom Iced [`Theme`] configured with the active theme's name and colors.
pub fn iced_theme(is_dark: bool) -> Theme {
    let p = palette(is_dark);
    let name = active_theme_lock()
        .read()
        .ok()
        .and_then(|g| {
            g.as_ref()
                .filter(|(_, active)| active.is_dark == is_dark)
                .map(|(n, _)| n.clone())
        })
        .unwrap_or_else(|| {
            if is_dark {
                "Chatwork Dark".to_string()
            } else {
                "Chatwork Light".to_string()
            }
        });

    Theme::custom(
        name,
        iced::theme::Palette {
            background: p.timeline_bg,
            text: p.text_primary,
            primary: p.accent_primary,
            success: p.success,
            warning: p.warning,
            danger: p.danger,
        },
    )
}

// =============================================================================
// Typography & Avatar Helpers (Developer / Coding Fonts)
// =============================================================================

pub const FONT_PRESET_CASCADIA_MONO: &str = "cascadia-mono";
pub const FONT_PRESET_CASCADIA_CODE: &str = "cascadia-code";
pub const FONT_PRESET_CONSOLAS: &str = "consolas";
pub const FONT_PRESET_SYSTEM: &str = "system";
pub const FONT_PRESET_CHATWORK_WEB: &str = "chatwork-web";

static ACTIVE_FONT_PRESET: AtomicU8 = AtomicU8::new(0);

fn preset_to_code(preset: &str) -> u8 {
    match preset.trim().to_ascii_lowercase().as_str() {
        "cascadia-code" | "cascadiacode" | "code" => 1,
        "consolas" => 2,
        "system" | "sans" | "default" => 3,
        "chatwork-web" | "chatwork" | "web" | "chatwork web" | "segoe-ui" | "segoe ui"
        | "segoeui" => 4,
        _ => 0,
    }
}

/// Update the active runtime font preset so `font_bold`, `font_semibold`,
/// `font_mono`, and `active_ui_font` stay synchronized with `AppConfig::font_preset`.
#[allow(dead_code)]
pub fn set_active_font_preset(preset: &str) {
    ACTIVE_FONT_PRESET.store(preset_to_code(preset), Ordering::Relaxed);
}

/// Returns the canonical ID of the currently active font preset.
pub fn active_font_preset_id() -> &'static str {
    match ACTIVE_FONT_PRESET.load(Ordering::Relaxed) {
        1 => FONT_PRESET_CASCADIA_CODE,
        2 => FONT_PRESET_CONSOLAS,
        3 => FONT_PRESET_SYSTEM,
        4 => FONT_PRESET_CHATWORK_WEB,
        _ => FONT_PRESET_CASCADIA_MONO,
    }
}

/// Proportional UI font matching live `https://www.chatwork.com/` (`Segoe UI` on Windows,
/// `-apple-system` / San Francisco via `Font::DEFAULT` on macOS, system sans elsewhere).
pub fn web_ui_font() -> Font {
    #[cfg(target_os = "windows")]
    {
        Font::with_name("Segoe UI")
    }
    #[cfg(target_os = "macos")]
    {
        Font::DEFAULT
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Font::DEFAULT
    }
}

/// Returns `true` when the active UI typography is proportional sans-serif
/// (`Chatwork Web` UI mode, `chatwork-web` preset, or `system` sans preset).
pub fn is_proportional_ui_font() -> bool {
    is_chatwork_web_ui_mode()
        || matches!(
            active_font_preset_id(),
            FONT_PRESET_SYSTEM | FONT_PRESET_CHATWORK_WEB
        )
}

/// Default developer/coding UI font for the current platform (`Cascadia Mono` on Windows,
/// `SF Mono` on macOS, `Font::MONOSPACE` elsewhere).
pub fn default_ui_font() -> Font {
    #[cfg(target_os = "windows")]
    {
        Font::with_name("Cascadia Mono")
    }
    #[cfg(target_os = "macos")]
    {
        Font::with_name("SF Mono")
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Font::MONOSPACE
    }
}

/// Resolve an Iced [`Font`] for a named preset (`cascadia-mono`, `cascadia-code`, `consolas`, `system`, `chatwork-web`).
pub fn ui_font_for_preset(preset: &str) -> Font {
    match preset.trim().to_ascii_lowercase().as_str() {
        "cascadia-code" | "cascadiacode" | "code" => {
            #[cfg(target_os = "windows")]
            {
                Font::with_name("Cascadia Code")
            }
            #[cfg(target_os = "macos")]
            {
                Font::with_name("Menlo")
            }
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            {
                Font::MONOSPACE
            }
        }
        "consolas" => {
            #[cfg(target_os = "windows")]
            {
                Font::with_name("Consolas")
            }
            #[cfg(target_os = "macos")]
            {
                Font::with_name("Menlo")
            }
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            {
                Font::MONOSPACE
            }
        }
        "system" | "sans" | "default" => Font::DEFAULT,
        "chatwork-web" | "chatwork" | "web" | "chatwork web" | "segoe-ui" | "segoe ui"
        | "segoeui" => web_ui_font(),
        _ => default_ui_font(),
    }
}

/// Active UI regular font (returns [`web_ui_font()`] in Chatwork Web 100% UI mode to match
/// live `www.chatwork.com`, otherwise uses the configured `font_preset`).
pub fn active_ui_font() -> Font {
    if is_chatwork_web_ui_mode() {
        web_ui_font()
    } else {
        ui_font_for_preset(active_font_preset_id())
    }
}

/// Bold UI font matching the active coding/UI font preset.
pub fn font_bold() -> Font {
    Font {
        weight: font::Weight::Bold,
        ..active_ui_font()
    }
}

/// Semibold UI font matching the active coding/UI font preset.
pub fn font_semibold() -> Font {
    Font {
        weight: font::Weight::Semibold,
        ..active_ui_font()
    }
}

/// Monospace coding font for `[code]` blocks, shortcuts, and raw BBCode inspection.
pub fn font_mono() -> Font {
    if is_proportional_ui_font() {
        #[cfg(target_os = "windows")]
        {
            Font::with_name("Consolas")
        }
        #[cfg(target_os = "macos")]
        {
            Font::with_name("Menlo")
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            Font::MONOSPACE
        }
    } else {
        active_ui_font()
    }
}

/// Deterministic pleasant avatar background color derived from a numeric ID.
pub fn avatar_color(id: u64) -> Color {
    const SWATCHES: [Color; 10] = [
        hex(0x006A9C),
        hex(0x2E7D32),
        hex(0x6A4C93),
        hex(0xC05621),
        hex(0x1D6F8A),
        hex(0xB83280),
        hex(0x2B6CB0),
        hex(0x8B5E34),
        hex(0x0F766E),
        hex(0xB91C1C),
    ];
    SWATCHES[(id as usize) % SWATCHES.len()]
}

/// Extracts up to 2 uppercase initials from a display name.
pub fn initials(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return "?".to_string();
    }
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.len() >= 2 {
        let first = words[0].chars().next().unwrap_or('?');
        let last = words[words.len() - 1].chars().next().unwrap_or('?');
        format!(
            "{}{}",
            first.to_uppercase(),
            last.to_uppercase()
        )
    } else {
        trimmed
            .chars()
            .take(2)
            .flat_map(|c| c.to_uppercase())
            .collect()
    }
}

// =============================================================================
// Container Styles
// =============================================================================

pub fn header_bar(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.header_bg)),
        text_color: Some(p.header_text),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn sidebar_panel(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.sidebar_bg)),
        text_color: Some(p.text_primary),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Top search/tab/filter header inside the Left Room Sidebar.
/// In Chatwork Web 100% UI mode, renders crisp elevated `#FFFFFF` (`#182D46` dark) over the room list.
pub fn sidebar_header_bar(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    if is_chatwork_web_ui_mode() {
        container::Style {
            background: Some(Background::Color(p.surface_elevated)),
            text_color: Some(p.text_primary),
            border: Border {
                color: p.border_strong,
                width: 0.0,
                radius: Radius::default(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    } else {
        container::Style {
            background: Some(Background::Color(p.sidebar_bg)),
            text_color: Some(p.text_primary),
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn timeline_panel(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.timeline_bg)),
        text_color: Some(p.text_primary),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn room_header_bar(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    let web = is_chatwork_web_ui_mode();
    container::Style {
        background: Some(Background::Color(if web {
            p.surface_elevated
        } else {
            p.timeline_bg
        })),
        text_color: Some(p.text_primary),
        border: Border {
            color: if web {
                p.border_strong
            } else {
                p.border_subtle
            },
            width: 0.0,
            radius: Radius::default(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn room_info_panel(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.room_info_bg)),
        text_color: Some(p.text_primary),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn composer_panel(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.timeline_bg)),
        text_color: Some(p.text_primary),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn card(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    let web = is_chatwork_web_ui_mode();
    container::Style {
        background: Some(Background::Color(p.surface_elevated)),
        text_color: Some(p.text_primary),
        border: Border {
            color: p.border_subtle,
            width: 1.0,
            radius: if web { 4.0.into() } else { 6.0.into() },
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn subtle_card(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    let web = is_chatwork_web_ui_mode();
    container::Style {
        background: Some(Background::Color(p.surface_subtle)),
        text_color: Some(p.text_primary),
        border: Border {
            color: p.border_subtle,
            width: 1.0,
            radius: if web { 4.0.into() } else { 6.0.into() },
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn modal_backdrop(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.backdrop)),
        text_color: Some(p.text_primary),
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn modal_card(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.surface_elevated)),
        text_color: Some(p.text_primary),
        border: Border {
            color: p.border_subtle,
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: Shadow {
            color: p.shadow_color,
            offset: Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
        snap: true,
    }
}

pub fn popover_card(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    let web = is_chatwork_web_ui_mode();
    container::Style {
        background: Some(Background::Color(p.surface_elevated)),
        text_color: Some(p.text_primary),
        border: Border {
            color: p.border_strong,
            width: 1.0,
            radius: if web { 6.0.into() } else { 8.0.into() },
        },
        shadow: Shadow {
            color: p.shadow_color,
            offset: Vector::new(0.0, 4.0),
            blur_radius: 14.0,
        },
        snap: true,
    }
}

pub fn tooltip_box(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    let bg = if p.is_dark {
        hex(0x0B0E12)
    } else {
        hex(0x1E2936)
    };
    container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(contrast_text_for(bg)),
        border: Border {
            color: p.border_subtle,
            width: 1.0,
            radius: 4.0.into(),
        },
        shadow: Shadow {
            color: p.shadow_color,
            offset: Vector::new(0.0, 2.0),
            blur_radius: 6.0,
        },
        snap: true,
    }
}

pub fn hover_action_bar(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    if is_chatwork_web_ui_mode() {
        container::Style {
            background: Some(Background::Color(if p.is_dark {
                hex(0x182D46)
            } else {
                hex(0xFFFFFF)
            })),
            text_color: Some(p.text_primary),
            border: Border {
                color: if p.is_dark {
                    hex(0x2E5190)
                } else {
                    hex(0xCADAF7)
                },
                width: 1.0,
                radius: 3.0.into(),
            },
            shadow: Shadow {
                color: hex_alpha(0x000000, 0.22),
                offset: Vector::new(0.0, 1.0),
                blur_radius: 3.0,
            },
            snap: true,
        }
    } else {
        container::Style {
            background: Some(Background::Color(p.surface_elevated)),
            text_color: Some(p.text_primary),
            border: Border {
                color: p.border_strong,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow {
                color: p.shadow_color,
                offset: Vector::new(0.0, 2.0),
                blur_radius: 8.0,
            },
            snap: true,
        }
    }
}

/// `[info]` container card.
pub fn info_box(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    let web = is_chatwork_web_ui_mode();
    container::Style {
        background: Some(Background::Color(p.info_box_bg)),
        text_color: Some(p.text_primary),
        border: Border {
            color: p.info_box_border,
            width: 1.0,
            radius: if web { 4.0.into() } else { 5.0.into() },
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// `[title]` bar inside `[info]`.
pub fn info_title_bar(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    let web = is_chatwork_web_ui_mode();
    container::Style {
        background: Some(Background::Color(p.info_title_bg)),
        text_color: Some(p.text_primary),
        border: Border {
            color: p.info_box_border,
            width: 0.0,
            radius: border::top(if web { 3.0 } else { 4.0 }),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// `[code]` monospace card.
pub fn code_block(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    let web = is_chatwork_web_ui_mode();
    container::Style {
        background: Some(Background::Color(p.code_bg)),
        text_color: Some(p.text_primary),
        border: Border {
            color: p.code_border,
            width: 1.0,
            radius: if web { 4.0.into() } else { 5.0.into() },
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// `[qt]` quote card background (flat transparent stripe layout in Chatwork Web 100% UI mode).
pub fn quote_block(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    if is_chatwork_web_ui_mode() {
        container::Style {
            background: None,
            text_color: Some(p.text_primary),
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        }
    } else {
        container::Style {
            background: Some(Background::Color(p.quote_bg)),
            text_color: Some(p.text_primary),
            border: Border {
                color: p.border_subtle,
                width: 1.0,
                radius: 4.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Left vertical accent strip for `[qt]` quotes.
pub fn quote_accent_bar(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.quote_border)),
        text_color: None,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 2.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Inline translation block below a message.
pub fn translation_box(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.translation_bg)),
        text_color: Some(p.text_primary),
        border: Border {
            color: p.translation_border,
            width: 1.0,
            radius: 5.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Top status banner when Full-Page Translation is active.
pub fn translation_banner(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.translation_bg)),
        text_color: Some(p.text_primary),
        border: Border {
            color: p.translation_border,
            width: 1.0,
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// THK Quick Leave card in Room Info.
pub fn quick_leave_card(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.quick_leave_bg)),
        text_color: Some(p.text_primary),
        border: Border {
            color: p.quick_leave_border,
            width: 1.0,
            radius: 6.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Composer edit-mode banner.
pub fn edit_banner(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.edit_banner_bg)),
        text_color: Some(p.text_primary),
        border: Border {
            color: p.warning,
            width: 1.0,
            radius: 4.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Green `[To:...]` / `[toall]` badge pill.
pub fn to_pill(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.tag_to_bg)),
        text_color: Some(p.tag_to_fg),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 3.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Blue `[rp]` reply badge pill.
pub fn reply_pill(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.tag_reply_bg)),
        text_color: Some(p.tag_reply_fg),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 3.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Blue unread count pill (`#1B66BD` / `#256FE0`).
pub fn unread_badge(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.badge_unread)),
        text_color: Some(contrast_text_for(p.badge_unread)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Red TO / mention badge pill (`#CF2B2B` / `#D93832`).
pub fn mention_badge(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.badge_mention)),
        text_color: Some(contrast_text_for(p.badge_mention)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Neutral count pill (folder room count, role badge, etc.).
pub fn muted_badge(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.surface_subtle)),
        text_color: Some(p.text_secondary),
        border: Border {
            color: p.border_subtle,
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Danger / error banner container.
pub fn danger_banner(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.danger_soft)),
        text_color: Some(p.danger),
        border: Border {
            color: p.danger,
            width: 1.0,
            radius: 6.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// High-contrast `(background, text_fg, close_fg)` tuple for floating toast notifications.
/// Ensures toasts always pop crisply over both Light and Dark canvases (`text_fg >= 5.5:1`,
/// `close_fg >= 4.5:1`) without ever inheriting light-mode dark ink.
pub fn toast_colors(p: &ChatworkPalette, is_error: bool) -> (Color, Color, Color) {
    if is_error {
        let bg = if contrast_ratio(color_to_rgba(p.danger), color_to_rgba(Color::WHITE)) >= 5.5 {
            p.danger
        } else {
            hex(0xB91C1C)
        };
        let close_fg =
            if contrast_ratio(color_to_rgba(hex(0xFEE2E2)), color_to_rgba(bg)) >= 4.5 {
                hex(0xFEE2E2)
            } else {
                Color::WHITE
            };
        (bg, Color::WHITE, close_fg)
    } else {
        let bg = if p.is_dark {
            hex(0x243447)
        } else {
            hex(0x1A2533)
        };
        (bg, Color::WHITE, hex(0xCBD5E1))
    }
}

/// Floating toast notification container.
pub fn toast_card(is_error: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme: &Theme| {
        let p = palette_from_theme(theme);
        let (bg, text_fg, _) = toast_colors(&p, is_error);
        let border_color = if is_error {
            hex_alpha(0xFFFFFF, 0.22)
        } else if p.is_dark {
            hex_alpha(0xFFFFFF, 0.16)
        } else {
            hex_alpha(0xFFFFFF, 0.12)
        };
        container::Style {
            background: Some(Background::Color(bg)),
            text_color: Some(text_fg),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 8.0.into(),
            },
            shadow: Shadow {
                color: hex_alpha(0x000000, if p.is_dark { 0.45 } else { 0.24 }),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 14.0,
            },
            snap: true,
        }
    }
}

/// High-contrast close `×` button style tailored for floating toast notifications.
#[allow(dead_code)]
pub fn toast_close_button(is_error: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let p = palette_from_theme(theme);
        let (_, _, close_fg) = toast_colors(&p, is_error);
        let (bg, fg) = match status {
            button::Status::Hovered | button::Status::Pressed => {
                (Some(Background::Color(hex_alpha(0xFFFFFF, 0.14))), Color::WHITE)
            }
            _ => (None, close_fg),
        };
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

/// Circular avatar placeholder container style.
pub fn avatar_circle(bg: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(contrast_text_for(bg)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Date divider pill in timeline.
pub fn date_divider_pill(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.surface_subtle)),
        text_color: Some(p.text_secondary),
        border: Border {
            color: p.border_subtle,
            width: 1.0,
            radius: 12.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Timeline message row background style based on mention/highlight/hover state.
#[allow(dead_code)]
pub fn message_row(
    is_mention: bool,
    is_highlighted: bool,
    is_hovered: bool,
) -> impl Fn(&Theme) -> container::Style {
    move |theme: &Theme| {
        let p = palette_from_theme(theme);
        if is_chatwork_web_ui_mode() {
            let hover_border = if p.is_dark {
                hex(0x2E5190)
            } else {
                hex(0xCADAF7)
            };
            let (bg, border_color) = if is_highlighted {
                (
                    Some(Background::Color(p.timeline_highlight_bg)),
                    if is_hovered {
                        hover_border
                    } else {
                        Color::TRANSPARENT
                    },
                )
            } else if is_mention && is_hovered {
                (
                    Some(Background::Color(if p.is_dark {
                        hex(0x023B3C)
                    } else {
                        hex(0xEFFBF8)
                    })),
                    hover_border,
                )
            } else if is_mention {
                (
                    Some(Background::Color(if p.is_dark {
                        hex(0x013738)
                    } else {
                        hex(0xE4F6F3)
                    })),
                    Color::TRANSPARENT,
                )
            } else if is_hovered {
                (
                    Some(Background::Color(if p.is_dark {
                        hex(0x18283B)
                    } else {
                        hex(0xFFFFFF)
                    })),
                    hover_border,
                )
            } else {
                (None, Color::TRANSPARENT)
            };
            return container::Style {
                background: bg,
                text_color: Some(p.text_primary),
                border: Border {
                    color: border_color,
                    width: 1.0,
                    radius: 4.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            };
        }

        let bg = if is_highlighted {
            Some(Background::Color(p.timeline_highlight_bg))
        } else if is_mention {
            Some(Background::Color(p.timeline_mention_bg))
        } else if is_hovered {
            Some(Background::Color(p.timeline_msg_hover))
        } else {
            None
        };
        container::Style {
            background: bg,
            text_color: Some(p.text_primary),
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Right-aligned self message bubble (subtle Chatwork blue tint in Light & Dark mode).
#[allow(dead_code)]
pub fn message_bubble_self(is_highlighted: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme: &Theme| {
        let p = palette_from_theme(theme);
        let (bg, border_color) = if is_highlighted {
            (p.timeline_highlight_bg, p.warning)
        } else if p.is_dark {
            (hex(0x1A3147), hex(0x2B4E6E))
        } else {
            (hex(0xE6F2FA), hex(0xB8D9EE))
        };
        container::Style {
            background: Some(Background::Color(bg)),
            text_color: Some(p.text_primary),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: Radius {
                    top_left: 10.0,
                    top_right: 3.0,
                    bottom_right: 10.0,
                    bottom_left: 10.0,
                },
            },
            shadow: Shadow {
                color: if p.is_dark {
                    hex_alpha(0x000000, 0.22)
                } else {
                    hex_alpha(0x13202F, 0.05)
                },
                offset: Vector::new(0.0, 1.0),
                blur_radius: 3.0,
            },
            snap: true,
        }
    }
}

/// Left-aligned message bubble for other senders (white/surface card, green tint when mentioning me).
#[allow(dead_code)]
pub fn message_bubble_other(
    is_mention: bool,
    is_highlighted: bool,
) -> impl Fn(&Theme) -> container::Style {
    move |theme: &Theme| {
        let p = palette_from_theme(theme);
        let (bg, border_color) = if is_highlighted {
            (p.timeline_highlight_bg, p.warning)
        } else if is_mention {
            let bdr = if p.is_dark {
                hex(0x2E5C40)
            } else {
                hex(0xB2DFC0)
            };
            (p.timeline_mention_bg, bdr)
        } else if p.is_dark {
            (hex(0x1E242B), p.border_subtle)
        } else {
            (hex(0xF8FAFC), p.border_subtle)
        };
        container::Style {
            background: Some(Background::Color(bg)),
            text_color: Some(p.text_primary),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: Radius {
                    top_left: 3.0,
                    top_right: 10.0,
                    bottom_right: 10.0,
                    bottom_left: 10.0,
                },
            },
            shadow: Shadow {
                color: if p.is_dark {
                    hex_alpha(0x000000, 0.22)
                } else {
                    hex_alpha(0x13202F, 0.05)
                },
                offset: Vector::new(0.0, 1.0),
                blur_radius: 3.0,
            },
            snap: true,
        }
    }
}

/// Subtle 1px vertical branch guide line inside the THK Multi-Level Folder Tree.
#[allow(dead_code)]
pub fn folder_tree_guide(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(if p.is_dark {
            hex(0x323A45)
        } else {
            hex(0xCDD4DC)
        })),
        text_color: None,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Placeholder / loading card for inline media thumbnails while fetching.
#[allow(dead_code)]
pub fn media_placeholder(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.surface_subtle)),
        text_color: Some(p.text_secondary),
        border: Border {
            color: p.border_subtle,
            width: 1.0,
            radius: 6.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Resizer handle bar between columns.
pub fn splitter_handle(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    container::Style {
        background: Some(Background::Color(p.border_subtle)),
        text_color: None,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

// =============================================================================
// Button Styles
// =============================================================================

pub fn primary_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = palette_from_theme(theme);
    let web = is_chatwork_web_ui_mode();
    let bg = match status {
        button::Status::Active => p.accent_primary,
        button::Status::Hovered | button::Status::Pressed => p.accent_hover,
        button::Status::Disabled => p.border_strong,
    };
    let fg = if status == button::Status::Disabled
        || contrast_ratio(color_to_rgba(p.text_on_accent), color_to_rgba(bg)) < 4.5
    {
        contrast_text_for(bg)
    } else {
        p.text_on_accent
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: fg,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: if web { 2.0.into() } else { 5.0.into() },
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn secondary_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = palette_from_theme(theme);
    if is_chatwork_web_ui_mode() {
        let bg = match status {
            button::Status::Active => {
                if p.is_dark {
                    hex(0x182D46)
                } else {
                    hex(0xF8FAFC)
                }
            }
            button::Status::Hovered | button::Status::Pressed => {
                if p.is_dark {
                    hex(0x1F3552)
                } else {
                    hex(0xFFFFFF)
                }
            }
            button::Status::Disabled => p.surface_subtle,
        };
        return button::Style {
            background: Some(Background::Color(bg)),
            text_color: if status == button::Status::Disabled {
                p.text_muted
            } else {
                p.text_primary
            },
            border: Border {
                color: if p.is_dark {
                    hex(0x36506E)
                } else {
                    hex(0x8BA0B9)
                },
                width: 1.0,
                radius: 2.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        };
    }

    let bg = match status {
        button::Status::Active => p.surface_elevated,
        button::Status::Hovered | button::Status::Pressed => p.surface_hover,
        button::Status::Disabled => p.surface_subtle,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: if status == button::Status::Disabled {
            p.text_muted
        } else {
            p.text_primary
        },
        border: Border {
            color: p.border_strong,
            width: 1.0,
            radius: 5.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn danger_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = palette_from_theme(theme);
    let (bg, fg) = match status {
        button::Status::Active => (p.danger, contrast_text_for(p.danger)),
        button::Status::Hovered | button::Status::Pressed => (hex(0xB91C1C), Color::WHITE),
        button::Status::Disabled => (p.danger_soft, p.text_muted),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: fg,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 5.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn ghost_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = palette_from_theme(theme);
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => Some(Background::Color(p.surface_hover)),
        _ => None,
    };
    button::Style {
        background: bg,
        text_color: if status == button::Status::Disabled {
            p.text_muted
        } else {
            p.text_primary
        },
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 4.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn header_icon_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = palette_from_theme(theme);
    let bg = match status {
        button::Status::Hovered => Some(Background::Color(p.header_item_hover)),
        button::Status::Pressed => Some(Background::Color(p.header_item_active)),
        _ => None,
    };
    button::Style {
        background: bg,
        text_color: p.header_text,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 5.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn header_active_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = palette_from_theme(theme);
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => p.header_item_active,
        _ => p.header_item_hover,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: p.header_text,
        border: Border {
            color: p.accent_primary,
            width: 1.0,
            radius: 5.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

#[allow(dead_code)]
pub fn sidebar_room_button(is_active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    sidebar_room_button_styled(is_active, false, false)
}

/// Sidebar room button with priority unread & mention background tinting.
pub fn sidebar_room_button_styled(
    is_active: bool,
    has_unread: bool,
    has_mention: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let p = palette_from_theme(theme);
        if is_chatwork_web_ui_mode() {
            let (bg, border_color, text_color) = if is_active {
                (
                    Some(Background::Color(if p.is_dark {
                        hex(0x09275A)
                    } else {
                        hex_alpha(0xCCDFF5, 0.5)
                    })),
                    if p.is_dark {
                        hex(0x78A7FF)
                    } else {
                        hex(0x2E508E)
                    },
                    if p.is_dark {
                        hex(0xFFFFFF)
                    } else {
                        hex(0x000000)
                    },
                )
            } else {
                let bg = match status {
                    button::Status::Pressed => Some(Background::Color(if p.is_dark {
                        hex(0x1F3552)
                    } else {
                        hex(0xD2DBE5)
                    })),
                    button::Status::Hovered => Some(Background::Color(if p.is_dark {
                        hex(0x16273B)
                    } else {
                        hex(0xFFFFFF)
                    })),
                    _ => None,
                };
                (bg, Color::TRANSPARENT, p.text_primary)
            };
            return button::Style {
                background: bg,
                text_color,
                border: Border {
                    color: border_color,
                    width: 1.0,
                    radius: 3.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            };
        }

        let bg = if is_active {
            Some(Background::Color(p.sidebar_item_active))
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => {
                    Some(Background::Color(p.sidebar_item_hover))
                }
                _ if has_mention => Some(Background::Color(if p.is_dark {
                    hex_alpha(0xDC2626, 0.15)
                } else {
                    hex_alpha(0xDC2626, 0.08)
                })),
                _ if has_unread => Some(Background::Color(if p.is_dark {
                    hex_alpha(0x006A9C, 0.14)
                } else {
                    hex_alpha(0x006A9C, 0.07)
                })),
                _ => None,
            }
        };
        button::Style {
            background: bg,
            text_color: p.text_primary,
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

#[allow(dead_code)]
pub fn folder_row_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = palette_from_theme(theme);
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => p.sidebar_item_hover,
        _ => p.sidebar_folder_bg,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: p.text_primary,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 4.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn filter_pill_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let p = palette_from_theme(theme);
        let (bg, fg, border_color) = if active {
            (
                p.accent_primary,
                contrast_text_for(p.accent_primary),
                p.accent_primary,
            )
        } else {
            let bg = match status {
                button::Status::Hovered | button::Status::Pressed => p.sidebar_item_hover,
                _ => p.surface_subtle,
            };
            (bg, p.text_primary, p.border_subtle)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 12.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn toolbar_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let p = palette_from_theme(theme);
        let active_fg = readable_accent_fg(&p, p.accent_soft);
        let (bg, fg) = if active {
            (Some(Background::Color(p.accent_soft)), active_fg)
        } else {
            let bg = match status {
                button::Status::Hovered | button::Status::Pressed => {
                    Some(Background::Color(p.surface_hover))
                }
                _ => None,
            };
            (bg, p.text_secondary)
        };
        button::Style {
            background: bg,
            text_color: fg,
            border: Border {
                color: if active {
                    active_fg
                } else {
                    Color::TRANSPARENT
                },
                width: if active { 1.0 } else { 0.0 },
                radius: 4.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn hover_action_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = palette_from_theme(theme);
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => {
            Some(Background::Color(p.surface_hover))
        }
        _ => None,
    };
    button::Style {
        background: bg,
        text_color: p.text_secondary,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 4.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn reaction_pill_button(reacted: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let p = palette_from_theme(theme);
        let web = is_chatwork_web_ui_mode();
        let (bg, border_color, fg) = if reacted {
            let active_fg = if web && !p.is_dark {
                hex(0x2E5190)
            } else {
                readable_accent_fg(&p, p.reaction_active_bg)
            };
            (
                p.reaction_active_bg,
                if web && !p.is_dark {
                    hex(0x2E5190)
                } else if p.is_dark {
                    active_fg
                } else {
                    p.reaction_active_border
                },
                active_fg,
            )
        } else {
            let bg = match status {
                button::Status::Hovered | button::Status::Pressed => p.surface_hover,
                _ => p.reaction_bg,
            };
            let inactive_border = if web {
                if p.is_dark {
                    p.border_strong
                } else {
                    hex(0x8BA0B9)
                }
            } else {
                p.border_subtle
            };
            (bg, inactive_border, p.text_primary)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 12.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn link_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = palette_from_theme(theme);
    let base_fg = readable_accent_fg(&p, p.timeline_bg);
    let fg = match status {
        button::Status::Hovered | button::Status::Pressed => {
            let min_r = if p.is_dark { 5.0 } else { 4.5 };
            if contrast_ratio(color_to_rgba(p.accent_hover), color_to_rgba(p.timeline_bg)) >= min_r
            {
                p.accent_hover
            } else if p.is_dark {
                p.text_primary
            } else {
                base_fg
            }
        }
        _ => base_fg,
    };
    button::Style {
        background: None,
        text_color: fg,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

#[allow(dead_code)]
pub fn reply_pill_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = palette_from_theme(theme);
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => p.accent_soft,
        _ => p.tag_reply_bg,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: p.tag_reply_fg,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 3.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn mention_item_button(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let p = palette_from_theme(theme);
        let bg = if selected {
            Some(Background::Color(p.sidebar_item_active))
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            Some(Background::Color(p.surface_hover))
        } else {
            None
        };
        button::Style {
            background: bg,
            text_color: p.text_primary,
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

// =============================================================================
// TextInput & TextEditor Styles
// =============================================================================

pub fn header_search_input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let p = palette_from_theme(theme);
    let web = is_chatwork_web_ui_mode();
    let border_color = if web {
        match status {
            text_input::Status::Focused { .. } => hex(0x78A7FF),
            text_input::Status::Hovered => hex(0x4E6D91),
            _ => hex(0x36506E),
        }
    } else {
        match status {
            text_input::Status::Focused { .. } => p.accent_primary,
            text_input::Status::Hovered => hex_alpha(0xFFFFFF, 0.30),
            _ => hex_alpha(0xFFFFFF, 0.18),
        }
    };
    text_input::Style {
        background: Background::Color(p.header_input_bg),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: if web { 4.0.into() } else { 6.0.into() },
        },
        icon: p.header_text_muted,
        placeholder: p.header_text_muted,
        value: p.header_text,
        selection: p.accent_soft,
    }
}

pub fn search_input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let p = palette_from_theme(theme);
    let web = is_chatwork_web_ui_mode();
    let border_color = if web {
        match status {
            text_input::Status::Focused { .. } => {
                if p.is_dark {
                    p.accent_primary
                } else {
                    hex(0x2E5190)
                }
            }
            text_input::Status::Hovered => p.border_strong,
            _ => p.border_strong,
        }
    } else {
        match status {
            text_input::Status::Focused { .. } => p.accent_primary,
            text_input::Status::Hovered => p.border_strong,
            _ => p.border_subtle,
        }
    };
    text_input::Style {
        background: Background::Color(p.surface_elevated),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: if web { 4.0.into() } else { 5.0.into() },
        },
        icon: p.text_muted,
        placeholder: p.text_muted,
        value: p.text_primary,
        selection: p.accent_soft,
    }
}

pub fn form_input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    search_input(theme, status)
}

pub fn composer_editor(theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let p = palette_from_theme(theme);
    if is_chatwork_web_ui_mode() {
        let border_color = match status {
            text_editor::Status::Focused { .. } => {
                if p.is_dark {
                    hex(0x78A7FF)
                } else {
                    hex(0x2A477F)
                }
            }
            _ => {
                if p.is_dark {
                    hex(0x36506E)
                } else {
                    hex(0xA9BACE)
                }
            }
        };
        return text_editor::Style {
            background: Background::Color(if p.is_dark {
                hex(0x182D46)
            } else {
                hex(0xFFFFFF)
            }),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 2.0.into(),
            },
            placeholder: p.text_muted,
            value: p.text_primary,
            selection: p.accent_soft,
        };
    }

    let border_color = match status {
        text_editor::Status::Focused { .. } => p.accent_primary,
        text_editor::Status::Hovered => p.border_strong,
        _ => p.border_subtle,
    };
    text_editor::Style {
        background: Background::Color(p.surface_elevated),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 5.0.into(),
        },
        placeholder: p.text_muted,
        value: p.text_primary,
        selection: p.accent_soft,
    }
}

pub fn description_editor(theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    composer_editor(theme, status)
}

// =============================================================================
// Scrollable, Rule, PickList, Menu, Checkbox, ProgressBar, SVG Styles
// =============================================================================

/// Clean slim vertical scrollbar configuration matching Web Chatwork density.
pub fn thin_scrollbar() -> scrollable::Direction {
    scrollable::Direction::Vertical(
        scrollable::Scrollbar::new()
            .width(6)
            .margin(1)
            .scroller_width(6),
    )
}

/// Clean slim vertical scrollbar anchored to bottom (for chat timelines).
pub fn thin_scrollbar_bottom() -> scrollable::Direction {
    scrollable::Direction::Vertical(
        scrollable::Scrollbar::new()
            .width(6)
            .margin(1)
            .scroller_width(6)
            .anchor(scrollable::Anchor::End),
    )
}

pub fn thin_scrollable(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let p = palette_from_theme(theme);
    let (v_thumb, h_thumb) = match status {
        scrollable::Status::Hovered {
            is_vertical_scrollbar_hovered,
            is_horizontal_scrollbar_hovered,
            ..
        } => (
            if is_vertical_scrollbar_hovered {
                p.scrollbar_thumb_hover
            } else {
                p.scrollbar_thumb
            },
            if is_horizontal_scrollbar_hovered {
                p.scrollbar_thumb_hover
            } else {
                p.scrollbar_thumb
            },
        ),
        scrollable::Status::Dragged {
            is_vertical_scrollbar_dragged,
            is_horizontal_scrollbar_dragged,
            ..
        } => (
            if is_vertical_scrollbar_dragged {
                p.scrollbar_thumb_hover
            } else {
                p.scrollbar_thumb
            },
            if is_horizontal_scrollbar_dragged {
                p.scrollbar_thumb_hover
            } else {
                p.scrollbar_thumb
            },
        ),
        scrollable::Status::Active { .. } => (p.scrollbar_thumb, p.scrollbar_thumb),
    };

    let rail = |thumb: Color| scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: Background::Color(thumb),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 4.0.into(),
            },
        },
    };

    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail(v_thumb),
        horizontal_rail: rail(h_thumb),
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: Background::Color(p.surface_elevated),
            border: Border {
                color: p.border_subtle,
                width: 1.0,
                radius: 999.0.into(),
            },
            shadow: Shadow::default(),
            icon: p.text_secondary,
        },
    }
}

pub fn subtle_rule(theme: &Theme) -> rule::Style {
    let p = palette_from_theme(theme);
    rule::Style {
        color: p.border_subtle,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

pub fn hr_rule(theme: &Theme) -> rule::Style {
    let p = palette_from_theme(theme);
    rule::Style {
        color: p.border_strong,
        radius: 1.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

pub fn unread_rule(theme: &Theme) -> rule::Style {
    let p = palette_from_theme(theme);
    rule::Style {
        color: p.unread_divider,
        radius: 1.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

pub fn chatwork_pick_list(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let p = palette_from_theme(theme);
    let border_color = match status {
        pick_list::Status::Opened { .. } => p.accent_primary,
        pick_list::Status::Hovered => p.border_strong,
        pick_list::Status::Active => p.border_subtle,
    };
    pick_list::Style {
        text_color: p.text_primary,
        placeholder_color: p.text_muted,
        handle_color: p.text_secondary,
        background: Background::Color(p.surface_elevated),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 5.0.into(),
        },
    }
}

pub fn chatwork_menu(theme: &Theme) -> menu::Style {
    let p = palette_from_theme(theme);
    menu::Style {
        background: Background::Color(p.surface_elevated),
        border: Border {
            color: p.border_strong,
            width: 1.0,
            radius: 6.0.into(),
        },
        text_color: p.text_primary,
        selected_text_color: p.text_on_accent,
        selected_background: Background::Color(p.accent_primary),
        shadow: Shadow {
            color: p.shadow_color,
            offset: Vector::new(0.0, 4.0),
            blur_radius: 12.0,
        },
    }
}

pub fn chatwork_checkbox(theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let p = palette_from_theme(theme);
    let (is_checked, is_hovered) = match status {
        checkbox::Status::Active { is_checked } => (is_checked, false),
        checkbox::Status::Hovered { is_checked } => (is_checked, true),
        checkbox::Status::Disabled { is_checked } => (is_checked, false),
    };
    checkbox::Style {
        background: Background::Color(if is_checked {
            p.accent_primary
        } else {
            p.surface_elevated
        }),
        icon_color: contrast_text_for(p.accent_primary),
        border: Border {
            color: if is_checked || is_hovered {
                p.accent_primary
            } else {
                p.border_strong
            },
            width: 1.5,
            radius: 3.0.into(),
        },
        text_color: Some(p.text_primary),
    }
}

pub fn chatwork_progress_bar(theme: &Theme) -> progress_bar::Style {
    let p = palette_from_theme(theme);
    progress_bar::Style {
        background: Background::Color(p.surface_subtle),
        bar: Background::Color(p.accent_primary),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 4.0.into(),
        },
    }
}

/// Colors a monochrome SVG icon with `color`.
pub fn svg_colored(color: Color) -> impl Fn(&Theme, svg::Status) -> svg::Style {
    move |_theme: &Theme, _status: svg::Status| svg::Style { color: Some(color) }
}

/// Accent pill badge for AI Assistant labels, models, and provider chips.
#[allow(dead_code)]
pub fn ai_badge(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    let (bg, fg, border) = if p.is_dark {
        (hex(0x2A1F47), hex(0xC4B5FD), hex(0x5B3BA8))
    } else {
        (hex(0xEFE8FF), hex(0x5B21B6), hex(0xC4B5FD))
    };
    container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(fg),
        border: Border {
            color: border,
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Elevated AI Assistant card surface in Light & Dark modes.
#[allow(dead_code)]
pub fn ai_card(theme: &Theme) -> container::Style {
    let p = palette_from_theme(theme);
    let (bg, border) = if p.is_dark {
        (hex(0x1C1929), hex(0x3D3163))
    } else {
        (hex(0xFAF8FF), hex(0xD8CCF8))
    };
    container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(p.text_primary),
        border: Border {
            color: border,
            width: 1.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Interactive day cell button for the My Tasks Calendar view.
#[allow(dead_code)]
pub fn calendar_day_button(
    is_today: bool,
    is_selected: bool,
    in_month: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme: &Theme, status: button::Status| {
        let p = palette_from_theme(theme);
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);

        let bg = if is_selected {
            p.accent_soft
        } else if hovered {
            if in_month {
                p.surface_hover
            } else {
                p.surface_subtle
            }
        } else if in_month {
            p.surface_elevated
        } else if p.is_dark {
            hex(0x171B20)
        } else {
            hex(0xF5F7FA)
        };

        let (border_color, border_width) = if is_selected {
            (p.accent_primary, 1.5)
        } else if is_today {
            (p.accent_primary, 1.25)
        } else if hovered {
            (p.border_strong, 1.0)
        } else if in_month {
            (p.border_subtle, 1.0)
        } else {
            (
                if p.is_dark {
                    hex(0x232830)
                } else {
                    hex(0xE8ECF0)
                },
                1.0,
            )
        };

        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if is_selected || is_today {
                p.text_primary
            } else if in_month {
                p.text_primary
            } else {
                p.text_muted
            },
            border: Border {
                color: border_color,
                width: border_width,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Serialize tests that mutate process-global runtime theme / font / Web UI mode flags.
    static RUNTIME_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn resolves_coding_and_system_font_presets() {
        let _guard = RUNTIME_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_chatwork_web_ui_mode(false);

        assert_eq!(ui_font_for_preset("system"), Font::DEFAULT);
        assert_eq!(ui_font_for_preset(FONT_PRESET_CHATWORK_WEB), web_ui_font());
        assert_eq!(ui_font_for_preset("Segoe UI"), web_ui_font());
        assert_eq!(ui_font_for_preset("web"), web_ui_font());
        assert_eq!(ui_font_for_preset("cascadia-mono"), default_ui_font());
        assert_eq!(ui_font_for_preset("unknown-preset"), default_ui_font());

        #[cfg(target_os = "windows")]
        {
            assert_eq!(web_ui_font(), Font::with_name("Segoe UI"));
            assert_eq!(default_ui_font(), Font::with_name("Cascadia Mono"));
            assert_eq!(
                ui_font_for_preset("cascadia-code"),
                Font::with_name("Cascadia Code")
            );
            assert_eq!(ui_font_for_preset("consolas"), Font::with_name("Consolas"));
        }

        #[cfg(target_os = "macos")]
        {
            assert_eq!(web_ui_font(), Font::DEFAULT);
        }

        // Bold & semibold preserve the active font family and set expected weights
        set_active_font_preset("cascadia-mono");
        assert!(!is_proportional_ui_font());
        assert_eq!(font_bold().family, default_ui_font().family);
        assert_eq!(font_bold().weight, font::Weight::Bold);
        assert_eq!(font_semibold().weight, font::Weight::Semibold);
        assert_eq!(font_mono().family, default_ui_font().family);

        // Chatwork Web font preset enables proportional UI typography while keeping monospace code font
        set_active_font_preset(FONT_PRESET_CHATWORK_WEB);
        assert_eq!(active_font_preset_id(), FONT_PRESET_CHATWORK_WEB);
        assert!(is_proportional_ui_font());
        assert_eq!(active_ui_font(), web_ui_font());
        assert_eq!(font_bold().family, web_ui_font().family);
        assert_eq!(font_semibold().family, web_ui_font().family);
        assert_ne!(font_mono(), web_ui_font());

        // System sans preset is also proportional
        set_active_font_preset(FONT_PRESET_SYSTEM);
        assert!(is_proportional_ui_font());
        assert_eq!(active_ui_font(), Font::DEFAULT);
        assert_ne!(font_mono(), Font::DEFAULT);

        set_active_font_preset(FONT_PRESET_CASCADIA_MONO);
    }

    #[test]
    fn all_58_palette_tokens_roundtrip_through_hex_map_and_apply_token_rgba() {
        let dark_map = DARK.to_hex_map();
        assert_eq!(dark_map.len(), 58);

        let mut rebuilt = LIGHT;
        rebuilt.is_dark = true;
        for (key, hex_val) in &dark_map {
            let rgba = crate::domain::themes::parse_hex_color(hex_val)
                .expect("exported hex token must parse");
            assert!(
                rebuilt.apply_token_rgba(key, rgba),
                "unknown palette token key: {key}"
            );
        }
        assert!(!rebuilt.apply_token_rgba("nonexistent_token", [0.0, 0.0, 0.0, 1.0]));
        assert_eq!(rebuilt.to_hex_map(), dark_map);
    }

    #[test]
    fn resolves_all_builtin_themes_and_custom_plugin_overrides() {
        let builtins = crate::domain::themes::builtin_themes();
        assert_eq!(builtins.len(), 12);
        for spec in builtins {
            let (id, name, pal) = resolve_theme_palette(spec.id, ThemeMode::System, false, &[]);
            assert_eq!(id, spec.id);
            assert_eq!(name, spec.name);
            assert_eq!(pal.is_dark, spec.is_dark);
        }
        assert!(resolve_builtin_palette("chatwork-web-100").is_some());
        assert!(resolve_builtin_palette("chatwork-web-dark-100").is_some());

        // Custom plugin extending "tokyo-night" with partial accent + timeline overrides
        let raw_plugin = r##"{
            "schema_version": 1,
            "id": "tokyo-neon",
            "name": "Tokyo Neon",
            "base": "tokyo-night",
            "colors": {
                "accent_primary": "#FF00AA",
                "timeline_bg": "#10121E"
            }
        }"##;
        let plugin = crate::domain::themes::parse_theme_plugin_json(
            raw_plugin,
            Some("tokyo-neon"),
            std::path::PathBuf::from("tokyo-neon.json"),
        )
        .expect("valid custom plugin");
        assert_eq!(plugin.id, "plugin:tokyo-neon");

        let (eff_id, disp_name, pal) =
            resolve_theme_palette("plugin:tokyo-neon", ThemeMode::Light, false, &[plugin.clone()]);
        assert_eq!(eff_id, "plugin:tokyo-neon");
        assert_eq!(disp_name, "Tokyo Neon");
        assert!(pal.is_dark);
        assert_eq!(pal.accent_primary, hex(0xFF00AA));
        assert_eq!(pal.timeline_bg, hex(0x10121E));
        // Unoverridden tokens inherit cleanly from "tokyo-night" base (not default DARK!)
        let (_, tokyo) = resolve_builtin_palette("tokyo-night").unwrap();
        assert_eq!(pal.header_bg, tokyo.header_bg);
        assert_eq!(pal.sidebar_bg, tokyo.sidebar_bg);

        // Missing/deleted plugin falls back gracefully to legacy theme_mode
        let (fb_id, _, fb_pal) =
            resolve_theme_palette("plugin:deleted-theme", ThemeMode::Light, true, &[plugin]);
        assert_eq!(fb_id, CHATWORK_LIGHT_ID);
        assert!(!fb_pal.is_dark);

        // Runtime active theme store roundtrip + reset isolation
        let _guard = RUNTIME_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_active_theme("Tokyo Night", tokyo);
        assert_eq!(active_theme_name().as_deref(), Some("Tokyo Night"));
        assert!(!is_chatwork_web_ui_mode());
        assert_eq!(palette(true), tokyo);
        assert_eq!(palette(false), LIGHT);
        reset_active_theme();
        assert_eq!(active_theme_name(), None);
        assert!(!is_chatwork_web_ui_mode());
        assert_eq!(palette(true), DARK);
    }

    #[test]
    fn web_ui_mode_toggles_cleanly_for_web_themes_and_switches_typography_to_system_sans() {
        let _guard = RUNTIME_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_active_theme();
        set_active_font_preset("cascadia-mono");

        // Built-in detection
        assert!(theme_id_uses_web_ui("chatwork-web-100", &[]));
        assert!(theme_id_uses_web_ui("CHATWORK-WEB-DARK-100", &[]));
        assert!(!theme_id_uses_web_ui("chatwork-light", &[]));
        assert!(!theme_id_uses_web_ui("tokyo-night", &[]));
        assert!(!theme_id_uses_web_ui("system", &[]));

        // Custom plugin inheriting from chatwork-web-100 enables Web UI mode too
        let custom_web = crate::domain::themes::parse_theme_plugin_json(
            r##"{"schema_version":1,"id":"web-brand","name":"Web Brand","base":"chatwork-web-100","colors":{"accent_primary":"#1A50B7"}}"##,
            Some("web-brand"),
            std::path::PathBuf::from("web-brand.json"),
        )
        .expect("valid web plugin");
        assert!(theme_id_uses_web_ui("plugin:web-brand", &[custom_web.clone()]));
        assert!(theme_id_uses_web_ui("web-brand", &[custom_web]));

        // Activating Chatwork Web 100% switches UI font to web_ui_font() while preserving monospace code font
        let (web_name, web_pal) = resolve_builtin_palette("chatwork-web-100").unwrap();
        set_active_theme(&web_name, web_pal);
        assert!(is_chatwork_web_ui_mode());
        assert!(is_proportional_ui_font());
        assert_eq!(active_ui_font(), web_ui_font());
        assert_eq!(font_bold().family, web_ui_font().family);
        assert_eq!(font_semibold().family, web_ui_font().family);
        assert_ne!(font_mono(), web_ui_font());

        // Switching to Chatwork Web Dark 100% keeps Web UI mode active
        let (web_dark_name, web_dark_pal) = resolve_builtin_palette("chatwork-web-dark-100").unwrap();
        set_active_theme(&web_dark_name, web_dark_pal);
        assert!(is_chatwork_web_ui_mode());
        assert!(is_proportional_ui_font());
        assert_eq!(active_ui_font(), web_ui_font());

        // Switching to a non-Web built-in disables Web UI mode and restores configured coding font
        let (tokyo_name, tokyo_pal) = resolve_builtin_palette("tokyo-night").unwrap();
        set_active_theme(&tokyo_name, tokyo_pal);
        assert!(!is_chatwork_web_ui_mode());
        assert!(!is_proportional_ui_font());
        assert_eq!(active_ui_font(), default_ui_font());

        // Surface styles adapt in Web UI mode without affecting other themes
        set_active_theme(&web_name, web_pal);
        let web_iced = iced_theme(false);
        assert_eq!(
            sidebar_header_bar(&web_iced).background,
            Some(Background::Color(web_pal.surface_elevated))
        );
        assert_eq!(
            room_header_bar(&web_iced).background,
            Some(Background::Color(web_pal.surface_elevated))
        );
        assert_eq!(quote_block(&web_iced).background, None);

        // Live-DOM Maruni message_row, sidebar_room_button_styled, hover_action_bar, composer_editor & buttons
        let msg_idle = message_row(false, false, false)(&web_iced);
        assert_eq!(msg_idle.background, None);
        assert_eq!(msg_idle.border.color, Color::TRANSPARENT);
        assert_eq!(msg_idle.border.width, 1.0);
        let msg_hover = message_row(false, false, true)(&web_iced);
        assert_eq!(msg_hover.background, Some(Background::Color(hex(0xFFFFFF))));
        assert_eq!(msg_hover.border.color, hex(0xCADAF7));
        let msg_mention_hover = message_row(true, false, true)(&web_iced);
        assert_eq!(
            msg_mention_hover.background,
            Some(Background::Color(hex(0xEFFBF8)))
        );
        assert_eq!(msg_mention_hover.border.color, hex(0xCADAF7));

        let active_room = sidebar_room_button_styled(true, false, false)(&web_iced, button::Status::Active);
        assert_eq!(active_room.background, Some(Background::Color(hex_alpha(0xCCDFF5, 0.5))));
        assert_eq!(active_room.border.color, hex(0x2E508E));
        assert_eq!(active_room.border.width, 1.0);
        assert_eq!(active_room.text_color, hex(0x000000));

        let hover_bar = hover_action_bar(&web_iced);
        assert_eq!(hover_bar.background, Some(Background::Color(hex(0xFFFFFF))));
        assert_eq!(hover_bar.border.color, hex(0xCADAF7));

        let ed_focus = composer_editor(&web_iced, text_editor::Status::Focused { is_hovered: false });
        assert_eq!(ed_focus.border.color, hex(0x2A477F));
        assert_eq!(ed_focus.border.radius, 2.0.into());

        let sec_btn = secondary_button(&web_iced, button::Status::Active);
        assert_eq!(sec_btn.background, Some(Background::Color(hex(0xF8FAFC))));
        assert_eq!(sec_btn.border.color, hex(0x8BA0B9));
        assert_eq!(sec_btn.border.radius, 2.0.into());
        assert_eq!(primary_button(&web_iced, button::Status::Active).border.radius, 2.0.into());

        // Non-Web mode preserves classic sidebar_bg and boxed quote_block
        set_active_theme(&tokyo_name, tokyo_pal);
        let tokyo_iced = iced_theme(true);
        assert_eq!(
            sidebar_header_bar(&tokyo_iced).background,
            Some(Background::Color(tokyo_pal.sidebar_bg))
        );
        assert_eq!(
            room_header_bar(&tokyo_iced).background,
            Some(Background::Color(tokyo_pal.timeline_bg))
        );
        assert_eq!(
            quote_block(&tokyo_iced).background,
            Some(Background::Color(tokyo_pal.quote_bg))
        );

        reset_active_theme();
        assert!(!is_chatwork_web_ui_mode());
    }

    #[test]
    fn all_ten_resolved_palettes_meet_wcag_aa_contrast() {
        use crate::domain::themes::builtin_themes;

        let _guard = RUNTIME_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let builtins = builtin_themes();
        assert_eq!(builtins.len(), 12);

        for spec in builtins {
            let fallback_mode = if spec.is_dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            let (_id, name, pal) =
                resolve_theme_palette(spec.id, fallback_mode, spec.is_dark, &[]);
            set_active_theme(&name, pal);
            let iced_t = iced_theme(spec.is_dark);

            let pairs: &[(&str, Color, Color)] = &[
                ("text_primary on timeline_bg", pal.text_primary, pal.timeline_bg),
                ("text_primary on sidebar_bg", pal.text_primary, pal.sidebar_bg),
                ("text_primary on surface_elevated", pal.text_primary, pal.surface_elevated),
                ("text_primary on surface_subtle", pal.text_primary, pal.surface_subtle),
                ("text_primary on room_info_bg", pal.text_primary, pal.room_info_bg),
                ("text_secondary on timeline_bg", pal.text_secondary, pal.timeline_bg),
                ("text_secondary on sidebar_bg", pal.text_secondary, pal.sidebar_bg),
                ("text_secondary on surface_elevated", pal.text_secondary, pal.surface_elevated),
                ("text_secondary on surface_subtle", pal.text_secondary, pal.surface_subtle),
                ("text_secondary on room_info_bg", pal.text_secondary, pal.room_info_bg),
                ("text_muted on timeline_bg", pal.text_muted, pal.timeline_bg),
                ("text_muted on sidebar_bg", pal.text_muted, pal.sidebar_bg),
                ("text_muted on surface_elevated", pal.text_muted, pal.surface_elevated),
                ("text_muted on surface_subtle", pal.text_muted, pal.surface_subtle),
                ("text_muted on room_info_bg", pal.text_muted, pal.room_info_bg),
                ("header_text on header_bg", pal.header_text, pal.header_bg),
                ("header_text on header_input_bg", pal.header_text, pal.header_input_bg),
                ("header_text_muted on header_bg", pal.header_text_muted, pal.header_bg),
                ("header_text_muted on header_input_bg", pal.header_text_muted, pal.header_input_bg),
                ("text_on_accent on accent_primary", pal.text_on_accent, pal.accent_primary),
                ("text_on_accent on accent_hover", pal.text_on_accent, pal.accent_hover),
                (
                    "readable_accent_fg on timeline_bg",
                    readable_accent_fg(&pal, pal.timeline_bg),
                    pal.timeline_bg,
                ),
                (
                    "readable_accent_fg on surface_elevated",
                    readable_accent_fg(&pal, pal.surface_elevated),
                    pal.surface_elevated,
                ),
                (
                    "readable_accent_fg on accent_soft",
                    readable_accent_fg(&pal, pal.accent_soft),
                    pal.accent_soft,
                ),
                (
                    "readable_accent_fg on reaction_active_bg",
                    readable_accent_fg(&pal, pal.reaction_active_bg),
                    pal.reaction_active_bg,
                ),
                ("tag_to_fg on tag_to_bg", pal.tag_to_fg, pal.tag_to_bg),
                ("tag_reply_fg on tag_reply_bg", pal.tag_reply_fg, pal.tag_reply_bg),
                ("danger on timeline_bg", pal.danger, pal.timeline_bg),
                ("danger on danger_soft", pal.danger, pal.danger_soft),
                ("warning on timeline_bg", pal.warning, pal.timeline_bg),
                ("success on timeline_bg", pal.success, pal.timeline_bg),
            ];

            for &(label, fg, bg) in pairs {
                let ratio = contrast_ratio(color_to_rgba(fg), color_to_rgba(bg));
                assert!(
                    ratio >= 4.5,
                    "theme '{}' failed WCAG AA ({ratio:.2} < 4.5) for {label}",
                    spec.id
                );
            }

            // Effortless readability (>= 5.0:1) of text_primary across ALL 10 tinted card surfaces
            let tinted_surfaces: &[(&str, Color)] = &[
                ("sidebar_item_active", pal.sidebar_item_active),
                ("accent_soft", pal.accent_soft),
                ("timeline_mention_bg", pal.timeline_mention_bg),
                ("timeline_highlight_bg", pal.timeline_highlight_bg),
                ("edit_banner_bg", pal.edit_banner_bg),
                ("translation_bg", pal.translation_bg),
                ("code_bg", pal.code_bg),
                ("quote_bg", pal.quote_bg),
                ("info_box_bg", pal.info_box_bg),
                ("info_title_bg", pal.info_title_bg),
            ];
            for &(surf_label, bg) in tinted_surfaces {
                let ratio = contrast_ratio(color_to_rgba(pal.text_primary), color_to_rgba(bg));
                assert!(
                    ratio >= 5.0,
                    "theme '{}' failed tinted-surface readability ({ratio:.2} < 5.0) for text_primary on {surf_label}",
                    spec.id
                );
            }

            // Dynamic contrast_text_for on badge & danger surfaces must also exceed WCAG AA 4.5:1
            for &(label, bg) in &[
                ("badge_unread", pal.badge_unread),
                ("badge_mention", pal.badge_mention),
                ("danger", pal.danger),
                ("accent_primary", pal.accent_primary),
            ] {
                let fg = contrast_text_for(bg);
                let ratio = contrast_ratio(color_to_rgba(fg), color_to_rgba(bg));
                assert!(
                    ratio >= 4.5,
                    "theme '{}' failed contrast_text_for WCAG AA ({ratio:.2} < 4.5) on {label}",
                    spec.id
                );
            }

            // Audit every container & button widget style closure directly against >= 4.5:1 AA
            let container_checks: &[(&str, container::Style)] = &[
                ("muted_badge", muted_badge(&iced_t)),
                ("date_divider_pill", date_divider_pill(&iced_t)),
                ("edit_banner", edit_banner(&iced_t)),
                ("danger_banner", danger_banner(&iced_t)),
                ("ai_badge", ai_badge(&iced_t)),
                ("translation_box", translation_box(&iced_t)),
                ("tooltip_box", tooltip_box(&iced_t)),
                ("unread_badge", unread_badge(&iced_t)),
                ("mention_badge", mention_badge(&iced_t)),
            ];
            for (label, st) in container_checks {
                if let (Some(Background::Color(bg)), Some(fg)) = (st.background, st.text_color) {
                    let ratio = contrast_ratio(color_to_rgba(fg), color_to_rgba(bg));
                    assert!(
                        ratio >= 4.5,
                        "theme '{}' failed container style WCAG AA ({ratio:.2} < 4.5) on {label}",
                        spec.id
                    );
                }
            }

            let button_checks: &[(&str, button::Style, Color)] = &[
                (
                    "primary_button(Active)",
                    primary_button(&iced_t, button::Status::Active),
                    pal.timeline_bg,
                ),
                (
                    "primary_button(Hovered)",
                    primary_button(&iced_t, button::Status::Hovered),
                    pal.timeline_bg,
                ),
                (
                    "filter_pill_button(true)",
                    filter_pill_button(true)(&iced_t, button::Status::Active),
                    pal.sidebar_bg,
                ),
                (
                    "filter_pill_button(false)",
                    filter_pill_button(false)(&iced_t, button::Status::Active),
                    pal.sidebar_bg,
                ),
                (
                    "toolbar_button(true)",
                    toolbar_button(true)(&iced_t, button::Status::Active),
                    pal.timeline_bg,
                ),
                (
                    "reaction_pill_button(true)",
                    reaction_pill_button(true)(&iced_t, button::Status::Active),
                    pal.timeline_bg,
                ),
                (
                    "reaction_pill_button(false)",
                    reaction_pill_button(false)(&iced_t, button::Status::Active),
                    pal.timeline_bg,
                ),
                (
                    "link_button(Active)",
                    link_button(&iced_t, button::Status::Active),
                    pal.timeline_bg,
                ),
                (
                    "link_button(Hovered)",
                    link_button(&iced_t, button::Status::Hovered),
                    pal.timeline_bg,
                ),
            ];
            for (label, st, fallback_bg) in button_checks {
                let bg = match st.background {
                    Some(Background::Color(c)) => c,
                    _ => *fallback_bg,
                };
                let ratio = contrast_ratio(color_to_rgba(st.text_color), color_to_rgba(bg));
                assert!(
                    ratio >= 4.5,
                    "theme '{}' failed button style WCAG AA ({ratio:.2} < 4.5) on {label}",
                    spec.id
                );
            }
        }
        reset_active_theme();
    }

    #[test]
    fn toast_colors_and_styles_meet_high_contrast_across_all_12_themes() {
        use crate::domain::themes::builtin_themes;

        let _guard = RUNTIME_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let builtins = builtin_themes();
        assert_eq!(builtins.len(), 12);

        for spec in builtins {
            let fallback_mode = if spec.is_dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            let (_id, name, pal) =
                resolve_theme_palette(spec.id, fallback_mode, spec.is_dark, &[]);
            set_active_theme(&name, pal);
            let iced_t = iced_theme(spec.is_dark);

            for is_error in [false, true] {
                let (bg, text_fg, close_fg) = toast_colors(&pal, is_error);
                let text_ratio = contrast_ratio(color_to_rgba(bg), color_to_rgba(text_fg));
                let close_ratio = contrast_ratio(color_to_rgba(bg), color_to_rgba(close_fg));
                assert!(
                    text_ratio >= 5.5,
                    "theme '{}' (is_error={is_error}) toast text contrast {text_ratio:.2} < 5.5",
                    spec.id
                );
                assert!(
                    close_ratio >= 4.5,
                    "theme '{}' (is_error={is_error}) toast close contrast {close_ratio:.2} < 4.5",
                    spec.id
                );

                let card_st = toast_card(is_error)(&iced_t);
                assert_eq!(card_st.background, Some(Background::Color(bg)));
                assert_eq!(card_st.text_color, Some(text_fg));
                assert_eq!(card_st.border.width, 1.0);

                let btn_idle = toast_close_button(is_error)(&iced_t, button::Status::Active);
                assert_eq!(btn_idle.text_color, close_fg);
                let btn_hover = toast_close_button(is_error)(&iced_t, button::Status::Hovered);
                assert_eq!(btn_hover.text_color, Color::WHITE);
                assert!(btn_hover.background.is_some());
            }
        }
        reset_active_theme();
    }
}
