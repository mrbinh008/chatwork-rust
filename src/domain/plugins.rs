//! External Plugin Manifest, Discovery, Validation, Template Renderer, Importer,
//! Deleter & Sample Scaffolder (pure Rust, UI-independent).
//!
//! Supports both directory plugins (`%APPDATA%\Chatwork\plugins\<slug>\plugin.json`)
//! and single-file plugins (`%APPDATA%\Chatwork\plugins\<slug>.plugin.json`).
//! External theme contributions reuse `crate::domain::themes::LoadedThemePlugin`
//! so enabled plugin themes seamlessly integrate with the palette resolver and
//! Settings -> Appearance picker.

use crate::domain::themes::{
    parse_theme_plugin_json, sanitize_theme_slug, LoadedThemePlugin, ThemePluginManifest,
    THEME_PLUGIN_SCHEMA_VERSION,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const PLUGIN_SCHEMA_VERSION: u32 = 1;
pub const MAX_PLUGIN_MANIFEST_BYTES: usize = 512 * 1024;
pub const MAX_PLUGIN_ACTIONS_PER_KIND: usize = 32;
pub const MAX_PLUGIN_IMPORT_TOTAL_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_PLUGIN_IMPORT_FILES: usize = 64;

const MAX_PLUGIN_NAME_CHARS: usize = 80;
const MAX_SLASH_CMD_LEN: usize = 32;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn default_schema() -> u32 {
    PLUGIN_SCHEMA_VERSION
}

fn default_true() -> bool {
    true
}

fn default_dark() -> String {
    "dark".to_string()
}

/// Capabilities declared by a plugin manifest (`plugin.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PluginPermission {
    #[serde(rename = "theme.override")]
    ThemeOverride,
    #[serde(rename = "composer.insert")]
    ComposerInsert,
    #[serde(rename = "clipboard.write")]
    ClipboardWrite,
    #[serde(rename = "open.url")]
    OpenUrl,
    #[serde(rename = "exec.command")]
    ExecCommand,
}

impl PluginPermission {
    /// Canonical JSON permission identifier.
    #[allow(dead_code)]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ThemeOverride => "theme.override",
            Self::ComposerInsert => "composer.insert",
            Self::ClipboardWrite => "clipboard.write",
            Self::OpenUrl => "open.url",
            Self::ExecCommand => "exec.command",
        }
    }
}

/// Declarative action specification invoked from the composer or a message card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PluginActionSpec {
    InsertTemplate {
        template: String,
    },
    CopyTemplate {
        template: String,
    },
    OpenUrl {
        url: String,
    },
    RunCommand {
        program: String,
        #[serde(default)]
        args: Vec<String>,
    },
}

/// Action exposed in the message composer toolbar and/or as a `/slash` command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginComposerAction {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub slash_command: Option<String>,
    #[serde(default)]
    pub description: String,
    pub action: PluginActionSpec,
}

/// Action exposed in the per-message action menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginMessageAction {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    pub action: PluginActionSpec,
}

/// Embedded custom theme definition contributed by a plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginThemeContribution {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_dark")]
    pub base: String,
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
}

/// On-disk JSON v1 schema for external THK-Chat plugins (`plugin.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    #[serde(default = "default_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub min_app_version: String,
    #[serde(default = "default_true")]
    pub enabled_by_default: bool,
    #[serde(default)]
    pub permissions: Vec<PluginPermission>,
    #[serde(default)]
    pub theme: Option<PluginThemeContribution>,
    #[serde(default)]
    pub composer_actions: Vec<PluginComposerAction>,
    #[serde(default)]
    pub message_actions: Vec<PluginMessageAction>,
}

/// Validated plugin descriptor ready for runtime execution, theme resolution, and UI listing.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedPlugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub enabled_by_default: bool,
    pub permissions: Vec<PluginPermission>,
    pub theme: Option<LoadedThemePlugin>,
    pub composer_actions: Vec<PluginComposerAction>,
    pub message_actions: Vec<PluginMessageAction>,
    pub root_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub is_builtin_module: bool,
}

impl LoadedPlugin {
    /// Returns true if this plugin declares the requested permission.
    pub fn has_permission(&self, p: PluginPermission) -> bool {
        self.permissions.contains(&p)
    }

    /// Returns true if any composer or message action invokes an external command.
    pub fn has_script_actions(&self) -> bool {
        self.composer_actions
            .iter()
            .any(|a| matches!(a.action, PluginActionSpec::RunCommand { .. }))
            || self
                .message_actions
                .iter()
                .any(|a| matches!(a.action, PluginActionSpec::RunCommand { .. }))
    }

    /// Short capability badges summarizing what this plugin provides.
    pub fn capability_labels(&self) -> Vec<&'static str> {
        let mut labels = Vec::new();
        if self.theme.is_some() {
            labels.push("Theme");
        }
        if self
            .composer_actions
            .iter()
            .any(|a| a.slash_command.is_some())
        {
            labels.push("Slash Cmd");
        }
        if !self.composer_actions.is_empty() {
            labels.push("Composer");
        }
        if !self.message_actions.is_empty() {
            labels.push("Message");
        }
        if self.has_script_actions() {
            labels.push("Script");
        }
        labels
    }
}

/// Safe non-secret template and hook context variables passed to plugin actions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginTemplateVars {
    pub date: String,
    pub time: String,
    pub datetime: String,
    pub room_id: u64,
    pub room_name: String,
    pub user_name: String,
    pub draft: String,
    pub message_id: String,
    pub sender_name: String,
    pub message_body: String,
    pub message_url: String,
}

/// Default directory for user-installed external plugins: `%APPDATA%\Chatwork\plugins`.
pub fn plugins_dir() -> PathBuf {
    plugins_dir_in(&crate::config::AppConfig::data_dir())
}

/// External plugins directory inside a given application data directory.
pub fn plugins_dir_in(data_dir: &Path) -> PathBuf {
    data_dir.join("plugins")
}

/// Pure-Rust RFC 3986 URI component percent-encoder (unreserved: `A-Za-z0-9-_.~`).
pub fn percent_encode_uri_component(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

/// Render `{{var}}` and `{{var_encoded}}` placeholders in a single left-to-right pass
/// (prevents recursive substitution if user content contains `{{...}}`).
pub fn render_plugin_template(template: &str, vars: &PluginTemplateVars) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let mut rest = template;

    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];

        if after_open.starts_with('{') {
            out.push('{');
            rest = &rest[start + 1..];
            continue;
        }

        let Some(end) = after_open.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };

        let key = &after_open[..end];
        if let Some(nested) = key.find("{{") {
            // Emit literal prefix up to the nested `{{` so `{{{date}}}` renders `{<date>}`.
            out.push_str("{{");
            out.push_str(&key[..nested]);
            rest = &after_open[nested..];
            continue;
        }

        let replaced: Option<String> = match key {
            "date" => Some(vars.date.clone()),
            "time" => Some(vars.time.clone()),
            "datetime" => Some(vars.datetime.clone()),
            "room_id" => Some(vars.room_id.to_string()),
            "room_name" => Some(vars.room_name.clone()),
            "user_name" => Some(vars.user_name.clone()),
            "draft" => Some(vars.draft.clone()),
            "message_id" => Some(vars.message_id.clone()),
            "sender_name" => Some(vars.sender_name.clone()),
            "message_body" => Some(vars.message_body.clone()),
            "message_url" => Some(vars.message_url.clone()),
            "room_name_encoded" => Some(percent_encode_uri_component(&vars.room_name)),
            "user_name_encoded" => Some(percent_encode_uri_component(&vars.user_name)),
            "draft_encoded" => Some(percent_encode_uri_component(&vars.draft)),
            "message_body_encoded" => Some(percent_encode_uri_component(&vars.message_body)),
            "sender_name_encoded" => Some(percent_encode_uri_component(&vars.sender_name)),
            "message_url_encoded" => Some(percent_encode_uri_component(&vars.message_url)),
            _ => None,
        };

        if let Some(val) = replaced {
            out.push_str(&val);
        } else {
            out.push_str("{{");
            out.push_str(key);
            out.push_str("}}");
        }

        rest = &after_open[end + 2..];
    }

    out.push_str(rest);
    out
}

