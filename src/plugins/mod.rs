//! Native Rust Module Framework & External Plugin Action Runtime for THK-Chat.
//!
//! This module provides two complementary extensibility layers:
//! 1. **Native Rust Feature Modules (`AppModule` + `ModuleRegistry`)**: compile-time
//!    Rust modules implementing `AppModule` and registered in `ModuleRegistry::with_builtin_modules()`.
//!    See `src/plugins/sample_module.rs` for a complete, documented starter template.
//! 2. **External Declarative & Script Plugins (`execute_plugin_action`)**: executes
//!    actions contributed by JSON plugins in `%APPDATA%/Chatwork/plugins/<slug>/plugin.json`:
//!    - `InsertTemplate` / `CopyTemplate` / `OpenUrl` (with strict `http(s)://` validation)
//!    - `RunCommand` (strictly gated behind `allow_script_execution` + `exec.command` permission +
//!      allowlisted runtime / in-plugin binary check + `CREATE_NO_WINDOW` + 15s hard timeout +
//!      Windows process-tree termination + 64 KiB stdout cap + zero session/cookie exposure).

pub mod sample_module;

use crate::domain::plugins::{
    render_plugin_template, validate_open_url, validate_script_arg_within_plugin, LoadedPlugin,
    PluginActionSpec, PluginPermission, PluginTemplateVars,
};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// Hard wall-clock timeout for external plugin script hooks.
pub const PLUGIN_SCRIPT_TIMEOUT_SECS: u64 = 15;
/// Maximum UTF-8 bytes captured from a plugin script's stdout (prevents runaway memory usage).
pub const MAX_PLUGIN_SCRIPT_STDOUT_BYTES: usize = 64 * 1024;
/// Maximum UTF-8 bytes captured from a plugin script's stderr for diagnostics.
const MAX_PLUGIN_SCRIPT_STDERR_BYTES: usize = 16 * 1024;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Allowlisted interpreter/runtime commands permitted for `RunCommand` plugin hooks
/// (including standard POSIX shells for macOS/Unix plugins).
/// Any other `program` MUST resolve to a regular file strictly inside `plugin.root_dir`.
const ALLOWED_SCRIPT_RUNTIMES: &[&str] = &[
    "powershell.exe",
    "powershell",
    "pwsh",
    "pwsh.exe",
    "sh",
    "/bin/sh",
    "bash",
    "/bin/bash",
    "zsh",
    "/bin/zsh",
    "python",
    "python.exe",
    "python3",
    "python3.exe",
    "node",
    "node.exe",
    "deno",
    "deno.exe",
    "bun",
    "bun.exe",
];

/// Runtime context passed into both native `AppModule`s and external plugin action executors.
///
/// Deliberately contains ONLY safe workspace/message text metadata (`vars`) and plugin directory
/// metadata — NEVER Chatwork session cookies, `_t` tokens, or AI API keys.
#[derive(Debug, Clone, Default)]
pub struct PluginExecutionContext {
    pub vars: PluginTemplateVars,
    pub plugin_root_dir: Option<PathBuf>,
    pub allow_script_execution: bool,
}

/// Structured side-effect outcome returned by a plugin or native module action.
/// The UI shell (`src/ui/mod.rs`) applies each populated field cleanly on the main thread.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginActionOutcome {
    pub insert_text: Option<String>,
    pub replace_draft: bool,
    pub copy_text: Option<String>,
    pub open_url: Option<String>,
    pub toast: Option<String>,
}

/// Native Rust extensibility contract for built-in THK-Chat feature modules.
///
/// To add a new native module:
/// 1. Copy `src/plugins/sample_module.rs` to `src/plugins/<your_module>.rs`.
/// 2. Implement `AppModule` for your struct.
/// 3. Declare `pub mod <your_module>;` here and add one `registry.register(...)` line
///    inside `ModuleRegistry::with_builtin_modules()`.
pub trait AppModule: Send + Sync {
    /// Stable unique identifier matching `metadata().id`.
    fn id(&self) -> &'static str;

