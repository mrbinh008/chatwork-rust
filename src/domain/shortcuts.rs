//! Customizable keyboard shortcut engine and THK toolbar defaults
//! (100% parity with `README.md` & `src/toolkit.js`).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

use crate::domain::i18n::{strings, Language};

/// All customizable THK Toolkit actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShortcutAction {
    Info,
    InfoTitle,
    Code,
    Hr,
    Leave,
    Preview,
    #[serde(rename = "pr")]
    PullRequest,
    Files,
    TranslatePage,
}

impl ShortcutAction {
    /// Ordered list of all THK Toolkit shortcut actions for UI display.
    pub const ALL: [ShortcutAction; 9] = [
        ShortcutAction::Info,
        ShortcutAction::InfoTitle,
        ShortcutAction::Code,
        ShortcutAction::Hr,
        ShortcutAction::Leave,
        ShortcutAction::Preview,
        ShortcutAction::PullRequest,
        ShortcutAction::Files,
        ShortcutAction::TranslatePage,
    ];

    /// Legacy `toolkit.js` string identifier for this action.
    pub fn key_id(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::InfoTitle => "infoTitle",
            Self::Code => "code",
            Self::Hr => "hr",
            Self::Leave => "leave",
            Self::Preview => "preview",
            Self::PullRequest => "pr",
            Self::Files => "files",
            Self::TranslatePage => "translatePage",
        }
    }

    /// Parse from legacy `toolkit.js` or `config::ToolbarButtonKind` string identifier.
    pub fn from_key_id(id: &str) -> Option<Self> {
        match id.trim() {
            "info" => Some(Self::Info),
            "infoTitle" | "info_title" | "title" => Some(Self::InfoTitle),
            "code" => Some(Self::Code),
            "hr" => Some(Self::Hr),
            "leave" | "quick_leave" | "quickLeave" => Some(Self::Leave),
            "preview" => Some(Self::Preview),
            "pr" | "pullRequest" | "pull_request" => Some(Self::PullRequest),
            "files" => Some(Self::Files),
            "translatePage" | "translate_page" | "translate" => Some(Self::TranslatePage),
            _ => None,
        }
    }

    /// Localized human-readable label for this action.
    pub fn label(self, lang: Language) -> &'static str {
        let s = strings(lang);
        match self {
            Self::Info => s.tool_info,
            Self::InfoTitle => s.tool_info_title,
            Self::Code => s.tool_code,
            Self::Hr => s.tool_hr,
            Self::Leave => s.tool_leave,
            Self::Preview => s.tool_preview,
            Self::PullRequest => s.tool_pr,
            Self::Files => s.tool_files,
            Self::TranslatePage => s.tool_translate_page,
        }
    }

    /// Default keyboard shortcut matching `README.md` and `src/injected.js`.
    pub fn default_combo(self) -> KeyCombo {
        match self {
            Self::Info => KeyCombo::new(true, false, false, "I"),
            Self::InfoTitle => KeyCombo::new(true, true, false, "I"),
            Self::Code => KeyCombo::new(true, false, false, "K"),
            Self::Hr => KeyCombo::new(true, false, false, "H"),
            Self::Leave => KeyCombo::new(true, true, false, "L"),
            Self::Preview => KeyCombo::new(true, true, false, "P"),
            Self::PullRequest => KeyCombo::new(true, true, false, "R"),
            Self::Files => KeyCombo::new(true, true, false, "F"),
            Self::TranslatePage => KeyCombo::new(true, true, false, "T"),
        }
    }
}

/// A parsed, normalized keyboard shortcut combination.
///
/// `primary` represents `Ctrl` on Windows/Linux and `Cmd` (or `Ctrl`) on macOS,
/// matching `src/toolkit.js`'s cross-platform behavior.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyCombo {
    pub primary: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: String,
}