/// Strictly validate a rendered URL before opening it in an external browser.
/// Only `http://` and `https://` URLs with a valid host and zero control/whitespace chars pass.
pub fn validate_open_url(rendered_url: &str) -> Result<String, String> {
    if rendered_url.is_empty() {
        return Err("URL must not be empty".to_string());
    }
    if rendered_url
        .chars()
        .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("URL must not contain whitespace or control characters".to_string());
    }

    let lower = rendered_url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(format!(
            "Unsupported URL scheme in '{rendered_url}' (only http:// and https:// are allowed)"
        ));
    }

    let parsed = url::Url::parse(rendered_url)
        .map_err(|err| format!("Invalid URL '{rendered_url}': {err}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!(
            "Unsupported URL scheme '{}' (only http and https are allowed)",
            parsed.scheme()
        ));
    }
    if !parsed.has_host() {
        return Err(format!("URL '{rendered_url}' is missing a host"));
    }

    Ok(rendered_url.to_string())
}

/// Verify that a script or executable path argument stays strictly inside `plugin_root`.
/// Rejects absolute paths, drive prefixes, `..` traversal, control chars, and symlink escapes.
pub fn validate_script_arg_within_plugin(
    plugin_root: &Path,
    arg: &str,
) -> Result<PathBuf, String> {
    let trimmed = arg.trim();
    if trimmed.is_empty() {
        return Err("Script path must not be empty".to_string());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("Script path must not contain control characters".to_string());
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return Err(format!(
            "Script path '{trimmed}' must be relative to the plugin directory"
        ));
    }

    // Reject Windows drive-letter prefixes (e.g. "C:foo" or "C:\foo") on all platforms.
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(format!(
            "Script path '{trimmed}' must not contain a drive prefix"
        ));
    }

    let mut clean_rel = PathBuf::new();
    for raw_seg in trimmed.split(['/', '\\']) {
        if raw_seg.is_empty() || raw_seg == "." {
            continue;
        }
        if raw_seg == ".." {
            return Err(format!(
                "Script path '{trimmed}' must not traverse outside plugin directory ('..')"
            ));
        }
        clean_rel.push(raw_seg);
    }

    // Double-check with std::path::Path components as defense in depth.
    if clean_rel.as_os_str().is_empty() || clean_rel.is_absolute() {
        return Err(format!(
            "Script path '{trimmed}' must resolve to a relative file inside the plugin directory"
        ));
    }
    for comp in clean_rel.components() {
        match comp {
            Component::Normal(_) => {}
            _ => {
                return Err(format!(
                    "Script path '{trimmed}' contains disallowed path component"
                ));
            }
        }
    }

    let candidate = plugin_root.join(&clean_rel);

    // If plugin_root exists on disk, verify canonical containment to prevent symlink/junction escapes.
    if plugin_root.exists() {
        let canon_root = std::fs::canonicalize(plugin_root).map_err(|err| {
            format!(
                "Failed to resolve plugin root '{}': {err}",
                plugin_root.display()
            )
        })?;

        if candidate.exists() {
            let canon_candidate = std::fs::canonicalize(&candidate).map_err(|err| {
                format!(
                    "Failed to resolve script path '{}': {err}",
                    candidate.display()
                )
            })?;
            if !canon_candidate.starts_with(&canon_root) {
                return Err(format!(
                    "Script path '{trimmed}' resolves outside the plugin directory"
                ));
            }
        } else {
            // Verify nearest existing ancestor does not escape plugin_root via symlink.
            let mut ancestor = candidate.parent();
            while let Some(dir) = ancestor {
                if dir.exists() {
                    let canon_dir = std::fs::canonicalize(dir).map_err(|err| {
                        format!("Failed to resolve parent path '{}': {err}", dir.display())
                    })?;
                    if !canon_dir.starts_with(&canon_root) {
                        return Err(format!(
                            "Script path '{trimmed}' escapes the plugin directory"
                        ));
                    }
                    break;
                }
                ancestor = dir.parent();
            }
        }
    }

    Ok(candidate)
}

fn contains_path_traversal_chars(raw: &str) -> bool {
    raw.contains('/') || raw.contains('\\') || raw.contains("..")
}

fn normalize_slash_command(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let body = trimmed.strip_prefix('/').unwrap_or(trimmed);
    if body.is_empty() {
        return Err("Slash command must not be '/' alone".to_string());
    }
    if body.len() > MAX_SLASH_CMD_LEN {
        return Err(format!(
            "Slash command '/{body}' exceeds {MAX_SLASH_CMD_LEN} characters"
        ));
    }
    let lower = body.to_ascii_lowercase();
    if !lower
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err(format!(
            "Invalid slash command '{trimmed}' (allowed: ASCII letters, digits, '-' and '_')"
        ));
    }
    Ok(Some(format!("/{lower}")))
}

fn validate_action_spec(spec: &PluginActionSpec, action_id: &str) -> Result<PluginActionSpec, String> {
    match spec {
        PluginActionSpec::InsertTemplate { template } => {
            if template.is_empty() {
                return Err(format!(
                    "Action '{action_id}' insert_template must not be empty"
                ));
            }
            Ok(PluginActionSpec::InsertTemplate {
                template: template.clone(),
            })
        }
        PluginActionSpec::CopyTemplate { template } => {
            if template.is_empty() {
                return Err(format!(
                    "Action '{action_id}' copy_template must not be empty"
                ));
            }
            Ok(PluginActionSpec::CopyTemplate {
                template: template.clone(),
            })
        }
        PluginActionSpec::OpenUrl { url } => {
            let trimmed = url.trim();
            if trimmed.is_empty() {
                return Err(format!("Action '{action_id}' open_url must not be empty"));
            }
            if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
                return Err(format!(
                    "Action '{action_id}' open_url must not contain whitespace or control chars"
                ));
            }
            let lower = trimmed.to_ascii_lowercase();
            if !(lower.starts_with("https://") || lower.starts_with("http://")) {
                return Err(format!(
                    "Action '{action_id}' open_url must start with http:// or https://"
                ));
            }
            Ok(PluginActionSpec::OpenUrl {
                url: trimmed.to_string(),
            })
        }
        PluginActionSpec::RunCommand { program, args } => {
            let trimmed_prog = program.trim();
            if trimmed_prog.is_empty() {
                return Err(format!(
                    "Action '{action_id}' run_command 'program' must not be empty"
                ));
            }
            if trimmed_prog.chars().any(|c| c.is_control()) {
                return Err(format!(
                    "Action '{action_id}' run_command 'program' contains control characters"
                ));
            }
            for arg in args {
                if arg.chars().any(|c| c == '\0' || c == '\r' || c == '\n') {
                    return Err(format!(
                        "Action '{action_id}' run_command argument contains disallowed control character"
                    ));
                }
            }
            Ok(PluginActionSpec::RunCommand {
                program: trimmed_prog.to_string(),
                args: args.clone(),
            })
        }
    }
}

