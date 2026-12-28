// src/config.rs - Persistent app configuration (Windows %APPDATA%\Chatwork\config.json & macOS Application Support)
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;

use crate::domain::folders::FolderPreferences;

/// Window geometry settings
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowParams {
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    pub maximized: bool,
    pub fullscreen: bool,
}

impl Default for WindowParams {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 820,
            x: 0,
            y: 0,
            maximized: false,
            fullscreen: false,
        }
    }
}

/// A browser tab entry (preserved for legacy WebView compatibility)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabEntry {
    pub service: String,
    pub url: String,
    pub label: Option<String>,
}

impl Default for TabEntry {
    fn default() -> Self {
        Self {
            service: "chatwork".to_string(),
            url: crate::app::CHATWORK_URL.to_string(),
            label: Some("Chatwork".to_string()),
        }
    }
}

/// Proxy authentication info
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProxyCredential {
    pub username: String,
    pub password: String,
}

/// Application theme preference (Light / Dark / System)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    Dark,
    #[default]
    System,
}

#[allow(dead_code)]
impl ThemeMode {
    pub const ALL: &'static [Self] = &[Self::Light, Self::Dark, Self::System];

    pub fn is_dark(self, system_is_dark: bool) -> bool {
        match self {
            Self::Light => false,
            Self::Dark => true,
            Self::System => system_is_dark,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }
}

impl fmt::Display for ThemeMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Light => write!(f, "Light"),
            Self::Dark => write!(f, "Dark"),
            Self::System => write!(f, "System"),
        }
    }
}

/// UI Language preference (Auto / Vietnamese / English / Japanese)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AppLanguage {
    #[default]
    Auto,
    Vi,
    En,
    Ja,
}

#[allow(dead_code)]
impl AppLanguage {
    pub const ALL: &'static [Self] = &[Self::Auto, Self::Vi, Self::En, Self::Ja];

    pub fn code(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Vi => "vi",
            Self::En => "en",
            Self::Ja => "ja",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Vi => "Tiếng Việt",
            Self::En => "English",
            Self::Ja => "日本語",
        }
    }

    pub fn from_code(code: &str) -> Self {
        let lower = code.trim().to_ascii_lowercase();
        if lower.starts_with("vi") {
            Self::Vi
        } else if lower.starts_with("ja") {
            Self::Ja
        } else if lower.starts_with("en") {
            Self::En
        } else {
            Self::Auto
        }
    }
}

impl fmt::Display for AppLanguage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label())
    }
}

/// 3 THK App Icon variants (synchronized across Header, Window, Tray, Toast, Dock)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AppIconVariant {
    #[default]
    Original,
    Signature,
    Dog,
}

#[allow(dead_code)]
impl AppIconVariant {
    pub const ALL: &'static [Self] = &[Self::Original, Self::Signature, Self::Dog];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Signature => "signature",
            Self::Dog => "dog",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Signature => "THK Signature",
            Self::Dog => "Dog",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        let lower = value.trim().to_ascii_lowercase();
        if lower.contains("sig") {
            Self::Signature
        } else if lower.contains("dog") {
            Self::Dog
        } else {
            Self::Original
        }
    }
}

impl fmt::Display for AppIconVariant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label())
    }
}

/// Configurable THK Toolkit buttons shown in the composer/room-info toolbar
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolbarButtonKind {
    Info,
    Title,
    Code,
    Hr,
    Preview,
    Pr,
    QuickLeave,
    Files,
    Translate,
}

#[allow(dead_code)]
impl ToolbarButtonKind {
    pub const ALL: &'static [Self] = &[
        Self::Info,
        Self::Title,
        Self::Code,
        Self::Hr,
        Self::Preview,
        Self::Pr,
        Self::QuickLeave,
        Self::Files,
        Self::Translate,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Title => "title",
            Self::Code => "code",
            Self::Hr => "hr",
            Self::Preview => "preview",
            Self::Pr => "pr",
            Self::QuickLeave => "quick_leave",
            Self::Files => "files",
            Self::Translate => "translate",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Title => "Title",
            Self::Code => "Code",
            Self::Hr => "HR",
            Self::Preview => "Preview",
            Self::Pr => "PR",
            Self::QuickLeave => "Quick Leave",
            Self::Files => "Files",
            Self::Translate => "Translate Page",
        }
    }
}

/// Visibility flags for each THK Toolkit toolbar button
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolbarVisibility {
    #[serde(default = "default_true")]
    pub info: bool,
    #[serde(default = "default_true")]
    pub title: bool,
    #[serde(default = "default_true")]
    pub code: bool,
    #[serde(default = "default_true")]
    pub hr: bool,
    #[serde(default = "default_true")]
    pub preview: bool,
    #[serde(default = "default_true")]
    pub pr: bool,
    #[serde(default = "default_true")]
    pub quick_leave: bool,
    #[serde(default = "default_true")]
    pub files: bool,
    #[serde(default = "default_true")]
    pub translate: bool,
}

impl Default for ToolbarVisibility {
    fn default() -> Self {
        Self {
            info: true,
            title: true,
            code: true,
            hr: true,
            preview: true,
            pr: true,
            quick_leave: true,
            files: true,
            translate: true,
        }
    }
}

impl ToolbarVisibility {
    pub fn is_visible(&self, kind: ToolbarButtonKind) -> bool {
        match kind {
            ToolbarButtonKind::Info => self.info,
            ToolbarButtonKind::Title => self.title,
            ToolbarButtonKind::Code => self.code,
            ToolbarButtonKind::Hr => self.hr,
            ToolbarButtonKind::Preview => self.preview,
            ToolbarButtonKind::Pr => self.pr,
            ToolbarButtonKind::QuickLeave => self.quick_leave,
            ToolbarButtonKind::Files => self.files,
            ToolbarButtonKind::Translate => self.translate,
        }
    }