    /// Declarative descriptor exposed in Settings -> Plugins, Composer toolbar, and Message menus.
    fn metadata(&self) -> LoadedPlugin;

    /// Execute one of the actions advertised in `metadata()`.
    fn execute(
        &self,
        action_id: &str,
        ctx: &PluginExecutionContext,
    ) -> Result<PluginActionOutcome, String>;
}

/// Registry holding all compiled-in native Rust `AppModule` implementations.
pub struct ModuleRegistry {
    modules: Vec<Box<dyn AppModule>>,
}

impl Default for ModuleRegistry {
    fn default() -> Self {
        Self::with_builtin_modules()
    }
}

impl ModuleRegistry {
    /// Create an empty registry (useful in unit tests).
    pub fn new() -> Self {
        Self {
            modules: Vec::new(),
        }
    }

    /// Register a native Rust `AppModule` implementation.
    pub fn register(&mut self, module: Box<dyn AppModule>) {
        self.modules.push(module);
    }

    /// Build the default registry populated with all built-in THK-Chat native modules.
    pub fn with_builtin_modules() -> Self {
        let mut registry = Self::new();
        registry.register(Box::new(sample_module::SampleQuickToolsModule));
        registry
    }

    /// Return `LoadedPlugin` manifests for every registered native module.
    pub fn list_manifests(&self) -> Vec<LoadedPlugin> {
        self.modules.iter().map(|m| m.metadata()).collect()
    }

    /// Dispatch `action_id` to the registered native module matching `plugin_id`.
    /// Returns `None` if no native module has `id() == plugin_id`.
    pub fn execute_module_action(
        &self,
        plugin_id: &str,
        action_id: &str,
        ctx: &PluginExecutionContext,
    ) -> Option<Result<PluginActionOutcome, String>> {
        self.modules
            .iter()
            .find(|m| m.id() == plugin_id)
            .map(|m| m.execute(action_id, ctx))
    }
}

/// JSON payload written to an external plugin script's UTF-8 stdin.
/// Explicitly excludes any credentials, cookies, tokens, or unrelated local paths.
#[derive(Debug, Serialize)]
struct PluginHookInput<'a> {
    action_id: &'a str,
    room_id: u64,
    room_name: &'a str,
    user_name: &'a str,
    draft: &'a str,
    message_id: &'a str,
    sender_name: &'a str,
    message_body: &'a str,
    message_url: &'a str,
    date: &'a str,
    time: &'a str,
    datetime: &'a str,
}

/// Optional structured JSON response returned by an external plugin script on stdout.
#[derive(Debug, Deserialize, Default)]
struct PluginHookOutput {
    #[serde(default)]
    insert_text: Option<String>,
    #[serde(default)]
    replace_draft: bool,
    #[serde(default)]
    copy_text: Option<String>,
    #[serde(default)]
    open_url: Option<String>,
    #[serde(default)]
    toast: Option<String>,
}