/// Parse and validate a JSON v1 external plugin manifest into a `LoadedPlugin`.
pub fn parse_plugin_manifest_json(
    raw: &str,
    root_dir: PathBuf,
    manifest_path: PathBuf,
    fallback_slug: Option<&str>,
) -> Result<LoadedPlugin, String> {
    if raw.len() > MAX_PLUGIN_MANIFEST_BYTES {
        return Err(format!(
            "Plugin manifest exceeds maximum size of {} KiB ({} bytes)",
            MAX_PLUGIN_MANIFEST_BYTES / 1024,
            raw.len()
        ));
    }

    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let manifest: PluginManifest =
        serde_json::from_str(stripped).map_err(|err| format!("Invalid plugin JSON: {err}"))?;

    if manifest.schema_version == 0 || manifest.schema_version > PLUGIN_SCHEMA_VERSION {
        return Err(format!(
            "Unsupported plugin schema_version {} (max supported: {})",
            manifest.schema_version, PLUGIN_SCHEMA_VERSION
        ));
    }

    let name = manifest.name.trim().to_string();
    if name.is_empty() {
        return Err("Plugin 'name' must not be empty".to_string());
    }
    if name.chars().count() > MAX_PLUGIN_NAME_CHARS {
        return Err(format!(
            "Plugin 'name' exceeds {MAX_PLUGIN_NAME_CHARS} characters"
        ));
    }

    let raw_id = manifest.id.trim();
    if !raw_id.is_empty() && contains_path_traversal_chars(raw_id) {
        return Err(format!(
            "Plugin 'id' '{raw_id}' must not contain '/', '\\', or '..'"
        ));
    }

    let id = {
        let from_id = sanitize_theme_slug(raw_id);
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
    if id.is_empty() {
        return Err("Could not derive a valid plugin id from id, folder/filename, or name".to_string());
    }

    // Deduplicate permissions while keeping declaration order.
    let mut permissions = Vec::with_capacity(manifest.permissions.len());
    let mut seen_perms = HashSet::new();
    for perm in manifest.permissions {
        if seen_perms.insert(perm) {
            permissions.push(perm);
        }
    }

    // Validate optional embedded theme contribution via the shared themes engine.
    let theme = if let Some(theme_contrib) = manifest.theme {
        let raw_theme_id = theme_contrib.id.trim();
        if !raw_theme_id.is_empty() && contains_path_traversal_chars(raw_theme_id) {
            return Err(format!(
                "Plugin theme 'id' '{raw_theme_id}' must not contain '/', '\\', or '..'"
            ));
        }
        let theme_manifest = ThemePluginManifest {
            schema_version: THEME_PLUGIN_SCHEMA_VERSION,
            id: if raw_theme_id.is_empty() {
                id.clone()
            } else {
                raw_theme_id.to_string()
            },
            name: theme_contrib.name,
            author: manifest.author.trim().to_string(),
            version: manifest.version.trim().to_string(),
            description: if theme_contrib.description.trim().is_empty() {
                manifest.description.trim().to_string()
            } else {
                theme_contrib.description.trim().to_string()
            },
            base: theme_contrib.base,
            colors: theme_contrib.colors,
        };
        let theme_json = serde_json::to_string(&theme_manifest)
            .map_err(|err| format!("Failed to serialize embedded theme manifest: {err}"))?;
        let loaded_theme = parse_theme_plugin_json(&theme_json, Some(&id), manifest_path.clone())
            .map_err(|err| format!("Invalid plugin theme: {err}"))?;
        Some(loaded_theme)
    } else {
        None
    };

    if manifest.composer_actions.len() > MAX_PLUGIN_ACTIONS_PER_KIND {
        return Err(format!(
            "Plugin defines {} composer_actions (max allowed: {MAX_PLUGIN_ACTIONS_PER_KIND})",
            manifest.composer_actions.len()
        ));
    }
    if manifest.message_actions.len() > MAX_PLUGIN_ACTIONS_PER_KIND {
        return Err(format!(
            "Plugin defines {} message_actions (max allowed: {MAX_PLUGIN_ACTIONS_PER_KIND})",
            manifest.message_actions.len()
        ));
    }

    let mut composer_actions = Vec::with_capacity(manifest.composer_actions.len());
    let mut seen_composer_ids = HashSet::new();
    let mut seen_slash_cmds = HashSet::new();
    for action in manifest.composer_actions {
        let action_id = action.id.trim().to_string();
        if action_id.is_empty() {
            return Err("Composer action 'id' must not be empty".to_string());
        }
        if !seen_composer_ids.insert(action_id.clone()) {
            return Err(format!("Duplicate composer action id '{action_id}'"));
        }
        let label = action.label.trim().to_string();
        if label.is_empty() {
            return Err(format!(
                "Composer action '{action_id}' 'label' must not be empty"
            ));
        }
        let slash_command = match action.slash_command {
            Some(ref raw_cmd) => {
                let normalized = normalize_slash_command(raw_cmd)?;
                if let Some(ref cmd) = normalized {
                    if !seen_slash_cmds.insert(cmd.clone()) {
                        return Err(format!("Duplicate slash command '{cmd}' in plugin '{id}'"));
                    }
                }
                normalized
            }
            None => None,
        };
        let validated_spec = validate_action_spec(&action.action, &action_id)?;
        composer_actions.push(PluginComposerAction {
            id: action_id,
            label,
            slash_command,
            description: action.description.trim().to_string(),
            action: validated_spec,
        });
    }

    let mut message_actions = Vec::with_capacity(manifest.message_actions.len());
    let mut seen_message_ids = HashSet::new();
    for action in manifest.message_actions {
        let action_id = action.id.trim().to_string();
        if action_id.is_empty() {
            return Err("Message action 'id' must not be empty".to_string());
        }
        if !seen_message_ids.insert(action_id.clone()) {
            return Err(format!("Duplicate message action id '{action_id}'"));
        }
        let label = action.label.trim().to_string();
        if label.is_empty() {
            return Err(format!(
                "Message action '{action_id}' 'label' must not be empty"
            ));
        }
        let validated_spec = validate_action_spec(&action.action, &action_id)?;
        message_actions.push(PluginMessageAction {
            id: action_id,
            label,
            description: action.description.trim().to_string(),
            action: validated_spec,
        });
    }

    Ok(LoadedPlugin {
        id,
        name,
        version: manifest.version.trim().to_string(),
        author: manifest.author.trim().to_string(),
        description: manifest.description.trim().to_string(),
        enabled_by_default: manifest.enabled_by_default,
        permissions,
        theme,
        composer_actions,
        message_actions,
        root_dir,
        manifest_path,
        is_builtin_module: false,
    })
}

fn strip_plugin_json_suffix(filename: &str) -> Option<&str> {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".plugin.json") && filename.len() > ".plugin.json".len() {
        Some(&filename[..filename.len() - ".plugin.json".len()])
    } else {
        None
    }
}

/// Load all valid external plugins from `%APPDATA%\Chatwork\plugins\`.
pub fn load_external_plugins() -> (Vec<LoadedPlugin>, Vec<String>) {
    load_external_plugins_in_dir(&plugins_dir())
}