    pub fn set_visible(&mut self, kind: ToolbarButtonKind, visible: bool) {
        match kind {
            ToolbarButtonKind::Info => self.info = visible,
            ToolbarButtonKind::Title => self.title = visible,
            ToolbarButtonKind::Code => self.code = visible,
            ToolbarButtonKind::Hr => self.hr = visible,
            ToolbarButtonKind::Preview => self.preview = visible,
            ToolbarButtonKind::Pr => self.pr = visible,
            ToolbarButtonKind::QuickLeave => self.quick_leave = visible,
            ToolbarButtonKind::Files => self.files = visible,
            ToolbarButtonKind::Translate => self.translate = visible,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_zoom_factor() -> f64 {
    1.0
}

fn default_sidebar_width() -> f32 {
    260.0
}

fn default_right_panel_width() -> f32 {
    300.0
}

fn default_chatwork_host() -> String {
    crate::app::CHATWORK_URL.to_string()
}

pub const DEFAULT_FONT_PRESET: &str = "chatwork-web";

/// Normalize a UI/coding font preset identifier into one of the 5 supported presets.
pub fn normalize_font_preset(preset: &str) -> &'static str {
    match preset.trim().to_ascii_lowercase().as_str() {
        "chatwork-web" | "chatwork" | "web" | "chatwork web" | "segoe-ui" | "segoe ui"
        | "segoeui" => "chatwork-web",
        "cascadia-mono" => "cascadia-mono",
        "cascadia-code" | "cascadia code" | "cascadiacode" => "cascadia-code",
        "consolas" => "consolas",
        "system" | "sans" | "default" => "system",
        _ => DEFAULT_FONT_PRESET,
    }
}

fn default_font_preset() -> String {
    DEFAULT_FONT_PRESET.to_string()
}

fn default_quick_leave_url() -> String {
    crate::app::ATTENDANCE_MINI_APP_URL.to_string()
}

/// Supported AI chat assistant provider backends (API keys are NEVER stored in `config.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum AiProviderKind {
    #[default]
    #[serde(alias = "openai")]
    OpenAi,
    Gemini,
    Anthropic,
    #[serde(alias = "openrouter")]
    OpenRouter,
    Groq,
    Cloudflare,
    Ollama,
    Custom,
    AgyCli,
    CodexCli,
    ClaudeCli,
    GeminiCli,
    CustomCli,
    GeminiWeb,
    McpHttp,
}

impl AiProviderKind {
    pub const HTTP_PROVIDERS: &'static [Self] = &[
        Self::OpenAi,
        Self::Gemini,
        Self::Anthropic,
        Self::OpenRouter,
        Self::Groq,
        Self::Cloudflare,
        Self::Ollama,
        Self::Custom,
    ];

    pub const CLI_PROVIDERS: &'static [Self] = &[
        Self::AgyCli,
        Self::CodexCli,
        Self::ClaudeCli,
        Self::GeminiCli,
        Self::CustomCli,
    ];

    #[cfg(test)]
    pub const MCP_PROVIDERS: &'static [Self] = &[Self::McpHttp];

    pub const WEB_PROVIDERS: &'static [Self] = &[Self::GeminiWeb, Self::McpHttp];

    #[cfg(test)]
    pub const ALL: &'static [Self] = &[
        Self::OpenAi,
        Self::Gemini,
        Self::Anthropic,
        Self::OpenRouter,
        Self::Groq,
        Self::Cloudflare,
        Self::Ollama,
        Self::Custom,
        Self::AgyCli,
        Self::CodexCli,
        Self::ClaudeCli,
        Self::GeminiCli,
        Self::CustomCli,
        Self::GeminiWeb,
        Self::McpHttp,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Gemini => "gemini",
            Self::Anthropic => "anthropic",
            Self::OpenRouter => "openrouter",
            Self::Groq => "groq",
            Self::Cloudflare => "cloudflare",
            Self::Ollama => "ollama",
            Self::Custom => "custom",
            Self::AgyCli => "agy-cli",
            Self::CodexCli => "codex-cli",
            Self::ClaudeCli => "claude-cli",
            Self::GeminiCli => "gemini-cli",
            Self::CustomCli => "custom-cli",
            Self::GeminiWeb => "gemini-web",
            Self::McpHttp => "mcp-http",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Gemini => "Google Gemini",
            Self::Anthropic => "Anthropic Claude",
            Self::OpenRouter => "OpenRouter",
            Self::Groq => "Groq",
            Self::Cloudflare => "Cloudflare Workers AI",
            Self::Ollama => "Ollama (Local)",
            Self::Custom => "Custom (OpenAI-compatible)",
            Self::AgyCli => "Antigravity CLI (agy)",
            Self::CodexCli => "OpenAI Codex CLI (codex)",
            Self::ClaudeCli => "Claude Code CLI (claude)",
            Self::GeminiCli => "Gemini CLI (gemini)",
            Self::CustomCli => "Custom CLI",
            Self::GeminiWeb => "Gemini Web (Cookie)",
            Self::McpHttp => "MCP Server (HTTP / Web)",
        }
    }

    pub fn is_cli(self) -> bool {
        matches!(
            self,
            Self::AgyCli | Self::CodexCli | Self::ClaudeCli | Self::GeminiCli | Self::CustomCli
        )
    }

    pub fn is_mcp(self) -> bool {
        matches!(self, Self::McpHttp)
    }

    pub fn is_gemini_web(self) -> bool {
        matches!(self, Self::GeminiWeb)
    }

    pub fn default_cli_command(self) -> &'static str {
        match self {
            Self::AgyCli => "agy",
            Self::CodexCli => "codex",
            Self::ClaudeCli => "claude",
            Self::GeminiCli => "gemini",
            Self::CustomCli => "",
            _ => "",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            Self::Anthropic => "https://api.anthropic.com/v1",
            Self::OpenRouter => "https://openrouter.ai/api/v1",
            Self::Groq => "https://api.groq.com/openai/v1",
            Self::Cloudflare => "https://api.cloudflare.com/client/v4/accounts/{ACCOUNT_ID}/ai/v1",
            Self::Ollama => "http://localhost:11434/v1",
            Self::Custom => "https://api.openai.com/v1",
            Self::GeminiWeb => "https://gemini.google.com",
            Self::McpHttp => "http://localhost:3000/mcp",
            Self::AgyCli | Self::CodexCli | Self::ClaudeCli | Self::GeminiCli | Self::CustomCli => {
                ""
            }
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::OpenAi => "gpt-4o-mini",
            Self::Gemini => "gemini-2.5-flash",
            Self::Anthropic => "claude-sonnet-4-20250514",
            Self::OpenRouter => "openai/gpt-4o-mini",
            Self::Groq => "llama-3.3-70b-versatile",
            Self::Cloudflare => "@cf/meta/llama-3.3-70b-instruct-fp8-fast",
            Self::Ollama => "qwen2.5:7b",
            Self::Custom => "gpt-4o-mini",
            Self::GeminiWeb => "gemini-3.6-flash",
            Self::AgyCli
            | Self::CodexCli
            | Self::ClaudeCli
            | Self::GeminiCli
            | Self::CustomCli
            | Self::McpHttp => "",
        }
    }

    #[cfg(test)]
    pub fn preset_models(self) -> &'static [&'static str] {
        match self {
            Self::OpenAi => &["gpt-4o-mini", "gpt-4o", "gpt-4.1-mini", "o4-mini"],
            Self::Gemini => &["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.0-flash"],
            Self::Anthropic => &[
                "claude-sonnet-4-20250514",
                "claude-3-7-sonnet-latest",
                "claude-3-5-haiku-latest",
            ],
            Self::OpenRouter => &[
                "openai/gpt-4o-mini",
                "anthropic/claude-sonnet-4",
                "google/gemini-2.5-flash",
                "deepseek/deepseek-chat-v3-0324",
            ],
            Self::Groq => &[
                "llama-3.3-70b-versatile",
                "llama-3.1-8b-instant",
                "qwen-qwq-32b",
                "mixtral-8x7b-32768",
            ],
            Self::Cloudflare => &[
                "@cf/meta/llama-3.3-70b-instruct-fp8-fast",
                "@cf/meta/llama-3.1-8b-instruct-fast",
                "@cf/qwen/qwen2.5-coder-32b-instruct",
                "@cf/deepseek-ai/deepseek-r1-distill-qwen-32b",
                "@cf/google/gemma-3-12b-it",
            ],
            Self::Ollama => &["qwen2.5:7b", "llama3.2:latest", "gemma3:4b", "deepseek-r1:8b"],
            Self::Custom => &["gpt-4o-mini", "gpt-4o", "qwen2.5:7b"],
            Self::AgyCli => &[
                "",
                "gemini-2.5-flash",
                "gemini-2.5-pro",
                "claude-sonnet-4-20250514",
            ],
            Self::CodexCli => &["", "gpt-5.4-mini", "gpt-5.4", "o4-mini"],
            Self::ClaudeCli => &["", "sonnet", "haiku", "opus"],
            Self::GeminiCli => &["", "gemini-2.5-flash", "gemini-2.5-pro"],
            Self::GeminiWeb => &[
                "gemini-3.7-flash",
                "gemini-3.6-flash",
                "gemini-3.5-flash-thinking",
                "gemini-3.1-pro",
                "gemini-auto",
                "gemini-flash-lite",
            ],
            Self::CustomCli | Self::McpHttp => &[],
        }
    }

    pub fn requires_api_key(self) -> bool {
        matches!(
            self,
            Self::OpenAi
                | Self::Gemini
                | Self::Anthropic
                | Self::OpenRouter
                | Self::Groq
                | Self::Cloudflare
        )
    }
}