impl KeyCombo {
    pub fn new(primary: bool, shift: bool, alt: bool, key: impl Into<String>) -> Self {
        Self {
            primary,
            shift,
            alt,
            key: normalize_key_name(&key.into()).unwrap_or_default(),
        }
    }

    /// Parse a human/storage shortcut string such as `"Ctrl+Shift+I"`, `"Cmd+K"`,
    /// or `"Alt+Shift+Space"`.
    pub fn parse(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return None;
        }
        let mut primary = false;
        let mut shift = false;
        let mut alt = false;
        let mut key: Option<String> = None;

        for raw_part in trimmed.split('+') {
            let part = raw_part.trim();
            if part.is_empty() {
                continue;
            }
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "command" | "meta" | "super" | "⌘" => {
                    primary = true;
                }
                "shift" | "⇧" => {
                    shift = true;
                }
                "alt" | "option" | "opt" | "⌥" => {
                    alt = true;
                }
                _ => {
                    // Reject multiple non-modifier keys in a single combo
                    if key.is_some() {
                        return None;
                    }
                    key = normalize_key_name(part);
                    key.as_ref()?;
                }
            }
        }

        let key = key?;
        Some(Self {
            primary,
            shift,
            alt,
            key,
        })
    }

    /// Build a `KeyCombo` from a live key-press event (for the Settings shortcut recorder).
    /// Returns `None` if the pressed key is solely a modifier key.
    pub fn from_key_event(
        ctrl: bool,
        meta: bool,
        shift: bool,
        alt: bool,
        key: &str,
    ) -> Option<Self> {
        let normalized = normalize_key_name(key)?;
        Some(Self {
            primary: ctrl || meta,
            shift,
            alt,
            key: normalized,
        })
    }

    /// Canonical portable format for persistence (e.g. `"Ctrl+Shift+I"`).
    pub fn format_canonical(&self) -> String {
        self.format_display(false)
    }

    /// Format for UI display (`"Ctrl+Shift+I"` on Windows/Linux, `"Cmd+Shift+I"` on macOS).
    pub fn format_display(&self, is_mac: bool) -> String {
        let mut parts = Vec::with_capacity(4);
        if self.primary {
            parts.push(if is_mac { "Cmd" } else { "Ctrl" });
        }
        if self.alt {
            parts.push(if is_mac { "Option" } else { "Alt" });
        }
        if self.shift {
            parts.push("Shift");
        }
        parts.push(&self.key);
        parts.join("+")
    }

    /// Format for the current compile target OS.
    pub fn format_for_current_os(&self) -> String {
        self.format_display(cfg!(target_os = "macos"))
    }

    /// Check whether a keyboard event matches this shortcut combination.
    pub fn matches(&self, ctrl: bool, meta: bool, shift: bool, alt: bool, key: &str) -> bool {
        if (ctrl || meta) != self.primary {
            return false;
        }
        if shift != self.shift || alt != self.alt {
            return false;
        }
        let Some(norm) = normalize_key_name(key) else {
            return false;
        };
        norm.eq_ignore_ascii_case(&self.key)
    }
}

impl std::fmt::Display for KeyCombo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.format_for_current_os())
    }
}

/// Whether a key name represents cancelling shortcut recording (`Escape`).
pub fn is_record_cancel_key(key: &str) -> bool {
    matches!(key.trim().to_ascii_lowercase().as_str(), "escape" | "esc")
}

/// Whether a key name represents resetting a shortcut to default (`Backspace` or `Delete`).
pub fn is_record_reset_key(key: &str) -> bool {
    matches!(
        key.trim().to_ascii_lowercase().as_str(),
        "backspace" | "delete" | "del"
    )
}