/// Load all valid external plugins from `dir`.
/// Discovers both `dir/<subdir>/plugin.json` and single-file `dir/*.plugin.json`.
/// Returns `(loaded_plugins, non_fatal_error_messages)`.
pub fn load_external_plugins_in_dir(dir: &Path) -> (Vec<LoadedPlugin>, Vec<String>) {
    if !dir.exists() {
        return (Vec::new(), Vec::new());
    }

    let entries = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(err) => {
            return (
                Vec::new(),
                vec![format!(
                    "Failed to read plugins directory {}: {err}",
                    dir.display()
                )],
            );
        }
    };

    // (manifest_path, root_dir, fallback_slug)
    let mut candidates: Vec<(PathBuf, PathBuf, Option<String>)> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    for entry_res in entries {
        match entry_res {
            Ok(entry) => {
                let path = entry.path();
                let name_str = entry.file_name().to_string_lossy().to_string();
                if name_str.starts_with('.') {
                    continue;
                }

                if path.is_dir() {
                    let manifest_path = path.join("plugin.json");
                    if manifest_path.is_file() {
                        candidates.push((manifest_path, path, Some(name_str)));
                    }
                } else if path.is_file() {
                    if let Some(stem) = strip_plugin_json_suffix(&name_str) {
                        candidates.push((path, dir.to_path_buf(), Some(stem.to_string())));
                    }
                }
            }
            Err(err) => errors.push(format!("Failed to read plugins directory entry: {err}")),
        }
    }

    candidates.sort_by(|a, b| a.0.cmp(&b.0));

    let mut loaded: Vec<LoadedPlugin> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();

    for (manifest_path, root_dir, fallback_slug) in candidates {
        let display_name = manifest_path
            .strip_prefix(dir)
            .unwrap_or(&manifest_path)
            .display()
            .to_string();

        match std::fs::metadata(&manifest_path) {
            Ok(meta) if meta.len() as usize > MAX_PLUGIN_MANIFEST_BYTES => {
                errors.push(format!(
                    "{display_name}: exceeds max manifest size of {} KiB",
                    MAX_PLUGIN_MANIFEST_BYTES / 1024
                ));
                continue;
            }
            Ok(_) => {}
            Err(err) => {
                errors.push(format!("{display_name}: failed to read metadata: {err}"));
                continue;
            }
        }

        let raw = match std::fs::read_to_string(&manifest_path) {
            Ok(content) => content,
            Err(err) => {
                errors.push(format!("{display_name}: failed to read manifest: {err}"));
                continue;
            }
        };

        match parse_plugin_manifest_json(
            &raw,
            root_dir,
            manifest_path.clone(),
            fallback_slug.as_deref(),
        ) {
            Ok(plugin) => {
                if seen_ids.insert(plugin.id.clone()) {
                    loaded.push(plugin);
                } else {
                    errors.push(format!(
                        "{display_name}: duplicate plugin id '{}' skipped",
                        plugin.id
                    ));
                }
            }
            Err(err) => errors.push(format!("{display_name}: {err}")),
        }
    }

    loaded.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });

    (loaded, errors)
}

fn atomic_write_bytes(target_path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = target_path
        .parent()
        .ok_or_else(|| format!("Invalid target path {}", target_path.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|err| format!("Failed to create directory {}: {err}", parent.display()))?;

    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let fname = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let tmp_path = parent.join(format!(".{fname}.{}.{seq}.tmp", std::process::id()));
    std::fs::write(&tmp_path, bytes)
        .map_err(|err| format!("Failed to write temporary file {}: {err}", tmp_path.display()))?;
    if let Err(err) = std::fs::rename(&tmp_path, target_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "Failed to atomically save {}: {err}",
            target_path.display()
        ));
    }
    Ok(())
}

/// Validate and atomically install a standalone `plugin.json` into `%APPDATA%\Chatwork\plugins\<slug>\plugin.json`.
pub fn import_plugin_manifest_json(
    raw: &str,
    source_filename: Option<&str>,
) -> Result<LoadedPlugin, String> {
    import_plugin_manifest_json_in_dir(&plugins_dir(), raw, source_filename)
}

/// Validate and atomically install a standalone `plugin.json` into `dir/<slug>/plugin.json`.
pub fn import_plugin_manifest_json_in_dir(
    dir: &Path,
    raw: &str,
    source_filename: Option<&str>,
) -> Result<LoadedPlugin, String> {
    let fallback_slug = source_filename.and_then(|name| {
        let fname = Path::new(name).file_name().and_then(|s| s.to_str())?;
        if fname.eq_ignore_ascii_case("plugin.json") {
            return None;
        }
        if let Some(stem) = strip_plugin_json_suffix(fname) {
            return Some(stem);
        }
        Path::new(fname).file_stem().and_then(|s| s.to_str())
    });

    let mut loaded = parse_plugin_manifest_json(raw, PathBuf::new(), PathBuf::new(), fallback_slug)?;
    let plugin_dir = dir.join(&loaded.id);
    let target_manifest = plugin_dir.join("plugin.json");

    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    atomic_write_bytes(&target_manifest, stripped.as_bytes())?;

    loaded.root_dir = plugin_dir;
    loaded.manifest_path = target_manifest.clone();
    if let Some(ref mut theme) = loaded.theme {
        theme.file_path = target_manifest;
    }

    Ok(loaded)
}

fn collect_safe_plugin_files(
    source_root: &Path,
    current_dir: &Path,
    out_files: &mut Vec<(PathBuf, PathBuf)>,
    total_bytes: &mut u64,
) -> Result<(), String> {
    let entries = std::fs::read_dir(current_dir).map_err(|err| {
        format!(
            "Failed to read plugin directory {}: {err}",
            current_dir.display()
        )
    })?;

    let mut sorted_entries: Vec<PathBuf> = Vec::new();
    for entry_res in entries {
        let entry = entry_res.map_err(|err| format!("Failed to read directory entry: {err}"))?;
        sorted_entries.push(entry.path());
    }
    sorted_entries.sort();

    for path in sorted_entries {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        // Skip hidden files/folders (e.g. .git, .env, .DS_Store).
        if name.starts_with('.') {
            continue;
        }

        let meta = std::fs::symlink_metadata(&path)
            .map_err(|err| format!("Failed to inspect {}: {err}", path.display()))?;
        let ft = meta.file_type();
        // Strictly skip symlinks to avoid arbitrary host file exfiltration or cycles.
        if ft.is_symlink() {
            continue;
        }

        if ft.is_dir() {
            collect_safe_plugin_files(source_root, &path, out_files, total_bytes)?;
        } else if ft.is_file() {
            if out_files.len() >= MAX_PLUGIN_IMPORT_FILES {
                return Err(format!(
                    "Plugin directory exceeds maximum of {MAX_PLUGIN_IMPORT_FILES} files"
                ));
            }
            let size = meta.len();
            *total_bytes = total_bytes.saturating_add(size);
            if *total_bytes > MAX_PLUGIN_IMPORT_TOTAL_BYTES {
                return Err(format!(
                    "Plugin directory exceeds maximum total size of {} MiB",
                    MAX_PLUGIN_IMPORT_TOTAL_BYTES / (1024 * 1024)
                ));
            }
            let rel = path
                .strip_prefix(source_root)
                .map_err(|err| format!("Failed to compute relative path: {err}"))?
                .to_path_buf();
            out_files.push((rel, path));
        }
    }

    Ok(())
}

/// Validate and copy a plugin directory containing `plugin.json` into `%APPDATA%\Chatwork\plugins\<slug>\`.
pub fn import_plugin_directory(source_dir: &Path) -> Result<LoadedPlugin, String> {
    import_plugin_directory_in_dir(&plugins_dir(), source_dir)
}