impl fmt::Display for AiProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.display_name())
    }
}

/// Preferred response language for AI assistant outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AiResponseLanguage {
    #[default]
    Auto,
    Vi,
    En,
    Ja,
}

impl AiResponseLanguage {
    pub const ALL: &'static [Self] = &[Self::Auto, Self::Vi, Self::En, Self::Ja];

    #[allow(dead_code)]
    pub fn code(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Vi => "vi",
            Self::En => "en",
            Self::Ja => "ja",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Vi => "Tiếng Việt",
            Self::En => "English",
            Self::Ja => "日本語",
        }
    }
}

impl fmt::Display for AiResponseLanguage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label())
    }
}

fn default_ai_temperature() -> f32 {
    0.4
}

fn default_ai_context_messages() -> usize {
    30
}

/// Non-secret AI Assistant settings stored in `config.json`.
/// API keys are stored encrypted separately in `ai_keys.dat` via `crate::session`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AiConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub provider: AiProviderKind,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub response_language: AiResponseLanguage,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default = "default_ai_temperature")]
    pub temperature: f32,
    #[serde(default = "default_ai_context_messages")]
    pub max_context_messages: usize,
    #[serde(default)]
    pub provider_models: HashMap<String, String>,
    #[serde(default)]
    pub provider_base_urls: HashMap<String, String>,
    #[serde(default)]
    pub cli_command: String,
    #[serde(default)]
    pub cli_extra_args: String,
    #[serde(default)]
    pub provider_cli_commands: HashMap<String, String>,
    #[serde(default)]
    pub provider_cli_args: HashMap<String, String>,
    #[serde(default)]
    pub mcp_tool_name: String,
    #[serde(default)]
    pub mcp_prompt_arg: String,
    #[serde(default)]
    pub cloudflare_account_id: String,
    #[serde(default)]
    pub gemini_web_auth_user: String,
    #[serde(default = "default_true")]
    pub gemini_web_temporary_chats: bool,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            provider: AiProviderKind::default(),
            base_url: String::new(),
            model: String::new(),
            response_language: AiResponseLanguage::default(),
            system_prompt: String::new(),
            temperature: default_ai_temperature(),
            max_context_messages: default_ai_context_messages(),
            provider_models: HashMap::new(),
            provider_base_urls: HashMap::new(),
            cli_command: String::new(),
            cli_extra_args: String::new(),
            provider_cli_commands: HashMap::new(),
            provider_cli_args: HashMap::new(),
            mcp_tool_name: String::new(),
            mcp_prompt_arg: String::new(),
            cloudflare_account_id: String::new(),
            gemini_web_auth_user: String::new(),
            gemini_web_temporary_chats: true,
        }
    }
}

