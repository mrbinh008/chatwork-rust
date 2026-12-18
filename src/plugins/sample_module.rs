//! Starter Native Rust Module Template (`SampleQuickToolsModule`).
//!
//! Copy this file to `src/plugins/<your_feature>.rs` to add a new compiled-in
//! feature module to THK-Chat in 3 steps:
//! 1. Implement `crate::plugins::AppModule` on your module struct (`id`, `metadata`, `execute`).
//! 2. Export `pub mod <your_feature>;` in `src/plugins/mod.rs`.
//! 3. Register it inside `ModuleRegistry::with_builtin_modules()` with:
//!    `registry.register(Box::new(<your_feature>::YourModule));`
//!
//! Once registered, your module automatically appears in **Cài đặt → Plugin** (with enable/disable
//! toggle), registers its slash commands & composer quick actions, and integrates into message
//! context menus without modifying core UI plumbing.

use crate::domain::plugins::{
    LoadedPlugin, PluginActionSpec, PluginComposerAction, PluginMessageAction, PluginPermission,
};
use crate::plugins::{AppModule, PluginActionOutcome, PluginExecutionContext};
use std::path::PathBuf;

/// Stable module identifier used in config persistence (`disabled_plugins`) and dispatch.
pub const MODULE_ID: &str = "thk-builtin-starter";

/// Action IDs advertised by `SampleQuickToolsModule`.
pub const ACTION_INSERT_STANDUP: &str = "insert-standup";
pub const ACTION_WRAP_CODE_BLOCK: &str = "wrap-code-block";
pub const ACTION_EXTRACT_ACTION_ITEMS: &str = "extract-action-items";

/// Built-in starter native module demonstrating composer slash commands, draft replacement,
/// and message context actions in pure Rust.
pub struct SampleQuickToolsModule;

impl AppModule for SampleQuickToolsModule {
    fn id(&self) -> &'static str {
        MODULE_ID
    }

    fn metadata(&self) -> LoadedPlugin {
        LoadedPlugin {
            id: MODULE_ID.to_string(),
            name: "THK Quick Tools (Native Module)".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            author: "THK-Chat Core".to_string(),
            description: "Module Rust tích hợp mẫu: mẫu Standup (/standup), bọc [code] (/codewrap) và trích xuất Action Items từ tin nhắn."
                .to_string(),
            enabled_by_default: true,
            permissions: vec![PluginPermission::ComposerInsert],
            theme: None,
            composer_actions: vec![
                PluginComposerAction {
                    id: ACTION_INSERT_STANDUP.to_string(),
                    label: "Mẫu Standup".to_string(),
                    slash_command: Some("/standup".to_string()),
                    description: "Chèn khung báo cáo Standup [info] tự động điền ngày và tên phòng."
                        .to_string(),
                    action: PluginActionSpec::InsertTemplate {
                        template: String::new(),
                    },
                },
                PluginComposerAction {
                    id: ACTION_WRAP_CODE_BLOCK.to_string(),
                    label: "Bọc draft trong [code]".to_string(),
                    slash_command: Some("/codewrap".to_string()),
                    description: "Đóng gói nội dung đang soạn vào khối [code]...[/code]."
                        .to_string(),
                    action: PluginActionSpec::InsertTemplate {
                        template: String::new(),
                    },
                },
            ],
            message_actions: vec![PluginMessageAction {
                id: ACTION_EXTRACT_ACTION_ITEMS.to_string(),
                label: "Trích xuất Action Items".to_string(),
                description:
                    "Lọc các dòng đầu mục / checkbox từ tin nhắn thành checklist trong khung soạn tin."
                        .to_string(),
                action: PluginActionSpec::InsertTemplate {
                    template: String::new(),
                },
            }],
            root_dir: PathBuf::new(),
            manifest_path: PathBuf::new(),
            is_builtin_module: true,
        }
    }

    fn execute(
        &self,
        action_id: &str,
        ctx: &PluginExecutionContext,
    ) -> Result<PluginActionOutcome, String> {
        match action_id {
            ACTION_INSERT_STANDUP => Ok(build_standup_outcome(ctx)),
            ACTION_WRAP_CODE_BLOCK => Ok(build_wrap_code_outcome(ctx)),
            ACTION_EXTRACT_ACTION_ITEMS => Ok(build_extract_action_items_outcome(ctx)),
            other => Err(format!(
                "Module '{}' không hỗ trợ hành động '{}'.",
                MODULE_ID, other
            )),
        }
    }
}