/// Unified async executor for BOTH built-in native Rust modules and external plugins.
pub async fn execute_plugin_action(
    plugin: LoadedPlugin,
    action_id: String,
    spec: PluginActionSpec,
    ctx: PluginExecutionContext,
) -> Result<PluginActionOutcome, String> {
    if plugin.is_builtin_module {
        let registry = ModuleRegistry::with_builtin_modules();
        return registry
            .execute_module_action(&plugin.id, &action_id, &ctx)
            .unwrap_or_else(|| {
                Err(format!(
                    "Không tìm thấy module tích hợp '{}' trong hệ thống.",
                    plugin.id
                ))
            });
    }

    match spec {
        PluginActionSpec::InsertTemplate { template } => {
            if !plugin.permissions.is_empty()
                && !plugin.has_permission(PluginPermission::ComposerInsert)
            {
                return Err(format!(
                    "Plugin '{}' chưa khai báo quyền 'composer.insert'.",
                    plugin.name
                ));
            }
            let rendered = render_plugin_template(&template, &ctx.vars);
            Ok(PluginActionOutcome {
                insert_text: Some(rendered),
                replace_draft: false,
                copy_text: None,
                open_url: None,
                toast: Some(format!("Đã áp dụng mẫu từ plugin '{}'.", plugin.name)),
            })
        }
        PluginActionSpec::CopyTemplate { template } => {
            if !plugin.permissions.is_empty()
                && !plugin.has_permission(PluginPermission::ClipboardWrite)
            {
                return Err(format!(
                    "Plugin '{}' chưa khai báo quyền 'clipboard.write'.",
                    plugin.name
                ));
            }
            let rendered = render_plugin_template(&template, &ctx.vars);
            Ok(PluginActionOutcome {
                insert_text: None,
                replace_draft: false,
                copy_text: Some(rendered),
                open_url: None,
                toast: Some(format!("Đã sao chép từ plugin '{}'.", plugin.name)),
            })
        }
        PluginActionSpec::OpenUrl { url } => {
            if !plugin.permissions.is_empty() && !plugin.has_permission(PluginPermission::OpenUrl) {
                return Err(format!(
                    "Plugin '{}' chưa khai báo quyền 'open.url'.",
                    plugin.name
                ));
            }
            let rendered = render_plugin_template(&url, &ctx.vars);
            let safe_url = validate_open_url(&rendered)?;
            Ok(PluginActionOutcome {
                insert_text: None,
                replace_draft: false,
                copy_text: None,
                open_url: Some(safe_url),
                toast: None,
            })
        }
        PluginActionSpec::RunCommand { program, args } => {
            // Security Gate 1: explicit global user opt-in in Settings -> Plugins.
            if !ctx.allow_script_execution {
                return Err(
                    "Chạy script ngoài đang tắt. Hãy bật \"Cho phép chạy Script ngoài\" trong Cài đặt → Plugin để thực thi hành động này."
                        .to_string(),
                );
            }
            // Security Gate 2: manifest must explicitly declare `exec.command`.
            if !plugin.has_permission(PluginPermission::ExecCommand) {
                return Err(format!(
                    "Plugin '{}' chưa khai báo quyền 'exec.command'.",
                    plugin.name
                ));
            }
            // Security Gate 3: validate plugin working directory, program allowlist / in-plugin binary,
            // and reject path traversal arguments escaping `plugin_root`.
            let plugin_root = ctx
                .plugin_root_dir
                .clone()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| plugin.root_dir.clone());
            if !plugin_root.is_dir() {
                return Err(format!(
                    "Không tìm thấy thư mục gốc của plugin '{}'.",
                    plugin.name
                ));
            }
            let resolved_program = validate_script_program(&plugin_root, &program)?;
            validate_script_args(&plugin_root, &args)?;

            let payload_json = build_plugin_hook_input_json(&action_id, &ctx.vars)?;
            let plugin_name = plugin.name.clone();

            tokio::task::spawn_blocking(move || {
                run_plugin_script_blocking(
                    &plugin_name,
                    &plugin_root,
                    &resolved_program,
                    &args,
                    &payload_json,
                )
            })
            .await
            .map_err(|e| format!("Tác vụ chạy script plugin bị gián đoạn: {e}"))?
        }
    }
}