/// Validate and safely copy a plugin directory containing `plugin.json` into `dest_plugins_dir/<slug>/`.
/// Skips hidden files and symlinks, enforcing max 4 MiB total size and max 64 files.
pub fn import_plugin_directory_in_dir(
    dest_plugins_dir: &Path,
    source_dir: &Path,
) -> Result<LoadedPlugin, String> {
    if !source_dir.is_dir() {
        return Err(format!(
            "Plugin source path '{}' is not a directory",
            source_dir.display()
        ));
    }

    let source_manifest = source_dir.join("plugin.json");
    let manifest_meta = std::fs::symlink_metadata(&source_manifest).map_err(|_| {
        format!(
            "Plugin directory '{}' does not contain plugin.json",
            source_dir.display()
        )
    })?;
    if manifest_meta.file_type().is_symlink() || !manifest_meta.is_file() {
        return Err("plugin.json must be a regular file (symlinks are not allowed)".to_string());
    }
    if manifest_meta.len() as usize > MAX_PLUGIN_MANIFEST_BYTES {
        return Err(format!(
            "plugin.json exceeds maximum size of {} KiB",
            MAX_PLUGIN_MANIFEST_BYTES / 1024
        ));
    }

    let raw_manifest = std::fs::read_to_string(&source_manifest)
        .map_err(|err| format!("Failed to read plugin.json: {err}"))?;
    let fallback_slug = source_dir.file_name().and_then(|s| s.to_str());
    let mut loaded = parse_plugin_manifest_json(
        &raw_manifest,
        source_dir.to_path_buf(),
        source_manifest.clone(),
        fallback_slug,
    )?;

    let mut files_to_copy = Vec::new();
    let mut total_bytes = 0u64;
    collect_safe_plugin_files(source_dir, source_dir, &mut files_to_copy, &mut total_bytes)?;

    std::fs::create_dir_all(dest_plugins_dir).map_err(|err| {
        format!(
            "Failed to create plugins directory {}: {err}",
            dest_plugins_dir.display()
        )
    })?;

    let target_dir = dest_plugins_dir.join(&loaded.id);
    if target_dir.exists() {
        let canon_src = std::fs::canonicalize(source_dir).ok();
        let canon_dst = std::fs::canonicalize(&target_dir).ok();
        if let (Some(src), Some(dst)) = (canon_src, canon_dst) {
            if src == dst || dst.starts_with(&src) {
                return Err(
                    "Cannot import a plugin directory into itself or its own subdirectory"
                        .to_string(),
                );
            }
        }
    }

    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let staging_dir = dest_plugins_dir.join(format!(
        ".import-{}-{}-{seq}",
        loaded.id,
        std::process::id()
    ));
    std::fs::create_dir_all(&staging_dir)
        .map_err(|err| format!("Failed to create staging directory: {err}"))?;

    for (rel, src_file) in files_to_copy {
        let dst_file = staging_dir.join(&rel);
        if let Some(parent) = dst_file.parent() {
            if let Err(err) = std::fs::create_dir_all(parent) {
                let _ = std::fs::remove_dir_all(&staging_dir);
                return Err(format!("Failed to create plugin subdirectory: {err}"));
            }
        }
        if let Err(err) = std::fs::copy(&src_file, &dst_file) {
            let _ = std::fs::remove_dir_all(&staging_dir);
            return Err(format!(
                "Failed to copy plugin file '{}': {err}",
                rel.display()
            ));
        }
    }

    if target_dir.exists() {
        if let Err(err) = std::fs::remove_dir_all(&target_dir) {
            let _ = std::fs::remove_dir_all(&staging_dir);
            return Err(format!(
                "Failed to replace existing plugin directory '{}': {err}",
                target_dir.display()
            ));
        }
    }
    if let Err(err) = std::fs::rename(&staging_dir, &target_dir) {
        let _ = std::fs::remove_dir_all(&staging_dir);
        return Err(format!(
            "Failed to finalize plugin installation into '{}': {err}",
            target_dir.display()
        ));
    }

    let final_manifest = target_dir.join("plugin.json");
    loaded.root_dir = target_dir;
    loaded.manifest_path = final_manifest.clone();
    if let Some(ref mut theme) = loaded.theme {
        theme.file_path = final_manifest;
    }

    Ok(loaded)
}

/// Delete a user-installed external plugin from `%APPDATA%\Chatwork\plugins\`.
pub fn delete_external_plugin(plugin_id: &str) -> Result<(), String> {
    delete_external_plugin_in_dir(&plugins_dir(), plugin_id)
}

/// Delete a user-installed external plugin (`<slug>/` or `<slug>.plugin.json`) from `dir`.
pub fn delete_external_plugin_in_dir(dir: &Path, plugin_id: &str) -> Result<(), String> {
    let trimmed = plugin_id.trim();
    if trimmed.is_empty()
        || contains_path_traversal_chars(trimmed)
        || sanitize_theme_slug(trimmed) != trimmed
    {
        return Err(format!("Invalid plugin ID '{plugin_id}'"));
    }

    let dir_target = dir.join(trimmed);
    let file_target = dir.join(format!("{trimmed}.plugin.json"));

    let mut removed = false;
    if dir_target.is_dir() {
        std::fs::remove_dir_all(&dir_target)
            .map_err(|err| format!("Failed to delete plugin directory '{trimmed}': {err}"))?;
        removed = true;
    }
    if file_target.is_file() {
        std::fs::remove_file(&file_target)
            .map_err(|err| format!("Failed to delete plugin file '{trimmed}.plugin.json': {err}"))?;
        removed = true;
    }

    if !removed {
        return Err(format!("Plugin '{trimmed}' not found"));
    }
    Ok(())
}

fn sample_plugin_manifest_json(for_windows: bool) -> String {
    let (script_desc, script_program, script_args) = if for_windows {
        (
            "Gọi script PowerShell ngoài trong thư mục plugin để xử lý draft",
            "powershell.exe",
            r#"[
          "-NoProfile",
          "-ExecutionPolicy",
          "Bypass",
          "-File",
          "scripts/transform.ps1"
        ]"#,
        )
    } else {
        (
            "Gọi script shell ngoài (/bin/sh) trong thư mục plugin để xử lý draft",
            "/bin/sh",
            r#"[
          "scripts/transform.sh"
        ]"#,
        )
    };

    SAMPLE_PLUGIN_JSON_TEMPLATE
        .replace("__SCRIPT_DESC__", script_desc)
        .replace("__SCRIPT_PROGRAM__", script_program)
        .replace("__SCRIPT_ARGS__", script_args)
}

const SAMPLE_PLUGIN_JSON_TEMPLATE: &str = r##"{
  "schema_version": 1,
  "id": "thk-sample-devkit",
  "name": "THK Sample DevKit",
  "version": "1.0.0",
  "author": "THK Developer",
  "description": "Khung plugin mẫu tích hợp Theme tùy chỉnh, Slash Commands, Composer Actions, Message Actions và Script Hook ngoài.",
  "min_app_version": "2.26.22",
  "enabled_by_default": true,
  "permissions": [
    "theme.override",
    "composer.insert",
    "clipboard.write",
    "open.url",
    "exec.command"
  ],
  "theme": {
    "id": "devkit-emerald",
    "name": "DevKit Emerald (Plugin)",
    "description": "Theme mẫu màu xanh ngọc bích trên nền Tokyo Night.",
    "base": "tokyo-night",
    "colors": {
      "header_bg": "#0B1220",
      "sidebar_bg": "#0F172A",
      "timeline_bg": "#111827",
      "room_info_bg": "#0B1220",
      "accent_primary": "#10B981",
      "accent_hover": "#34D399",
      "accent_soft": "#064E3B",
      "text_primary": "#F1F5F9"
    }
  },
  "composer_actions": [
    {
      "id": "daily-report",
      "label": "Daily Report",
      "slash_command": "/daily",
      "description": "Chèn mẫu báo cáo cuối ngày tự động điền ngày & tên phòng",
      "action": {
        "type": "insert_template",
        "template": "[info][title]Daily Report - {{date}} ({{room_name}})[/title]• Đã hoàn thành:\n• Kế hoạch tiếp theo:\n• Vướng mắc: Không[/info]"
      }
    },
    {
      "id": "meeting-notes",
      "label": "Biên bản họp",
      "slash_command": "/meeting",
      "description": "Chèn khung biên bản họp kèm ngày giờ, phòng và người ghi chú",
      "action": {
        "type": "insert_template",
        "template": "[info][title]Biên bản họp - {{date}} {{time}}[/title]Phòng: {{room_name}}\nNgười ghi chú: {{user_name}}\n[hr]1. Nội dung chính:\n2. Action items:\n[/info]"
      }
    },
    {
      "id": "format-upper-script",
      "label": "Chạy Script mẫu (Transform)",
      "slash_command": "/sample-script",
      "description": "__SCRIPT_DESC__",
      "action": {
        "type": "run_command",
        "program": "__SCRIPT_PROGRAM__",
        "args": __SCRIPT_ARGS__
      }
    }
  ],
  "message_actions": [
    {
      "id": "pack-ticket",
      "label": "Đóng gói Ticket [info]",
      "description": "Chuyển tin nhắn thành khối [info] đưa vào khung soạn tin",
      "action": {
        "type": "insert_template",
        "template": "[info][title]Ticket từ {{sender_name}} ({{room_name}})[/title]{{message_body}}\nLink: {{message_url}}[/info]"
      }
    },
    {
      "id": "copy-markdown",
      "label": "Copy dạng Markdown",
      "description": "Sao chép tin nhắn sang định dạng Markdown blockquote",
      "action": {
        "type": "copy_template",
        "template": "> **{{sender_name}}** ({{room_name}}):\n> {{message_body}}\n>\n> Source: {{message_url}}"
      }
    },
    {
      "id": "search-google",
      "label": "Tra cứu Google",
      "description": "Mở trình duyệt tìm kiếm nội dung tin nhắn trên Google",
      "action": {
        "type": "open_url",
        "url": "https://www.google.com/search?q={{message_body_encoded}}"
      }
    }
  ]
}
"##;