impl AiConfig {
    /// Resolve the active base URL (explicit override -> per-provider saved -> provider default).
    /// For `AiProviderKind::Cloudflare`, substitutes `{ACCOUNT_ID}` with `cloudflare_account_id`
    /// when non-empty.
    pub fn effective_base_url(&self) -> String {
        let raw = {
            let current = self.base_url.trim();
            if !current.is_empty() {
                current.to_string()
            } else if let Some(saved) = self
                .provider_base_urls
                .get(self.provider.id())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                saved.to_string()
            } else {
                self.provider.default_base_url().to_string()
            }
        };

        if self.provider == AiProviderKind::Cloudflare {
            let account_id = self.cloudflare_account_id.trim();
            if !account_id.is_empty() && raw.contains("{ACCOUNT_ID}") {
                return raw.replace("{ACCOUNT_ID}", account_id);
            }
        }
        raw
    }

    /// Returns whether the resolved Cloudflare endpoint URL is concrete and usable
    /// (non-empty and contains no unreplaced `{ACCOUNT_ID}` placeholder).
    pub fn cloudflare_endpoint_ready(&self) -> bool {
        let url = self.effective_base_url();
        !url.trim().is_empty() && !url.contains("{ACCOUNT_ID}")
    }

    /// Resolve the active model name (explicit override -> per-provider saved -> provider default).
    /// For CLI providers, returns `""` when no override is configured (use CLI's own default model).
    pub fn effective_model(&self) -> String {
        let current = self.model.trim();
        if !current.is_empty() {
            return current.to_string();
        }
        if let Some(saved) = self
            .provider_models
            .get(self.provider.id())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            return saved.to_string();
        }
        if self.provider.is_cli() {
            return String::new();
        }
        self.provider.default_model().to_string()
    }

    /// Resolve the active CLI executable/command (explicit override -> per-provider saved -> provider default).
    pub fn effective_cli_command(&self) -> String {
        let current = self.cli_command.trim();
        if !current.is_empty() {
            return current.to_string();
        }
        if let Some(saved) = self
            .provider_cli_commands
            .get(self.provider.id())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            return saved.to_string();
        }
        self.provider.default_cli_command().to_string()
    }

    /// Resolve extra CLI arguments (explicit override -> per-provider saved -> empty).
    pub fn effective_cli_extra_args(&self) -> String {
        let current = self.cli_extra_args.trim();
        if !current.is_empty() {
            return current.to_string();
        }
        if let Some(saved) = self
            .provider_cli_args
            .get(self.provider.id())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            return saved.to_string();
        }
        String::new()
    }

    /// Resolve the MCP prompt argument key (defaults to `"prompt"` when blank).
    pub fn effective_mcp_prompt_arg(&self) -> String {
        let trimmed = self.mcp_prompt_arg.trim();
        if trimmed.is_empty() {
            "prompt".to_string()
        } else {
            trimmed.to_string()
        }
    }

    /// Save current `model`/`base_url`/`cli_command`/`cli_extra_args` under the current provider,
    /// switch to `next`, and restore any previously saved values for `next`.
    pub fn select_provider(&mut self, next: AiProviderKind) {
        if self.provider == next {
            return;
        }
        let prev_id = self.provider.id().to_string();
        let trimmed_model = self.model.trim().to_string();
        if trimmed_model.is_empty() {
            self.provider_models.remove(&prev_id);
        } else {
            self.provider_models.insert(prev_id.clone(), trimmed_model);
        }

        let trimmed_url = self.base_url.trim().to_string();
        if trimmed_url.is_empty() {
            self.provider_base_urls.remove(&prev_id);
        } else {
            self.provider_base_urls
                .insert(prev_id.clone(), trimmed_url);
        }

        let trimmed_cmd = self.cli_command.trim().to_string();
        if trimmed_cmd.is_empty() {
            self.provider_cli_commands.remove(&prev_id);
        } else {
            self.provider_cli_commands
                .insert(prev_id.clone(), trimmed_cmd);
        }

        let trimmed_args = self.cli_extra_args.trim().to_string();
        if trimmed_args.is_empty() {
            self.provider_cli_args.remove(&prev_id);
        } else {
            self.provider_cli_args.insert(prev_id, trimmed_args);
        }

        self.provider = next;
        let next_id = next.id();
        self.model = self
            .provider_models
            .get(next_id)
            .cloned()
            .unwrap_or_default();
        self.base_url = self
            .provider_base_urls
            .get(next_id)
            .cloned()
            .unwrap_or_default();
        self.cli_command = self
            .provider_cli_commands
            .get(next_id)
            .cloned()
            .unwrap_or_default();
        self.cli_extra_args = self
            .provider_cli_args
            .get(next_id)
            .cloned()
            .unwrap_or_default();
    }

    pub fn clamp_values(&mut self) {
        if !self.temperature.is_finite() {
            self.temperature = default_ai_temperature();
        }
        self.temperature = self.temperature.clamp(0.0, 1.5);
        self.max_context_messages = self.max_context_messages.clamp(5, 80);
    }
}

pub const DEFAULT_MCP_SERVER_PORT: u16 = 3847;

fn default_mcp_server_port() -> u16 {
    DEFAULT_MCP_SERVER_PORT
}

/// Built-in Stateless MCP Server configuration for Gemini Web / MCP clients
/// (modeled after `tam1012/local-mcp-gemini` — ZERO secrets stored in `config.json`!).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct McpServerConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_mcp_server_port")]
    pub port: u16,
    #[serde(default)]
    pub public_base_url: String,
    #[serde(default)]
    pub allow_write_tools: bool,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: default_mcp_server_port(),
            public_base_url: String::new(),
            allow_write_tools: false,
        }
    }
}

impl McpServerConfig {
    pub fn clamp_values(&mut self) {
        if self.port < 1024 {
            self.port = default_mcp_server_port();
        }
        self.public_base_url = self.public_base_url.trim().trim_end_matches('/').to_string();
    }