/// Validate `program` against either the safe runtime allowlist (`powershell.exe`, `pwsh`,
/// `sh`, `/bin/sh`, `bash`, `/bin/bash`, `zsh`, `/bin/zsh`, `python`, `python3`, `node`, `deno`,
/// `bun`) or a regular executable located strictly inside `plugin_root` (no `..` traversal or
/// arbitrary absolute paths).
pub fn validate_script_program(plugin_root: &Path, program: &str) -> Result<PathBuf, String> {
    let trimmed = program.trim();
    if trimmed.is_empty() {
        return Err("Lệnh `program` của plugin không được để trống.".to_string());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("Lệnh `program` chứa ký tự điều khiển không hợp lệ.".to_string());
    }

    // Check exact runtime allowlist BEFORE path-separator checks so `/bin/sh`, `/bin/bash`,
    // and `/bin/zsh` work cleanly on macOS/Unix while arbitrary paths like `/bin/rm` stay rejected.
    let lower = trimmed.to_ascii_lowercase();
    if ALLOWED_SCRIPT_RUNTIMES.contains(&lower.as_str()) {
        return Ok(PathBuf::from(trimmed));
    }

    // Otherwise the executable must be a relative path strictly inside `plugin_root`.
    let candidate = validate_script_arg_within_plugin(plugin_root, trimmed).map_err(|e| {
        format!(
            "Chương trình '{}' không nằm trong danh sách runtime cho phép ({}) và không thuộc thư mục plugin: {}",
            trimmed,
            "powershell.exe/pwsh/sh/bash/zsh/python/python3/node/deno/bun",
            e
        )
    })?;
    if !candidate.is_file() {
        return Err(format!(
            "Không tìm thấy tệp thực thi '{}' bên trong thư mục plugin.",
            trimmed
        ));
    }
    Ok(candidate)
}

/// Guard script arguments against control characters and `..` path traversal outside `plugin_root`.
fn validate_script_args(plugin_root: &Path, args: &[String]) -> Result<(), String> {
    let mut expect_plugin_file = false;
    for arg in args {
        if arg.chars().any(|c| c == '\0' || c == '\r' || c == '\n') {
            return Err("Tham số script chứa ký tự xuống dòng hoặc null không hợp lệ.".to_string());
        }
        if contains_parent_traversal(arg) {
            return Err(format!(
                "Tham số script '{}' bị chặn vì chứa ký tự leo thư mục (`..`).",
                arg
            ));
        }
        if expect_plugin_file {
            expect_plugin_file = false;
            let resolved = validate_script_arg_within_plugin(plugin_root, arg)?;
            if !resolved.is_file() {
                return Err(format!(
                    "Không tìm thấy tệp script '{}' bên trong thư mục plugin.",
                    arg
                ));
            }
            continue;
        }
        let lower = arg.trim().to_ascii_lowercase();
        if lower == "-file" || lower == "--file" {
            expect_plugin_file = true;
        }
    }
    if expect_plugin_file {
        return Err("Thiếu đường dẫn tệp script sau cờ `-File`.".to_string());
    }
    Ok(())
}

fn contains_parent_traversal(arg: &str) -> bool {
    arg == ".."
        || arg.starts_with("../")
        || arg.starts_with("..\\")
        || arg.ends_with("/..")
        || arg.ends_with("\\..")
        || arg.contains("/../")
        || arg.contains("\\..\\")
        || arg.contains("/..\\")
        || arg.contains("\\../")
}

fn build_plugin_hook_input_json(
    action_id: &str,
    vars: &PluginTemplateVars,
) -> Result<String, String> {
    let payload = PluginHookInput {
        action_id,
        room_id: vars.room_id,
        room_name: &vars.room_name,
        user_name: &vars.user_name,
        draft: &vars.draft,
        message_id: &vars.message_id,
        sender_name: &vars.sender_name,
        message_body: &vars.message_body,
        message_url: &vars.message_url,
        date: &vars.date,
        time: &vars.time,
        datetime: &vars.datetime,
    };
    serde_json::to_string(&payload).map_err(|e| format!("Không thể mã hóa JSON đầu vào hook: {e}"))
}