/// Normalize raw key names from Iced / DOM / storage into canonical form.
/// Returns `None` for bare modifier keys or empty input.
pub fn normalize_key_name(raw: &str) -> Option<String> {
    if raw == " " {
        return Some("Space".to_string());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "control" | "ctrl" | "shift" | "alt" | "option" | "meta" | "super" | "cmd" | "command"
    ) {
        return None;
    }
    match lower.as_str() {
        "space" | "spacebar" => Some("Space".to_string()),
        "enter" | "return" => Some("Enter".to_string()),
        "tab" => Some("Tab".to_string()),
        "escape" | "esc" => Some("Escape".to_string()),
        "backspace" => Some("Backspace".to_string()),
        "delete" | "del" => Some("Delete".to_string()),
        "arrowup" | "up" => Some("Up".to_string()),
        "arrowdown" | "down" => Some("Down".to_string()),
        "arrowleft" | "left" => Some("Left".to_string()),
        "arrowright" | "right" => Some("Right".to_string()),
        "home" => Some("Home".to_string()),
        "end" => Some("End".to_string()),
        "pageup" => Some("PageUp".to_string()),
        "pagedown" => Some("PageDown".to_string()),
        _ => {
            if let Some(num) = lower.strip_prefix('f') {
                if let Ok(n) = num.parse::<u8>() {
                    if (1..=24).contains(&n) {
                        return Some(format!("F{n}"));
                    }
                }
            }
            let mut chars = trimmed.chars();
            if let (Some(ch), None) = (chars.next(), chars.next()) {
                return Some(ch.to_ascii_uppercase().to_string());
            }
            Some(trimmed.to_string())
        }
    }
}

/// User-customizable shortcut mapping with fallback to defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutMap {
    /// Only customized overrides are persisted; missing entries fall back to defaults.
    #[serde(default)]
    pub overrides: BTreeMap<ShortcutAction, String>,
}