    pub fn local_base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn effective_origin(&self) -> String {
        let trimmed = self.public_base_url.trim().trim_end_matches('/');
        let has_http_scheme = (trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("https://"))
            || (trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("http://"));
        if has_http_scheme {
            trimmed.to_string()
        } else {
            self.local_base_url()
        }
    }

    fn normalized_connector_origin(&self) -> String {
        let origin = self.effective_origin();
        let trimmed = origin.trim_end_matches('/');
        let without_mcp = if trimmed.len() >= 4
            && trimmed[trimmed.len() - 4..].eq_ignore_ascii_case("/mcp")
        {
            &trimmed[..trimmed.len() - 4]
        } else {
            trimmed
        };
        without_mcp.trim_end_matches('/').to_string()
    }

    /// Build the full connector URL `{origin}/mcp?key={secret_key}` (deduplicating trailing `/mcp`).
    pub fn connector_url(&self, secret_key: &str) -> String {
        format!(
            "{}/mcp?key={}",
            self.normalized_connector_origin(),
            secret_key.trim()
        )
    }

    /// Build the local loopback connector URL `http://127.0.0.1:{port}/mcp?key={secret_key}`.
    pub fn local_connector_url(&self, secret_key: &str) -> String {
        format!(
            "http://127.0.0.1:{}/mcp?key={}",
            self.port,
            secret_key.trim()
        )
    }

    /// Build a safe-to-display masked connector URL `{origin}/mcp?key=***`.
    pub fn masked_connector_url(&self) -> String {
        format!("{}/mcp?key=***", self.normalized_connector_origin())
    }
}

/// Full application settings persisted in `config.json` (NEVER stores cookies/tokens!)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub window_params: WindowParams,
    #[serde(default = "default_tabs")]
    pub tabs: Vec<TabEntry>,
    #[serde(default = "default_zoom_factor")]
    pub zoom_factor: f64,
    #[serde(default)]
    pub local_language: Option<String>,
    #[serde(default = "default_true")]
    pub show_header: bool,
    #[serde(default = "default_true")]
    pub show_footer: bool,
    #[serde(default)]
    pub open_on_login: bool,
    #[serde(default)]
    pub save_credential: bool,
    #[serde(default)]
    pub proxy_credential: Option<ProxyCredential>,
    #[serde(default)]
    pub download_dir: Option<String>,
    #[serde(default)]
    pub app_icon: Option<String>,

    // --- Native UI & THK Toolkit extensions ---
    #[serde(default)]
    pub theme_mode: ThemeMode,
    #[serde(default)]
    pub active_theme_id: String,
    #[serde(default)]
    pub language: AppLanguage,
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: f32,
    #[serde(default = "default_right_panel_width")]
    pub right_panel_width: f32,
    #[serde(default = "default_true")]
    pub show_right_panel: bool,
    #[serde(default)]
    pub compact_mode: bool,
    #[serde(default)]
    pub send_on_enter: bool,
    #[serde(default = "default_chatwork_host")]
    pub chatwork_host: String,
    #[serde(default)]
    pub pr_project_name: String,
    #[serde(default)]
    pub toolbar_global: ToolbarVisibility,
    #[serde(default)]
    pub toolbar_room_overrides: HashMap<u64, ToolbarVisibility>,
    #[serde(default)]
    pub custom_shortcuts: HashMap<String, String>,
    #[serde(default)]
    pub folder_prefs: FolderPreferences,
    #[serde(default)]
    pub recent_emojis: Vec<String>,
    #[serde(default)]
    pub muted_room_ids: HashSet<u64>,
    #[serde(default = "default_quick_leave_url")]
    pub quick_leave_url: String,
    #[serde(default = "default_font_preset")]
    pub font_preset: String,
    #[serde(default)]
    pub ai: AiConfig,
    #[serde(default)]
    pub mcp_server: McpServerConfig,
    #[serde(default)]
    pub disabled_plugins: HashSet<String>,
    #[serde(default)]
    pub allow_plugin_scripts: bool,
}

fn default_tabs() -> Vec<TabEntry> {
    vec![TabEntry::default()]
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            window_params: WindowParams::default(),
            tabs: default_tabs(),
            zoom_factor: default_zoom_factor(),
            local_language: None,
            show_header: true,
            show_footer: true,
            open_on_login: false,
            save_credential: false,
            proxy_credential: None,
            download_dir: None,
            app_icon: Some(AppIconVariant::Original.as_str().to_string()),
            theme_mode: ThemeMode::default(),
            active_theme_id: String::new(),
            language: AppLanguage::default(),
            sidebar_width: default_sidebar_width(),
            right_panel_width: default_right_panel_width(),
            show_right_panel: true,
            compact_mode: false,
            send_on_enter: false,
            chatwork_host: default_chatwork_host(),
            pr_project_name: String::new(),
            toolbar_global: ToolbarVisibility::default(),
            toolbar_room_overrides: HashMap::new(),
            custom_shortcuts: HashMap::new(),
            folder_prefs: FolderPreferences::default(),
            recent_emojis: Vec::new(),
            muted_room_ids: HashSet::new(),
            quick_leave_url: default_quick_leave_url(),
            font_preset: default_font_preset(),
            ai: AiConfig::default(),
            mcp_server: McpServerConfig::default(),
            disabled_plugins: HashSet::new(),
            allow_plugin_scripts: false,
        }
    }
}

impl AppConfig {
    /// Returns the base data directory: `%APPDATA%\Chatwork` (or `THK_CHAT_CONFIG_DIR`).
    pub fn data_dir() -> PathBuf {
        if let Some(directory) = std::env::var_os("THK_CHAT_CONFIG_DIR")
            .map(PathBuf::from)
            .filter(|directory| directory.is_absolute())
        {
            return directory;
        }
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("Chatwork")
    }

    /// Returns the config file path: `%APPDATA%\Chatwork\config.json`
    pub fn config_path() -> PathBuf {
        Self::data_dir().join("config.json")
    }