const SAMPLE_TRANSFORM_PS1: &str = r##"# THK-Chat Sample External Plugin Script Hook (PowerShell / Windows)
# Reads UTF-8 JSON from stdin and writes UTF-8 JSON to stdout.
[Console]::InputEncoding = [System.Text.Encoding]::UTF8
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$rawInput = [Console]::In.ReadToEnd()
if ([string]::IsNullOrWhiteSpace($rawInput)) {
    $payload = [PSCustomObject]@{}
} else {
    $payload = $rawInput | ConvertFrom-Json
}

$roomName = if ($payload.room_name) { [string]$payload.room_name } else { "Chatwork" }
$dateStr  = if ($payload.date) { [string]$payload.date } else { (Get-Date -Format "yyyy-MM-dd") }
$draft    = if ($payload.draft) { ([string]$payload.draft).Trim() } else { "" }
$draft    = ($draft -replace '(?i)^/sample-script(?:\s+|$)', '').Trim()

$replaceDraft = $false
if ([string]::IsNullOrWhiteSpace($draft)) {
    $body = "Không có nội dung draft — nhập nội dung trước khi chạy /sample-script."
} else {
    $body = $draft.ToUpperInvariant()
    $replaceDraft = $true
}

$formatted = "[info][title]THK Script Output - $dateStr ($roomName)[/title]$body[/info]"
$result = @{
    insert_text   = $formatted
    replace_draft = $replaceDraft
    toast         = "THK Sample Script đã chạy thành công!"
}

$result | ConvertTo-Json -Compress
"##;

const SAMPLE_TRANSFORM_SH: &str = r##"#!/bin/sh
# THK-Chat Sample External Plugin Script Hook (POSIX sh / macOS & Linux)
# Reads UTF-8 JSON from stdin and writes UTF-8 JSON to stdout.
set -eu

if command -v python3 >/dev/null 2>&1; then
  exec python3 -c '
import datetime, json, re, sys

raw = sys.stdin.read()
try:
    payload = json.loads(raw) if raw.strip() else {}
except Exception:
    payload = {}

room_name = str(payload.get("room_name") or "Chatwork")
date_str = str(payload.get("date") or datetime.date.today().isoformat())
draft = str(payload.get("draft") or "").strip()
draft = re.sub(r"^/sample-script(?:\s+|$)", "", draft, flags=re.IGNORECASE).strip()

if not draft:
    body = "Không có nội dung draft — nhập nội dung trước khi chạy /sample-script."
    replace_draft = False
else:
    body = draft.upper()
    replace_draft = True

formatted = f"[info][title]THK Script Output - {date_str} ({room_name})[/title]{body}[/info]"
out = {
    "insert_text": formatted,
    "replace_draft": replace_draft,
    "toast": "THK Sample Script đã chạy thành công!",
}
sys.stdout.write(json.dumps(out, ensure_ascii=False))
'
fi

# Pure POSIX sh fallback when python3 is unavailable
cat >/dev/null
DATE_STR="$(date +%Y-%m-%d 2>/dev/null || echo 'today')"
printf '{"insert_text":"[info][title]THK Script Output - %s[/title]Script hook đã chạy bằng /bin/sh (cài python3 để chuyển đổi draft đầy đủ).[/info]","replace_draft":false,"toast":"THK Sample Script đã chạy thành công!"}\n' "$DATE_STR"
"##;

const SAMPLE_README_MD: &str = r##"# THK Sample DevKit Plugin

Khung plugin mẫu cho **THK-Chat** (Windows & macOS) tích hợp đầy đủ:
- **Custom Theme**: `DevKit Emerald (Plugin)` kế thừa `tokyo-night`
- **Slash Commands & Composer Actions**: `/daily`, `/meeting`, `/sample-script`
- **Message Actions**: Đóng gói Ticket `[info]`, Copy Markdown, Tra cứu Google
- **External Script Hooks**: `scripts/transform.ps1` (Windows) & `scripts/transform.sh` (macOS/Unix) giao tiếp JSON qua stdin/stdout