fn run_plugin_script_blocking(
    plugin_name: &str,
    plugin_root: &Path,
    program: &Path,
    args: &[String],
    stdin_json: &str,
) -> Result<PluginActionOutcome, String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(plugin_root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().map_err(|e| {
        format!(
            "Không thể khởi chạy script cho plugin '{}' ({}): {}",
            plugin_name,
            program.display(),
            e
        )
    })?;

    let stdout_handle = child.stdout.take().map(|pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let mut capped = pipe.take((MAX_PLUGIN_SCRIPT_STDOUT_BYTES + 1) as u64);
            let _ = capped.read_to_end(&mut buf);
            buf
        })
    });
    let stderr_handle = child.stderr.take().map(|pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let mut capped = pipe.take(MAX_PLUGIN_SCRIPT_STDERR_BYTES as u64);
            let _ = capped.read_to_end(&mut buf);
            buf
        })
    });

    if let Some(mut stdin_pipe) = child.stdin.take() {
        let _ = stdin_pipe.write_all(stdin_json.as_bytes());
        let _ = stdin_pipe.flush();
        drop(stdin_pipe);
    }

    let deadline = Instant::now() + Duration::from_secs(PLUGIN_SCRIPT_TIMEOUT_SECS);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    kill_child_tree(&mut child);
                    return Err(format!(
                        "Script của plugin '{}' vượt quá giới hạn thời gian ({}s) và đã bị dừng.",
                        plugin_name, PLUGIN_SCRIPT_TIMEOUT_SECS
                    ));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                kill_child_tree(&mut child);
                return Err(format!(
                    "Lỗi khi theo dõi tiến trình script của plugin '{}': {}",
                    plugin_name, e
                ));
            }
        }
    };

    let mut stdout_bytes = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr_bytes = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if stdout_bytes.len() > MAX_PLUGIN_SCRIPT_STDOUT_BYTES {
        stdout_bytes.truncate(MAX_PLUGIN_SCRIPT_STDOUT_BYTES);
    }

    let stdout_text = String::from_utf8_lossy(&stdout_bytes)
        .trim_start_matches('\u{feff}')
        .to_string();
    let stderr_text = String::from_utf8_lossy(&stderr_bytes)
        .trim_start_matches('\u{feff}')
        .trim()
        .to_string();

    if !status.success() {
        let detail = if stderr_text.is_empty() {
            format!("mã thoát {:?}", status.code())
        } else {
            truncate_chars(&stderr_text, 280)
        };
        return Err(format!("Script plugin '{}' thất bại: {}", plugin_name, detail));
    }

    parse_plugin_hook_output(&stdout_text, plugin_name)
}

/// Parse stdout returned by an external plugin hook into a validated `PluginActionOutcome`.
///
/// Accepts either:
/// - Structured JSON `{ insert_text?, replace_draft?, copy_text?, open_url?, toast? }`
///   (with `open_url` re-validated strictly via `validate_open_url`), OR
/// - Plain UTF-8 text (inserted safely into the composer).
pub fn parse_plugin_hook_output(
    stdout_text: &str,
    plugin_name: &str,
) -> Result<PluginActionOutcome, String> {
    let trimmed = stdout_text.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Ok(PluginActionOutcome {
            toast: Some(format!("Script plugin '{}' đã chạy xong.", plugin_name)),
            ..Default::default()
        });
    }

    if trimmed.starts_with('{') {
        if let Ok(parsed) = serde_json::from_str::<PluginHookOutput>(trimmed) {
            let safe_open_url = match parsed.open_url {
                Some(raw_url) if !raw_url.trim().is_empty() => {
                    Some(validate_open_url(raw_url.trim())?)
                }
                _ => None,
            };
            let toast = parsed
                .toast
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            return Ok(PluginActionOutcome {
                insert_text: parsed.insert_text.filter(|s| !s.is_empty()),
                replace_draft: parsed.replace_draft,
                copy_text: parsed.copy_text.filter(|s| !s.is_empty()),
                open_url: safe_open_url,
                toast,
            });
        }
    }

    Ok(PluginActionOutcome {
        insert_text: Some(trimmed.to_string()),
        replace_draft: false,
        copy_text: None,
        open_url: None,
        toast: Some(format!("Script plugin '{}' đã hoàn tất.", plugin_name)),
    })
}