    /// Load config from disk, returning defaults on first run
    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(data) = std::fs::read_to_string(&path) {
            let mut cfg: Self = serde_json::from_str(&data).unwrap_or_default();
            cfg.clamp_values();
            cfg
        } else {
            Self::default()
        }
    }

    /// Persist config to disk
    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(&path, json);
        }
    }

    pub fn clamp_values(&mut self) {
        self.zoom_factor = self
            .zoom_factor
            .clamp(crate::app::ZOOM_MIN, crate::app::ZOOM_MAX);
        self.sidebar_width = self.sidebar_width.clamp(200.0, 480.0);
        self.right_panel_width = self.right_panel_width.clamp(240.0, 520.0);
        if self.chatwork_host.trim().is_empty()
            || !crate::auth_helper::is_allowed_chatwork_host(&self.chatwork_host)
        {
            self.chatwork_host = default_chatwork_host();
        }
        if self.quick_leave_url.trim().is_empty()
            || !crate::mini_app_helper::is_allowed_mini_app_url(&self.quick_leave_url)
        {
            self.quick_leave_url = default_quick_leave_url();
        }
        self.font_preset = normalize_font_preset(&self.font_preset).to_string();
        self.ai.clamp_values();
        self.mcp_server.clamp_values();
    }

    /// Current AppIconVariant enum derived from `app_icon`
    pub fn icon_variant(&self) -> AppIconVariant {
        self.app_icon
            .as_deref()
            .map(AppIconVariant::from_str_lossy)
            .unwrap_or_default()
    }

    /// Set the active app icon variant
    pub fn set_icon_variant(&mut self, variant: AppIconVariant) {
        self.app_icon = Some(variant.as_str().to_string());
    }

    /// Effective toolbar visibility for a given room (uses per-room override if set, else global)
    pub fn effective_toolbar(&self, room_id: Option<u64>) -> &ToolbarVisibility {
        if let Some(rid) = room_id {
            if let Some(over) = self.toolbar_room_overrides.get(&rid) {
                return over;
            }
        }
        &self.toolbar_global
    }

    pub fn has_room_toolbar_override(&self, room_id: u64) -> bool {
        self.toolbar_room_overrides.contains_key(&room_id)
    }

    /// Record a recently used Chatwork emoticon code (keeps up to 16 most recent)
    pub fn push_recent_emoji(&mut self, code: &str) {
        self.recent_emojis.retain(|c| c != code);
        self.recent_emojis.insert(0, code.to_string());
        self.recent_emojis.truncate(16);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_config_json_deserializes_with_defaults() {
        let legacy = r#"{
            "window_params": { "width": 1200, "height": 800, "x": 10, "y": 20, "maximized": false, "fullscreen": false },
            "tabs": [{ "service": "chatwork", "url": "https://www.chatwork.com", "label": "Chatwork" }],
            "zoom_factor": 1.1,
            "local_language": "vi",
            "show_header": true,
            "show_footer": true,
            "open_on_login": false,
            "save_credential": false,
            "proxy_credential": null,
            "download_dir": null,
            "app_icon": "signature"
        }"#;
        let mut cfg: AppConfig = serde_json::from_str(legacy).expect("parse legacy config");
        cfg.clamp_values();
        assert_eq!(cfg.icon_variant(), AppIconVariant::Signature);
        assert_eq!(cfg.sidebar_width, 260.0);
        assert_eq!(cfg.right_panel_width, 300.0);
        assert!(cfg.show_right_panel);
        assert!(cfg.toolbar_global.info);
        assert_eq!(cfg.chatwork_host, crate::app::CHATWORK_URL);
        assert_eq!(cfg.font_preset, DEFAULT_FONT_PRESET);
        assert_eq!(cfg.active_theme_id, "");
        assert!(cfg.disabled_plugins.is_empty());
        assert!(!cfg.allow_plugin_scripts);
    }

    #[test]
    fn font_preset_normalizes_cleanly() {
        assert_eq!(normalize_font_preset("chatwork-web"), "chatwork-web");
        assert_eq!(normalize_font_preset("Segoe UI"), "chatwork-web");
        assert_eq!(normalize_font_preset("web"), "chatwork-web");
        assert_eq!(normalize_font_preset("cascadia-mono"), "cascadia-mono");
        assert_eq!(normalize_font_preset("Cascadia Code"), "cascadia-code");
        assert_eq!(normalize_font_preset("CONSOLAS"), "consolas");
        assert_eq!(normalize_font_preset("system"), "system");
        assert_eq!(normalize_font_preset("unknown-font"), DEFAULT_FONT_PRESET);
    }

    #[test]
    fn clamp_values_sanitizes_untrusted_hosts() {
        let mut cfg = AppConfig::default();
        cfg.chatwork_host = "https://evil.example/phish".to_string();
        cfg.quick_leave_url = "https://evil.example/leave".to_string();
        cfg.clamp_values();
        assert_eq!(cfg.chatwork_host, crate::app::CHATWORK_URL);
        assert_eq!(cfg.quick_leave_url, crate::app::ATTENDANCE_MINI_APP_URL);

        cfg.chatwork_host = crate::app::KDDI_URL.to_string();
        cfg.clamp_values();
        assert_eq!(cfg.chatwork_host, crate::app::KDDI_URL);
    }

    #[test]
    fn ai_config_defaults_provider_switching_and_clamping() {
        let mut cfg = AppConfig::default();
        assert!(cfg.ai.enabled);
        assert_eq!(cfg.ai.provider, AiProviderKind::OpenAi);
        assert_eq!(cfg.ai.effective_base_url(), "https://api.openai.com/v1");
        assert_eq!(cfg.ai.effective_model(), "gpt-4o-mini");
        assert!(cfg.ai.provider.requires_api_key());
        assert!(!AiProviderKind::Ollama.requires_api_key());
        assert!(!AiProviderKind::Custom.requires_api_key());

        cfg.ai.model = "gpt-4o".to_string();
        cfg.ai.base_url = "https://proxy.example/v1".to_string();
        cfg.ai.select_provider(AiProviderKind::Gemini);
        assert_eq!(cfg.ai.provider, AiProviderKind::Gemini);
        assert_eq!(cfg.ai.effective_model(), "gemini-2.5-flash");
        assert_eq!(
            cfg.ai.effective_base_url(),
            "https://generativelanguage.googleapis.com/v1beta"
        );

        cfg.ai.model = "gemini-2.5-pro".to_string();
        cfg.ai.select_provider(AiProviderKind::OpenAi);
        assert_eq!(cfg.ai.effective_model(), "gpt-4o");
        assert_eq!(cfg.ai.effective_base_url(), "https://proxy.example/v1");

        cfg.ai.select_provider(AiProviderKind::Gemini);
        assert_eq!(cfg.ai.effective_model(), "gemini-2.5-pro");

        cfg.ai.temperature = 9.9;
        cfg.ai.max_context_messages = 999;
        cfg.clamp_values();
        assert_eq!(cfg.ai.temperature, 1.5);
        assert_eq!(cfg.ai.max_context_messages, 80);

        cfg.ai.temperature = f32::NAN;
        cfg.ai.max_context_messages = 1;
        cfg.clamp_values();
        assert_eq!(cfg.ai.temperature, 0.4);
        assert_eq!(cfg.ai.max_context_messages, 5);
    }

    #[test]
    fn ai_cli_and_mcp_providers_preserve_per_provider_settings() {
        assert_eq!(AiProviderKind::ALL.len(), 15);
        assert_eq!(AiProviderKind::HTTP_PROVIDERS.len(), 8);
        assert_eq!(AiProviderKind::CLI_PROVIDERS.len(), 5);
        assert_eq!(AiProviderKind::MCP_PROVIDERS.len(), 1);
        assert_eq!(AiProviderKind::WEB_PROVIDERS.len(), 2);

        for &cli in AiProviderKind::CLI_PROVIDERS {
            assert!(cli.is_cli());
            assert!(!cli.is_mcp());
            assert!(!cli.requires_api_key());
            assert_eq!(cli.default_model(), "");
        }
        assert!(AiProviderKind::McpHttp.is_mcp());
        assert!(!AiProviderKind::McpHttp.is_cli());
        assert!(!AiProviderKind::McpHttp.requires_api_key());
        assert_eq!(
            AiProviderKind::McpHttp.default_base_url(),
            "http://localhost:3000/mcp"
        );

        let mut ai = AiConfig::default();
        assert_eq!(ai.effective_mcp_prompt_arg(), "prompt");

        // Switch to AgyCli: default command "agy", empty default model
        ai.select_provider(AiProviderKind::AgyCli);
        assert_eq!(ai.effective_cli_command(), "agy");
        assert_eq!(ai.effective_model(), "");
        ai.cli_command = "C:\\tools\\agy.cmd".to_string();
        ai.cli_extra_args = "--no-stream".to_string();
        ai.model = "gemini-2.5-pro".to_string();

        // Switch to CodexCli: saves AgyCli, uses CodexCli defaults
        ai.select_provider(AiProviderKind::CodexCli);
        assert_eq!(ai.effective_cli_command(), "codex");
        assert_eq!(ai.effective_cli_extra_args(), "");
        assert_eq!(ai.effective_model(), "");
        ai.cli_command = "codex-custom".to_string();
        ai.cli_extra_args = "--sandbox read-only".to_string();

        // Switch to McpHttp: uses MCP default URL and custom prompt arg
        ai.select_provider(AiProviderKind::McpHttp);
        assert_eq!(ai.effective_base_url(), "http://localhost:3000/mcp");
        ai.base_url = "https://mcp.internal.example/rpc".to_string();
        ai.mcp_tool_name = "chat_assist".to_string();
        ai.mcp_prompt_arg = "query".to_string();
        assert_eq!(ai.effective_mcp_prompt_arg(), "query");

        // Switch back to AgyCli -> restores exact AgyCli command/args/model
        ai.select_provider(AiProviderKind::AgyCli);
        assert_eq!(ai.effective_cli_command(), "C:\\tools\\agy.cmd");
        assert_eq!(ai.effective_cli_extra_args(), "--no-stream");
        assert_eq!(ai.effective_model(), "gemini-2.5-pro");

        // Switch back to CodexCli -> restores exact CodexCli command/args
        ai.select_provider(AiProviderKind::CodexCli);
        assert_eq!(ai.effective_cli_command(), "codex-custom");
        assert_eq!(ai.effective_cli_extra_args(), "--sandbox read-only");
        assert_eq!(ai.effective_model(), "");

        // Switch back to McpHttp -> restores custom MCP base URL
        ai.select_provider(AiProviderKind::McpHttp);
        assert_eq!(ai.effective_base_url(), "https://mcp.internal.example/rpc");
        assert_eq!(ai.mcp_tool_name, "chat_assist");
    }

    #[test]
    fn cloudflare_provider_url_substitution_and_gateway_override() {
        assert_eq!(AiProviderKind::Cloudflare.id(), "cloudflare");
        assert_eq!(
            AiProviderKind::Cloudflare.display_name(),
            "Cloudflare Workers AI"
        );
        assert!(AiProviderKind::Cloudflare.requires_api_key());
        assert!(!AiProviderKind::Cloudflare.is_cli());
        assert!(!AiProviderKind::Cloudflare.is_mcp());
        assert_eq!(AiProviderKind::Cloudflare.default_cli_command(), "");
        assert_eq!(
            AiProviderKind::Cloudflare.default_model(),
            "@cf/meta/llama-3.3-70b-instruct-fp8-fast"
        );
        assert_eq!(AiProviderKind::Cloudflare.preset_models().len(), 5);

        let mut ai = AiConfig::default();
        ai.select_provider(AiProviderKind::Cloudflare);
        assert_eq!(
            ai.effective_base_url(),
            "https://api.cloudflare.com/client/v4/accounts/{ACCOUNT_ID}/ai/v1"
        );
        assert!(!ai.cloudflare_endpoint_ready());

        // Setting cloudflare_account_id auto-substitutes `{ACCOUNT_ID}`
        ai.cloudflare_account_id = "  cf_acct_987654  ".to_string();
        assert_eq!(
            ai.effective_base_url(),
            "https://api.cloudflare.com/client/v4/accounts/cf_acct_987654/ai/v1"
        );
        assert!(ai.cloudflare_endpoint_ready());

        // Custom Cloudflare AI Gateway URL overrides cleanly even without account_id
        ai.cloudflare_account_id.clear();
        ai.base_url = "https://gateway.ai.cloudflare.com/v1/my-acct/my-gw/compat".to_string();
        assert_eq!(
            ai.effective_base_url(),
            "https://gateway.ai.cloudflare.com/v1/my-acct/my-gw/compat"
        );
        assert!(ai.cloudflare_endpoint_ready());
    }

    #[test]
    fn mcp_server_config_defaults_clamping_and_connector_urls() {
        let mut cfg = AppConfig::default();
        assert!(!cfg.mcp_server.enabled);
        assert_eq!(cfg.mcp_server.port, 3847);
        assert_eq!(cfg.mcp_server.public_base_url, "");
        assert!(!cfg.mcp_server.allow_write_tools);
        assert_eq!(cfg.mcp_server.local_base_url(), "http://127.0.0.1:3847");
        assert_eq!(cfg.mcp_server.effective_origin(), "http://127.0.0.1:3847");
        assert_eq!(
            cfg.mcp_server.connector_url("secret123"),
            "http://127.0.0.1:3847/mcp?key=secret123"
        );
        assert_eq!(
            cfg.mcp_server.local_connector_url("secret123"),
            "http://127.0.0.1:3847/mcp?key=secret123"
        );
        assert_eq!(
            cfg.mcp_server.masked_connector_url(),
            "http://127.0.0.1:3847/mcp?key=***"
        );

        // Low privileged port clamps back to 3847; trailing slashes trimmed
        cfg.mcp_server.port = 80;
        cfg.mcp_server.public_base_url = "  https://chat.trycloudflare.com///  ".to_string();
        cfg.clamp_values();
        assert_eq!(cfg.mcp_server.port, 3847);
        assert_eq!(
            cfg.mcp_server.public_base_url,
            "https://chat.trycloudflare.com"
        );
        assert_eq!(
            cfg.mcp_server.connector_url("deadbeef"),
            "https://chat.trycloudflare.com/mcp?key=deadbeef"
        );
        assert_eq!(
            cfg.mcp_server.masked_connector_url(),
            "https://chat.trycloudflare.com/mcp?key=***"
        );

        // Deduplicates trailing `/mcp` if user pasted the full endpoint path
        cfg.mcp_server.public_base_url = "https://chat.trycloudflare.com/mcp/".to_string();
        assert_eq!(
            cfg.mcp_server.connector_url("deadbeef"),
            "https://chat.trycloudflare.com/mcp?key=deadbeef"
        );
        assert_eq!(
            cfg.mcp_server.masked_connector_url(),
            "https://chat.trycloudflare.com/mcp?key=***"
        );

        // Non-http(s) value safely falls back to loopback origin
        cfg.mcp_server.port = 4123;
        cfg.mcp_server.public_base_url = "ftp://example.com".to_string();
        assert_eq!(cfg.mcp_server.effective_origin(), "http://127.0.0.1:4123");
        assert_eq!(
            cfg.mcp_server.local_connector_url("abc"),
            "http://127.0.0.1:4123/mcp?key=abc"
        );
    }

    #[test]
    fn gemini_web_provider_defaults_presets_and_serde() {
        assert_eq!(AiProviderKind::GeminiWeb.id(), "gemini-web");
        assert_eq!(
            AiProviderKind::GeminiWeb.display_name(),
            "Gemini Web (Cookie)"
        );
        assert_eq!(
            AiProviderKind::GeminiWeb.default_base_url(),
            "https://gemini.google.com"
        );
        assert_eq!(AiProviderKind::GeminiWeb.default_model(), "gemini-3.6-flash");
        assert_eq!(
            AiProviderKind::GeminiWeb.preset_models(),
            &[
                "gemini-3.7-flash",
                "gemini-3.6-flash",
                "gemini-3.5-flash-thinking",
                "gemini-3.1-pro",
                "gemini-auto",
                "gemini-flash-lite",
            ]
        );
        assert!(!AiProviderKind::GeminiWeb.requires_api_key());
        assert!(!AiProviderKind::GeminiWeb.is_cli());
        assert!(!AiProviderKind::GeminiWeb.is_mcp());
        assert!(AiProviderKind::GeminiWeb.is_gemini_web());
        assert_eq!(AiProviderKind::GeminiWeb.default_cli_command(), "");
        assert_eq!(
            AiProviderKind::WEB_PROVIDERS,
            &[AiProviderKind::GeminiWeb, AiProviderKind::McpHttp]
        );

        let mut ai = AiConfig::default();
        assert_eq!(ai.gemini_web_auth_user, "");
        assert!(ai.gemini_web_temporary_chats);
        ai.select_provider(AiProviderKind::GeminiWeb);
        assert_eq!(ai.effective_base_url(), "https://gemini.google.com");
        assert_eq!(ai.effective_model(), "gemini-3.6-flash");

        ai.gemini_web_auth_user = "1".to_string();
        ai.gemini_web_temporary_chats = false;
        let json = serde_json::to_string(&ai).expect("serialize AiConfig");
        assert!(json.contains("\"gemini-web\""));
        let roundtrip: AiConfig = serde_json::from_str(&json).expect("deserialize AiConfig");
        assert_eq!(roundtrip.provider, AiProviderKind::GeminiWeb);
        assert_eq!(roundtrip.gemini_web_auth_user, "1");
        assert!(!roundtrip.gemini_web_temporary_chats);

        // Legacy AiConfig JSON without the new fields defaults cleanly
        let legacy: AiConfig =
            serde_json::from_str(r#"{"provider":"gemini-web"}"#).expect("parse legacy gemini-web");
        assert_eq!(legacy.provider, AiProviderKind::GeminiWeb);
        assert_eq!(legacy.gemini_web_auth_user, "");
        assert!(legacy.gemini_web_temporary_chats);
    }
}