fn build_standup_outcome(ctx: &PluginExecutionContext) -> PluginActionOutcome {
    let date = if ctx.vars.date.trim().is_empty() {
        "Hôm nay"
    } else {
        ctx.vars.date.trim()
    };
    let room = if ctx.vars.room_name.trim().is_empty() {
        "Phòng chat"
    } else {
        ctx.vars.room_name.trim()
    };
    let reporter_line = if ctx.vars.user_name.trim().is_empty() {
        String::new()
    } else {
        format!("Người báo cáo: {}\n", ctx.vars.user_name.trim())
    };
    let card = format!(
        "[info][title]Standup - {date} ({room})[/title]{reporter_line}\
• Hôm qua đã hoàn thành:\n  - \n\
• Hôm nay dự kiến:\n  - \n\
• Khó khăn / Blocker:\n  - Không[/info]"
    );

    PluginActionOutcome {
        insert_text: Some(card),
        replace_draft: false,
        copy_text: None,
        open_url: None,
        toast: Some("Đã chèn mẫu Standup.".to_string()),
    }
}

fn build_wrap_code_outcome(ctx: &PluginExecutionContext) -> PluginActionOutcome {
    let trimmed = ctx.vars.draft.trim();
    // If invoked via `/codewrap <snippet>`, strip the leading slash command token cleanly.
    let body = if let Some(rest) = trimmed.strip_prefix("/codewrap") {
        rest.trim()
    } else {
        trimmed
    };

    let wrapped = if body.is_empty() {
        "[code]\n\n[/code]".to_string()
    } else if body.starts_with("[code]") && body.ends_with("[/code]") {
        body.to_string()
    } else {
        format!("[code]\n{body}\n[/code]")
    };

    PluginActionOutcome {
        insert_text: Some(wrapped),
        replace_draft: true,
        copy_text: None,
        open_url: None,
        toast: Some("Đã bọc nội dung trong khối [code].".to_string()),
    }
}

fn build_extract_action_items_outcome(ctx: &PluginExecutionContext) -> PluginActionOutcome {
    let items = extract_bullet_or_checkbox_lines(&ctx.vars.message_body);
    let sender = if ctx.vars.sender_name.trim().is_empty() {
        "tin nhắn"
    } else {
        ctx.vars.sender_name.trim()
    };
    let room_suffix = if ctx.vars.room_name.trim().is_empty() {
        String::new()
    } else {
        format!(" ({})", ctx.vars.room_name.trim())
    };

    let (checklist, toast) = if items.is_empty() {
        let fallback = ctx.vars.message_body.trim();
        let body = if fallback.is_empty() {
            "☐ (Chưa có nội dung hành động)".to_string()
        } else {
            format!("☐ {fallback}")
        };
        (
            format!("[info][title]Action Items từ {sender}{room_suffix}[/title]{body}[/info]"),
            "Không thấy dòng đầu mục rõ ràng — đã tạo 1 mục từ toàn bộ tin nhắn.".to_string(),
        )
    } else {
        let count = items.len();
        let formatted = items
            .into_iter()
            .map(|line| format!("☐ {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        (
            format!(
                "[info][title]Action Items từ {sender}{room_suffix}[/title]{formatted}[/info]"
            ),
            format!("Đã trích xuất {count} Action Items vào khung soạn tin."),
        )
    };

    PluginActionOutcome {
        insert_text: Some(checklist),
        replace_draft: false,
        copy_text: None,
        open_url: None,
        toast: Some(toast),
    }
}

fn extract_bullet_or_checkbox_lines(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw_line in body.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(cleaned) = strip_action_item_prefix(line) {
            if !cleaned.is_empty() {
                out.push(cleaned.to_string());
            }
        }
    }
    out
}