/// Terminate a script subprocess and (on Windows) its entire child process tree cleanly.
fn kill_child_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        let pid = child.id().to_string();
        let mut tk = Command::new("taskkill");
        tk.args(["/F", "/T", "/PID", &pid])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        let _ = tk.status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut iter = text.chars();
    let taken: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{taken}...")
    } else {
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::plugins::PluginComposerAction;

    fn sample_external_plugin(permissions: Vec<PluginPermission>) -> LoadedPlugin {
        LoadedPlugin {
            id: "test-plugin".into(),
            name: "Test Plugin".into(),
            version: "1.0.0".into(),
            author: "Tester".into(),
            description: "Unit test plugin".into(),
            enabled_by_default: true,
            permissions,
            theme: None,
            composer_actions: vec![PluginComposerAction {
                id: "daily".into(),
                label: "Daily".into(),
                slash_command: Some("/daily".into()),
                description: String::new(),
                action: PluginActionSpec::InsertTemplate {
                    template: "Hello {{room_name}} on {{date}}".into(),
                },
            }],
            message_actions: Vec::new(),
            root_dir: std::env::temp_dir(),
            manifest_path: std::env::temp_dir().join("plugin.json"),
            is_builtin_module: false,
        }
    }

    fn sample_ctx(allow_scripts: bool) -> PluginExecutionContext {
        PluginExecutionContext {
            vars: PluginTemplateVars {
                date: "2026-12-18".into(),
                time: "09:45".into(),
                datetime: "2026-12-18 09:45".into(),
                room_id: 42,
                room_name: "Engineering".into(),
                user_name: "Binh".into(),
                draft: "let x = 1;".into(),
                message_id: "999".into(),
                sender_name: "Alice".into(),
                message_body: "- Fix login\n- Ship v2.26.22".into(),
                message_url: "https://www.chatwork.com/#!rid42-999".into(),
            },
            plugin_root_dir: Some(std::env::temp_dir()),
            allow_script_execution: allow_scripts,
        }
    }

    #[test]
    fn module_registry_registers_builtin_starter_module() {
        let reg = ModuleRegistry::with_builtin_modules();
        let manifests = reg.list_manifests();
        assert!(!manifests.is_empty());
        let starter = manifests
            .iter()
            .find(|m| m.id == sample_module::MODULE_ID)
            .expect("starter module must be registered");
        assert!(starter.is_builtin_module);
        assert!(starter.enabled_by_default);
        assert_eq!(starter.composer_actions.len(), 2);
        assert_eq!(starter.message_actions.len(), 1);
    }

    #[tokio::test]
    async fn execute_plugin_action_handles_declarative_actions_and_security_gates() {
        let ctx = sample_ctx(false);

        // 1. InsertTemplate renders template variables cleanly
        let plugin = sample_external_plugin(vec![
            PluginPermission::ComposerInsert,
            PluginPermission::ClipboardWrite,
            PluginPermission::OpenUrl,
        ]);
        let res = execute_plugin_action(
            plugin.clone(),
            "daily".into(),
            PluginActionSpec::InsertTemplate {
                template: "[info]{{room_name}} ({{date}})[/info]".into(),
            },
            ctx.clone(),
        )
        .await
        .expect("insert_template should succeed");
        assert_eq!(
            res.insert_text.as_deref(),
            Some("[info]Engineering (2026-12-18)[/info]")
        );
        assert!(!res.replace_draft);

        // 2. CopyTemplate returns copy_text
        let copy_res = execute_plugin_action(
            plugin.clone(),
            "copy".into(),
            PluginActionSpec::CopyTemplate {
                template: "> {{sender_name}}: {{message_body}}".into(),
            },
            ctx.clone(),
        )
        .await
        .expect("copy_template should succeed");
        assert_eq!(
            copy_res.copy_text.as_deref(),
            Some("> Alice: - Fix login\n- Ship v2.26.22")
        );

        // 3. OpenUrl allows https:// and rejects javascript: / file:
        let ok_url = execute_plugin_action(
            plugin.clone(),
            "search".into(),
            PluginActionSpec::OpenUrl {
                url: "https://example.com/?q={{room_name_encoded}}".into(),
            },
            ctx.clone(),
        )
        .await
        .expect("https open_url should succeed");
        assert_eq!(
            ok_url.open_url.as_deref(),
            Some("https://example.com/?q=Engineering")
        );

        let bad_url = execute_plugin_action(
            plugin.clone(),
            "evil".into(),
            PluginActionSpec::OpenUrl {
                url: "javascript:alert(1)".into(),
            },
            ctx.clone(),
        )
        .await;
        assert!(bad_url.is_err());

        // 4. RunCommand blocked when allow_script_execution == false (Gate 1)
        let script_plugin = sample_external_plugin(vec![PluginPermission::ExecCommand]);
        let blocked_global = execute_plugin_action(
            script_plugin.clone(),
            "run".into(),
            PluginActionSpec::RunCommand {
                program: "powershell.exe".into(),
                args: vec!["-NoProfile".into()],
            },
            sample_ctx(false),
        )
        .await;
        assert!(blocked_global.is_err());
        assert!(blocked_global.unwrap_err().contains("Cho phép chạy Script ngoài"));

        // 5. RunCommand blocked when plugin lacks ExecCommand permission (Gate 2)
        let blocked_perm = execute_plugin_action(
            plugin,
            "run".into(),
            PluginActionSpec::RunCommand {
                program: "powershell.exe".into(),
                args: vec!["-NoProfile".into()],
            },
            sample_ctx(true),
        )
        .await;
        assert!(blocked_perm.is_err());
        assert!(blocked_perm.unwrap_err().contains("exec.command"));
    }

    #[test]
    fn script_program_validation_and_hook_output_parsing_enforce_security() {
        let root = std::env::temp_dir().join(format!(
            "thk-plugin-runtime-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&root);

        // Allowlisted runtimes succeed (Windows + macOS/Unix shells)
        assert!(validate_script_program(&root, "powershell.exe").is_ok());
        assert!(validate_script_program(&root, "sh").is_ok());
        assert!(validate_script_program(&root, "/bin/sh").is_ok());
        assert!(validate_script_program(&root, "bash").is_ok());
        assert!(validate_script_program(&root, "/bin/bash").is_ok());
        assert!(validate_script_program(&root, "zsh").is_ok());
        assert!(validate_script_program(&root, "/bin/zsh").is_ok());
        assert!(validate_script_program(&root, "python3").is_ok());
        assert!(validate_script_program(&root, "node").is_ok());

        // Disallowed external binaries / arbitrary absolute paths / traversal fail
        assert!(validate_script_program(&root, "cmd.exe").is_err());
        assert!(validate_script_program(&root, "/bin/rm").is_err());
        assert!(validate_script_program(&root, "/usr/bin/curl").is_err());
        assert!(validate_script_program(&root, "../evil.exe").is_err());
        assert!(validate_script_program(&root, "../evil.sh").is_err());
        assert!(validate_script_args(&root, &["-File".into(), "../outside.ps1".into()]).is_err());

        // Hook output: valid JSON + safe open_url
        let ok = parse_plugin_hook_output(
            "\u{feff}{\"insert_text\":\"Hello\",\"replace_draft\":true,\"open_url\":\"https://chatwork.com\",\"toast\":\"Done!\"}",
            "Demo",
        )
        .expect("valid JSON hook output");
        assert_eq!(ok.insert_text.as_deref(), Some("Hello"));
        assert!(ok.replace_draft);
        assert_eq!(ok.open_url.as_deref(), Some("https://chatwork.com"));
        assert_eq!(ok.toast.as_deref(), Some("Done!"));

        // Hook output: malicious open_url inside JSON is rejected!
        let bad_open = parse_plugin_hook_output(
            r#"{"open_url":"file:///C:/Windows/System32/calc.exe"}"#,
            "Demo",
        );
        assert!(bad_open.is_err());

        // Hook output: plain non-JSON stdout falls back to safe insert_text
        let plain = parse_plugin_hook_output("Plain transformed text\r\n", "Demo")
            .expect("plain stdout should succeed");
        assert_eq!(plain.insert_text.as_deref(), Some("Plain transformed text"));
        assert!(!plain.replace_draft);

        let _ = std::fs::remove_dir_all(&root);
    }
}