impl ShortcutMap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Get the effective `KeyCombo` for `action` (custom override or built-in default).
    pub fn get(&self, action: ShortcutAction) -> KeyCombo {
        self.overrides
            .get(&action)
            .and_then(|raw| KeyCombo::parse(raw))
            .unwrap_or_else(|| action.default_combo())
    }

    /// Format the effective shortcut for display (`is_mac = true` renders `Cmd`).
    pub fn get_display(&self, action: ShortcutAction, is_mac: bool) -> String {
        self.get(action).format_display(is_mac)
    }

    /// Set a custom binding for `action`. If it matches the default, clears the override.
    pub fn set_custom(&mut self, action: ShortcutAction, combo: KeyCombo) {
        if combo == action.default_combo() {
            self.overrides.remove(&action);
        } else {
            self.overrides.insert(action, combo.format_canonical());
        }
    }

    /// Restore a single action to its default binding.
    pub fn reset_action(&mut self, action: ShortcutAction) {
        self.overrides.remove(&action);
    }

    /// Whether `action` currently has a non-default binding.
    pub fn is_customized(&self, action: ShortcutAction) -> bool {
        self.overrides.contains_key(&action)
    }

    /// Find the first `ShortcutAction` whose active combo matches the given key event.
    pub fn find_match(
        &self,
        ctrl: bool,
        meta: bool,
        shift: bool,
        alt: bool,
        key: &str,
    ) -> Option<ShortcutAction> {
        ShortcutAction::ALL
            .into_iter()
            .find(|&action| self.get(action).matches(ctrl, meta, shift, alt, key))
    }

    /// Check if another action already uses `combo`.
    pub fn find_conflict(&self, action: ShortcutAction, combo: &KeyCombo) -> Option<ShortcutAction> {
        ShortcutAction::ALL
            .into_iter()
            .find(|&other| other != action && &self.get(other) == combo)
    }

    /// Import from legacy `toolkit.js` `shortkeys` JSON map (`{ "info": "Ctrl+I", ... }`).
    pub fn from_legacy_map(map: &HashMap<String, String>) -> Self {
        let mut out = Self::new();
        for (k, v) in map {
            if let (Some(action), Some(combo)) = (ShortcutAction::from_key_id(k), KeyCombo::parse(v))
            {
                out.set_custom(action, combo);
            }
        }
        out
    }

    /// Export overrides using legacy `toolkit.js` action keys.
    pub fn to_legacy_map(&self) -> HashMap<String, String> {
        self.overrides
            .iter()
            .map(|(action, combo)| (action.key_id().to_string(), combo.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_shortcuts_match_readme_and_injected() {
        let map = ShortcutMap::new();
        assert_eq!(map.get(ShortcutAction::Info).format_canonical(), "Ctrl+I");
        assert_eq!(
            map.get(ShortcutAction::InfoTitle).format_canonical(),
            "Ctrl+Shift+I"
        );
        assert_eq!(map.get(ShortcutAction::Code).format_canonical(), "Ctrl+K");
        assert_eq!(map.get(ShortcutAction::Hr).format_canonical(), "Ctrl+H");
        assert_eq!(
            map.get(ShortcutAction::Leave).format_canonical(),
            "Ctrl+Shift+L"
        );
        assert_eq!(
            map.get(ShortcutAction::Preview).format_canonical(),
            "Ctrl+Shift+P"
        );
        assert_eq!(
            map.get(ShortcutAction::PullRequest).format_canonical(),
            "Ctrl+Shift+R"
        );
        assert_eq!(
            map.get(ShortcutAction::Files).format_canonical(),
            "Ctrl+Shift+F"
        );
        assert_eq!(
            map.get(ShortcutAction::TranslatePage).format_canonical(),
            "Ctrl+Shift+T"
        );
    }

    #[test]
    fn parses_formats_and_displays_macos_cmd() {
        let combo = KeyCombo::parse("cmd + shift + t").unwrap();
        assert_eq!(combo.format_display(false), "Ctrl+Shift+T");
        assert_eq!(combo.format_display(true), "Cmd+Shift+T");

        assert!(KeyCombo::parse("Ctrl").is_none());
        assert!(KeyCombo::parse("").is_none());
        assert!(KeyCombo::parse("Ctrl+A+B").is_none());
        assert_eq!(
            KeyCombo::parse("Ctrl+Alt+Space").unwrap().format_display(true),
            "Cmd+Option+Space"
        );
    }

    #[test]
    fn matches_events_and_custom_overrides() {
        let mut map = ShortcutMap::new();
        assert_eq!(
            map.find_match(true, false, false, false, "i"),
            Some(ShortcutAction::Info)
        );
        assert_eq!(
            map.find_match(false, true, true, false, "I"),
            Some(ShortcutAction::InfoTitle)
        );
        assert_eq!(
            map.find_match(true, false, true, false, "t"),
            Some(ShortcutAction::TranslatePage)
        );

        let custom = KeyCombo::parse("Ctrl+Alt+J").unwrap();
        map.set_custom(ShortcutAction::Info, custom.clone());
        assert!(map.is_customized(ShortcutAction::Info));
        assert_eq!(map.find_match(true, false, false, false, "i"), None);
        assert_eq!(
            map.find_match(true, false, false, true, "j"),
            Some(ShortcutAction::Info)
        );
        assert_eq!(
            map.find_conflict(ShortcutAction::Code, &custom),
            Some(ShortcutAction::Info)
        );

        map.reset_action(ShortcutAction::Info);
        assert!(!map.is_customized(ShortcutAction::Info));
        assert_eq!(
            map.find_match(true, false, false, false, "i"),
            Some(ShortcutAction::Info)
        );
    }

    #[test]
    fn recorder_helpers_ignore_bare_modifiers() {
        assert!(KeyCombo::from_key_event(true, false, false, false, "Control").is_none());
        assert!(KeyCombo::from_key_event(true, false, true, false, "Shift").is_none());
        let recorded = KeyCombo::from_key_event(false, true, true, false, " ").unwrap();
        assert_eq!(recorded.format_canonical(), "Ctrl+Shift+Space");
        assert!(is_record_cancel_key("Escape"));
        assert!(is_record_reset_key("Backspace"));
        assert!(is_record_reset_key("Delete"));
    }
}