fn strip_action_item_prefix(line: &str) -> Option<&str> {
    // Check explicit checkbox & bullet markers first.
    for prefix in [
        "- [ ] ",
        "- [x] ",
        "- [X] ",
        "* [ ] ",
        "* [x] ",
        "* [X] ",
        "[ ] ",
        "[x] ",
        "[X] ",
        "☐ ",
        "☑ ",
        "✅ ",
        "- ",
        "* ",
        "• ",
        "・",
        "TODO:",
        "Todo:",
        "todo:",
        "ACTION:",
        "Action:",
    ] {
        if let Some(rest) = line.strip_prefix(prefix) {
            return Some(rest.trim());
        }
    }

    // Numbered lists like `1. Review PR` or `2) Deploy staging`.
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i > 0 && i + 1 < bytes.len() && (bytes[i] == b'.' || bytes[i] == b')') && bytes[i + 1] == b' '
    {
        return Some(line[i + 2..].trim());
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::plugins::PluginTemplateVars;

    fn make_ctx() -> PluginExecutionContext {
        PluginExecutionContext {
            vars: PluginTemplateVars {
                date: "2026-12-18".into(),
                time: "10:00".into(),
                datetime: "2026-12-18 10:00".into(),
                room_id: 101,
                room_name: "Core Platform".into(),
                user_name: "Binh".into(),
                draft: "fn hello() { println!(\"hi\"); }".into(),
                message_id: "555".into(),
                sender_name: "Minh".into(),
                message_body: "Chào mọi người,\n- [ ] Kiểm tra build Portable\n• Cập nhật docs SDK\n1. Gửi bản test cho QA\nCảm ơn!".into(),
                message_url: "https://www.chatwork.com/#!rid101-555".into(),
            },
            plugin_root_dir: None,
            allow_script_execution: false,
        }
    }

    #[test]
    fn standup_action_generates_structured_bbcode_card() {
        let module = SampleQuickToolsModule;
        let out = module
            .execute(ACTION_INSERT_STANDUP, &make_ctx())
            .expect("standup should succeed");
        let text = out.insert_text.expect("insert_text present");
        assert!(text.contains("[info][title]Standup - 2026-12-18 (Core Platform)[/title]"));
        assert!(text.contains("Người báo cáo: Binh"));
        assert!(!out.replace_draft);
    }

    #[test]
    fn wrap_code_block_replaces_draft_and_strips_slash_command() {
        let module = SampleQuickToolsModule;
        let out = module
            .execute(ACTION_WRAP_CODE_BLOCK, &make_ctx())
            .expect("wrap-code-block should succeed");
        assert!(out.replace_draft);
        assert_eq!(
            out.insert_text.as_deref(),
            Some("[code]\nfn hello() { println!(\"hi\"); }\n[/code]")
        );

        let mut slash_ctx = make_ctx();
        slash_ctx.vars.draft = "/codewrap select * from users;".into();
        let slash_out = module
            .execute(ACTION_WRAP_CODE_BLOCK, &slash_ctx)
            .expect("slash codewrap should succeed");
        assert!(slash_out.replace_draft);
        assert_eq!(
            slash_out.insert_text.as_deref(),
            Some("[code]\nselect * from users;\n[/code]")
        );
    }

    #[test]
    fn extract_action_items_filters_bullets_checkboxes_and_numbered_items() {
        let module = SampleQuickToolsModule;
        let out = module
            .execute(ACTION_EXTRACT_ACTION_ITEMS, &make_ctx())
            .expect("extract-action-items should succeed");
        let text = out.insert_text.expect("checklist output");
        assert!(text.contains("Action Items từ Minh (Core Platform)"));
        assert!(text.contains("☐ Kiểm tra build Portable"));
        assert!(text.contains("☐ Cập nhật docs SDK"));
        assert!(text.contains("☐ Gửi bản test cho QA"));
        assert!(!text.contains("Chào mọi người"));
        assert!(!text.contains("Cảm ơn!"));
        assert!(!out.replace_draft);
    }

    #[test]
    fn unknown_action_returns_clear_error() {
        let module = SampleQuickToolsModule;
        let err = module.execute("does-not-exist", &make_ctx());
        assert!(err.is_err());
    }
}