## Cài đặt / Installation
1. Mở **Cài đặt -> Plugin -> + Cài Plugin** (hoặc sao chép thư mục này vào:
   - Windows: `%APPDATA%\Chatwork\plugins\thk-sample-devkit\`
   - macOS: `~/Library/Application Support/Chatwork/plugins/thk-sample-devkit/`).
2. Để chạy `/sample-script`, bật tùy chọn **Cho phép chạy Script ngoài** trong **Cài đặt -> Plugin**.

## Tùy biến / Customization
Chỉnh sửa `plugin.json` rồi bấm **Quét lại** trong **Cài đặt -> Plugin** để áp dụng ngay lập tức.
"##;

/// Scaffold the working `thk-sample-devkit` starter plugin into the user's plugins directory.
pub fn scaffold_sample_plugin() -> Result<LoadedPlugin, String> {
    scaffold_sample_plugin_in_dir(&plugins_dir())
}

/// Scaffold the working `thk-sample-devkit` starter plugin into `dir/thk-sample-devkit/`.
/// Writes both `scripts/transform.ps1` (Windows) and `scripts/transform.sh` (macOS/Unix, `0o755`),
/// and configures `plugin.json` to invoke the native script for the host OS.
pub fn scaffold_sample_plugin_in_dir(dir: &Path) -> Result<LoadedPlugin, String> {
    let plugin_dir = dir.join("thk-sample-devkit");
    let manifest_path = plugin_dir.join("plugin.json");
    let ps1_script_path = plugin_dir.join("scripts").join("transform.ps1");
    let sh_script_path = plugin_dir.join("scripts").join("transform.sh");
    let readme_path = plugin_dir.join("README.md");

    let manifest_json = sample_plugin_manifest_json(cfg!(windows));
    let sh_bytes = SAMPLE_TRANSFORM_SH.replace("\r\n", "\n");

    atomic_write_bytes(&manifest_path, manifest_json.as_bytes())?;
    atomic_write_bytes(&ps1_script_path, SAMPLE_TRANSFORM_PS1.as_bytes())?;
    atomic_write_bytes(&sh_script_path, sh_bytes.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&sh_script_path, std::fs::Permissions::from_mode(0o755))
            .map_err(|err| format!("Failed to mark transform.sh executable: {err}"))?;
    }
    atomic_write_bytes(&readme_path, SAMPLE_README_MD.as_bytes())?;

    parse_plugin_manifest_json(
        &manifest_json,
        plugin_dir,
        manifest_path,
        Some("thk-sample-devkit"),
    )
}

/// Collect embedded `LoadedThemePlugin` contributions from all enabled plugins.
pub fn active_plugin_themes(
    plugins: &[LoadedPlugin],
    disabled_plugins: &HashSet<String>,
) -> Vec<LoadedThemePlugin> {
    let mut out = Vec::new();
    let mut seen_theme_ids = HashSet::new();
    for plugin in plugins {
        if disabled_plugins.contains(&plugin.id) {
            continue;
        }
        if let Some(ref theme) = plugin.theme {
            if seen_theme_ids.insert(theme.id.clone()) {
                out.push(theme.clone());
            }
        }
    }
    out
}

/// Find the first enabled plugin composer action whose slash command matches the leading token
/// of `draft` (e.g. `"/daily"` or `"/daily something"`, case-insensitive).
pub fn find_matching_slash_command<'a>(
    draft: &str,
    plugins: &'a [LoadedPlugin],
    disabled_plugins: &HashSet<String>,
) -> Option<(&'a LoadedPlugin, &'a PluginComposerAction)> {
    let trimmed = draft.trim();
    if !trimmed.starts_with('/') {
        return None;
    }
    let token = trimmed.split_whitespace().next()?;

    for plugin in plugins {
        if disabled_plugins.contains(&plugin.id) {
            continue;
        }
        for action in &plugin.composer_actions {
            if let Some(ref cmd) = action.slash_command {
                if cmd.eq_ignore_ascii_case(token) {
                    return Some((plugin, action));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "thk_chat_plugins_test_{tag}_{}_{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[test]
    fn percent_encode_uri_component_handles_ascii_and_vietnamese() {
        assert_eq!(percent_encode_uri_component("abc-123_4.5~"), "abc-123_4.5~");
        assert_eq!(
            percent_encode_uri_component("hello world & x=1"),
            "hello%20world%20%26%20x%3D1"
        );
        assert_eq!(
            percent_encode_uri_component("Xin chào"),
            "Xin%20ch%C3%A0o"
        );
    }

    #[test]
    fn render_plugin_template_replaces_all_vars_single_pass() {
        let vars = PluginTemplateVars {
            date: "2026-12-18".into(),
            time: "09:45".into(),
            datetime: "2026-12-18 09:45".into(),
            room_id: 123456,
            room_name: "Team Dev & QA".into(),
            user_name: "Nguyễn Văn A".into(),
            draft: "check {{room_name}} now".into(),
            message_id: "998877".into(),
            sender_name: "Trần B".into(),
            message_body: "Báo cáo {{draft}} lỗi".into(),
            message_url: "https://www.chatwork.com/#!rid123456-998877".into(),
        };

        let tpl = "{{date}}|{{time}}|{{datetime}}|{{room_id}}|{{room_name}}|{{user_name}}|{{draft}}|{{message_id}}|{{sender_name}}|{{message_body}}|{{message_url}}|{{unknown}}";
        let rendered = render_plugin_template(tpl, &vars);
        assert_eq!(
            rendered,
            "2026-12-18|09:45|2026-12-18 09:45|123456|Team Dev & QA|Nguyễn Văn A|check {{room_name}} now|998877|Trần B|Báo cáo {{draft}} lỗi|https://www.chatwork.com/#!rid123456-998877|{{unknown}}"
        );

        let url_tpl = "https://example.com/?r={{room_name_encoded}}&d={{draft_encoded}}&m={{message_body_encoded}}&s={{sender_name_encoded}}&u={{message_url_encoded}}";
        let rendered_url = render_plugin_template(url_tpl, &vars);
        assert!(rendered_url.contains("r=Team%20Dev%20%26%20QA"));
        assert!(rendered_url.contains("d=check%20%7B%7Broom_name%7D%7D%20now"));
        assert!(rendered_url.contains("s=Tr%E1%BA%A7n%20B"));
        assert!(validate_open_url(&rendered_url).is_ok());

        // Triple braces preserve outer literal brace.
        assert_eq!(render_plugin_template("{{{date}}}", &vars), "{2026-12-18}");
    }

    #[test]
    fn validate_open_url_enforces_http_https_and_rejects_unsafe_schemes() {
        assert!(validate_open_url("https://www.google.com/search?q=hello%20world").is_ok());
        assert!(validate_open_url("http://localhost:3000/test").is_ok());

        assert!(validate_open_url("").is_err());
        assert!(validate_open_url("javascript:alert(1)").is_err());
        assert!(validate_open_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_open_url("cmd://calc").is_err());
        assert!(validate_open_url("https://example.com/with space").is_err());
        assert!(validate_open_url("https://example.com/a\nb").is_err());
        assert!(validate_open_url("https://").is_err());
    }

    #[test]
    fn validate_script_arg_within_plugin_blocks_traversal_and_absolute_paths() {
        let root = temp_test_dir("script_guard");
        let scripts_dir = root.join("scripts");
        std::fs::create_dir_all(&scripts_dir).unwrap();
        let script_file = scripts_dir.join("transform.ps1");
        std::fs::write(&script_file, "# ok").unwrap();

        let ok = validate_script_arg_within_plugin(&root, "scripts/transform.ps1").unwrap();
        assert_eq!(ok, root.join("scripts").join("transform.ps1"));

        assert!(validate_script_arg_within_plugin(&root, "../escape.ps1").is_err());
        assert!(validate_script_arg_within_plugin(&root, "scripts/../../escape.ps1").is_err());
        assert!(validate_script_arg_within_plugin(&root, r"..\escape.ps1").is_err());
        assert!(validate_script_arg_within_plugin(&root, "/etc/passwd").is_err());
        assert!(validate_script_arg_within_plugin(&root, r"C:\Windows\System32\cmd.exe").is_err());
        assert!(validate_script_arg_within_plugin(&root, ".").is_err());
        assert!(validate_script_arg_within_plugin(&root, "").is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_plugin_manifest_json_validates_schema_slash_and_theme() {
        let win_manifest = sample_plugin_manifest_json(true);
        let loaded = parse_plugin_manifest_json(
            &win_manifest,
            PathBuf::from("plugins/thk-sample-devkit"),
            PathBuf::from("plugins/thk-sample-devkit/plugin.json"),
            None,
        )
        .expect("Windows sample manifest must parse");

        assert_eq!(loaded.id, "thk-sample-devkit");
        assert_eq!(loaded.name, "THK Sample DevKit");
        assert!(!loaded.is_builtin_module);
        assert!(loaded.has_permission(PluginPermission::ThemeOverride));
        assert!(loaded.has_permission(PluginPermission::ExecCommand));
        assert!(loaded.has_script_actions());
        assert_eq!(
            loaded.capability_labels(),
            vec!["Theme", "Slash Cmd", "Composer", "Message", "Script"]
        );
        match &loaded.composer_actions[2].action {
            PluginActionSpec::RunCommand { program, args } => {
                assert_eq!(program, "powershell.exe");
                assert!(args.iter().any(|a| a == "scripts/transform.ps1"));
            }
            other => panic!("expected RunCommand, got {other:?}"),
        }

        // Also validate the macOS/Unix manifest variant on every host OS.
        let unix_manifest = sample_plugin_manifest_json(false);
        let loaded_unix = parse_plugin_manifest_json(
            &unix_manifest,
            PathBuf::from("plugins/thk-sample-devkit"),
            PathBuf::from("plugins/thk-sample-devkit/plugin.json"),
            None,
        )
        .expect("macOS/Unix sample manifest must parse");
        match &loaded_unix.composer_actions[2].action {
            PluginActionSpec::RunCommand { program, args } => {
                assert_eq!(program, "/bin/sh");
                assert_eq!(args, &vec!["scripts/transform.sh".to_string()]);
            }
            other => panic!("expected RunCommand, got {other:?}"),
        }

        let theme = loaded.theme.as_ref().expect("embedded theme must load");
        assert_eq!(theme.id, "plugin:devkit-emerald");
        assert_eq!(theme.base, "tokyo-night");
        assert!(theme.is_dark);
        assert!(theme.colors.contains_key("accent_primary"));

        // Slash command normalization: leading slash added + lowercased.
        let slash_json = r#"{
            "schema_version": 1,
            "id": "my-cmd-plugin",
            "name": "Slash Normalizer",
            "composer_actions": [{
                "id": "act-1",
                "label": "Run",
                "slash_command": "My_Cmd",
                "action": { "type": "insert_template", "template": "hi" }
            }]
        }"#;
        let parsed = parse_plugin_manifest_json(
            slash_json,
            PathBuf::new(),
            PathBuf::new(),
            None,
        )
        .unwrap();
        assert_eq!(
            parsed.composer_actions[0].slash_command.as_deref(),
            Some("/my_cmd")
        );

        // Reject unsupported schema version.
        let bad_schema = r#"{"schema_version": 2, "name": "Future"}"#;
        assert!(parse_plugin_manifest_json(bad_schema, PathBuf::new(), PathBuf::new(), None).is_err());

        // Reject invalid slash command with spaces.
        let bad_slash = r#"{
            "schema_version": 1,
            "name": "Bad Slash",
            "composer_actions": [{
                "id": "a1",
                "label": "Bad",
                "slash_command": "/two words",
                "action": { "type": "insert_template", "template": "x" }
            }]
        }"#;
        assert!(parse_plugin_manifest_json(bad_slash, PathBuf::new(), PathBuf::new(), None).is_err());

        // Reject path traversal in id.
        let bad_id = r#"{"schema_version": 1, "id": "../evil", "name": "Evil"}"#;
        assert!(parse_plugin_manifest_json(bad_id, PathBuf::new(), PathBuf::new(), None).is_err());

        // Reject invalid hex color in embedded theme.
        let bad_theme = r#"{
            "schema_version": 1,
            "name": "Bad Theme",
            "theme": {
                "name": "Broken",
                "base": "dark",
                "colors": { "accent_primary": "not-a-hex" }
            }
        }"#;
        assert!(parse_plugin_manifest_json(bad_theme, PathBuf::new(), PathBuf::new(), None).is_err());
    }

    #[test]
    fn scaffold_discover_import_slash_themes_and_delete_roundtrip() {
        let dir = temp_test_dir("roundtrip");

        // 1. Scaffold starter plugin (writes both Windows .ps1 and macOS/Unix .sh hooks).
        let sample = scaffold_sample_plugin_in_dir(&dir).expect("scaffold sample plugin");
        assert_eq!(sample.id, "thk-sample-devkit");
        assert!(dir.join("thk-sample-devkit/plugin.json").is_file());
        assert!(dir.join("thk-sample-devkit/scripts/transform.ps1").is_file());
        let sh_path = dir.join("thk-sample-devkit/scripts/transform.sh");
        assert!(sh_path.is_file());
        let sh_content = std::fs::read_to_string(&sh_path).expect("read transform.sh");
        assert!(sh_content.starts_with("#!/bin/sh\n"));
        assert!(!sh_content.contains('\r'), "transform.sh must use LF line endings");
        assert!(dir.join("thk-sample-devkit/README.md").is_file());
        match &sample.composer_actions[2].action {
            PluginActionSpec::RunCommand { program, args } => {
                if cfg!(windows) {
                    assert_eq!(program, "powershell.exe");
                    assert!(args.iter().any(|a| a == "scripts/transform.ps1"));
                } else {
                    assert_eq!(program, "/bin/sh");
                    assert_eq!(args, &vec!["scripts/transform.sh".to_string()]);
                }
            }
            other => panic!("expected RunCommand, got {other:?}"),
        }

        // 2. Also add a direct single-file *.plugin.json plugin.
        let single_file = dir.join("quick-note.plugin.json");
        std::fs::write(
            &single_file,
            r#"{
                "schema_version": 1,
                "name": "Alpha Quick Note",
                "permissions": ["composer.insert"],
                "composer_actions": [{
                    "id": "note",
                    "label": "Quick Note",
                    "slash_command": "/note",
                    "action": { "type": "insert_template", "template": "[info]Note {{date}}[/info]" }
                }]
            }"#,
        )
        .unwrap();

        // 3. Load both plugins deterministically sorted by name.
        let (loaded, errors) = load_external_plugins_in_dir(&dir);
        assert!(errors.is_empty(), "unexpected errors: {errors:?}");
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].id, "quick-note");
        assert_eq!(loaded[1].id, "thk-sample-devkit");

        // 4. Active themes & slash command matching respect disabled set.
        let mut disabled = HashSet::new();
        assert_eq!(active_plugin_themes(&loaded, &disabled).len(), 1);
        let (p, act) = find_matching_slash_command("/daily my update", &loaded, &disabled)
            .expect("should match /daily");
        assert_eq!(p.id, "thk-sample-devkit");
        assert_eq!(act.id, "daily-report");
        assert!(find_matching_slash_command("/daily2", &loaded, &disabled).is_none());

        disabled.insert("thk-sample-devkit".to_string());
        assert!(active_plugin_themes(&loaded, &disabled).is_empty());
        assert!(find_matching_slash_command("/daily", &loaded, &disabled).is_none());
        assert!(find_matching_slash_command("/NOTE", &loaded, &disabled).is_some());

        // 5. Import a plugin directory into a second plugins directory (skipping hidden files).
        let dest_dir = temp_test_dir("import_dest");
        let hidden_dir = dir.join("thk-sample-devkit").join(".git");
        std::fs::create_dir_all(&hidden_dir).unwrap();
        std::fs::write(hidden_dir.join("config"), "secret").unwrap();

        let imported =
            import_plugin_directory_in_dir(&dest_dir, &dir.join("thk-sample-devkit"))
                .expect("import directory");
        assert_eq!(imported.id, "thk-sample-devkit");
        assert!(dest_dir.join("thk-sample-devkit/scripts/transform.ps1").is_file());
        assert!(dest_dir.join("thk-sample-devkit/scripts/transform.sh").is_file());
        assert!(!dest_dir.join("thk-sample-devkit/.git").exists());

        // 6. Import a standalone manifest JSON.
        let imported_json = import_plugin_manifest_json_in_dir(
            &dest_dir,
            r#"{"schema_version": 1, "name": "Solo Tool", "permissions": ["clipboard.write"]}"#,
            Some("plugin.json"),
        )
        .expect("import standalone json");
        assert_eq!(imported_json.id, "solo-tool");
        assert!(dest_dir.join("solo-tool/plugin.json").is_file());

        // 7. Delete both directory & single-file plugins; reject traversal IDs.
        assert!(delete_external_plugin_in_dir(&dir, "../escape").is_err());
        assert!(delete_external_plugin_in_dir(&dir, "a/b").is_err());
        delete_external_plugin_in_dir(&dir, "thk-sample-devkit").expect("delete dir plugin");
        delete_external_plugin_in_dir(&dir, "quick-note").expect("delete single-file plugin");
        assert!(!dir.join("thk-sample-devkit").exists());
        assert!(!single_file.exists());

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dest_dir);
    }
}
