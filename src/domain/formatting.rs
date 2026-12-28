//! Text formatting helpers & Pull Request template (100% parity with `src/injected.js` & `src/toolkit.js`).

/// Result of applying a formatting wrap or insertion to a text buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatEdit {
    pub text: String,
    pub cursor_byte: usize,
}

/// Wrap selection `[start..end]` with `[info]...[/info]` or `[info][title]...[/title]...[/info]`.
pub fn wrap_info(input: &str, start: usize, end: usize, with_title: bool) -> FormatEdit {
    let (s, e) = clamp_range(input, start, end);
    let selected = &input[s..e];
    let (replacement, cursor_offset) = if with_title {
        if selected.is_empty() {
            let r = "[info][title][/title]\n\n[/info]".to_string();
            (r, "[info][title]".len())
        } else {
            let r = format!("[info][title][/title]\n{selected}\n[/info]");
            (r, "[info][title]".len())
        }
    } else if selected.is_empty() {
        let r = "[info]\n\n[/info]".to_string();
        (r, "[info]\n".len())
    } else {
        let r = format!("[info]\n{selected}\n[/info]");
        let offset = r.len();
        (r, offset)
    };
    splice(input, s, e, &replacement, cursor_offset)
}

/// Wrap selection `[start..end]` with `[code]...[/code]`.
pub fn wrap_code(input: &str, start: usize, end: usize) -> FormatEdit {
    let (s, e) = clamp_range(input, start, end);
    let selected = &input[s..e];
    let (replacement, cursor_offset) = if selected.is_empty() {
        let r = "[code]\n\n[/code]".to_string();
        (r, "[code]\n".len())
    } else {
        let r = format!("[code]\n{selected}\n[/code]");
        let offset = r.len();
        (r, offset)
    };
    splice(input, s, e, &replacement, cursor_offset)
}

/// Insert `[hr]` horizontal rule.
pub fn insert_hr(input: &str, start: usize, end: usize) -> FormatEdit {
    let (s, e) = clamp_range(input, start, end);
    let needs_leading = s > 0 && !input[..s].ends_with('\n');
    let replacement = if needs_leading { "\n[hr]\n" } else { "[hr]\n" };
    splice(input, s, e, replacement, replacement.len())
}

/// Format THK Pull Request template, remembering the last project name.
pub fn format_pull_request_template(project_name: &str) -> FormatEdit {
    let project = project_name.trim();
    let project_line = if project.is_empty() {
        "Project name: ".to_string()
    } else {
        format!("Project name: {project}")
    };
    let text = format!(
        "[toall]\n[info]\n{project_line}\nPull Request: \nSpec: \nThời gian review dự kiến: \n[/info]"
    );
    let cursor_byte = if project.is_empty() {
        text.find("Project name: ").unwrap() + "Project name: ".len()
    } else {
        text.find("Pull Request: ").unwrap() + "Pull Request: ".len()
    };
    FormatEdit { text, cursor_byte }
}

/// Extract updated project name from a draft containing the THK PR template.
pub fn extract_pr_project_name(draft: &str) -> Option<String> {
    for line in draft.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Project name:") {
            let val = rest.trim();
            if !val.is_empty() && val.len() <= 120 {
                return Some(val.to_string());
            }
        }
    }
    None
}

/// Format a quote snippet for inserting translated text into chat.
pub fn format_translation_quote(translated: &str) -> String {
    format!("[info][title]Bản dịch (tiếng Việt)[/title]\n{translated}\n[/info]\n")
}

/// Format a Chatwork reply tag `[rp aid=X to=R-M]Name`.
pub fn format_reply_tag(account_id: u64, room_id: u64, message_id: &str, name: &str) -> String {
    format!("[rp aid={account_id} to={room_id}-{message_id}]{name}\n")
}

/// Format a Chatwork quote block `[qt][qtmeta aid=X time=T]body[/qt]`.
pub fn format_quote_block(account_id: u64, timestamp: i64, body: &str) -> String {
    format!("[qt][qtmeta aid={account_id} time={timestamp}]{body}[/qt]\n")
}

/// Editable task quote, with room for instructions outside the quote.
pub fn format_task_quote(account_id: u64, timestamp: i64, body: &str) -> String {
    format!("[Quote][qtmeta aid={account_id} time={timestamp}]\n{body}\n[/Quote]\n\n")
}

pub fn task_body_to_chatwork(body: &str) -> String {
    body.replace("[Quote]", "[qt]").replace("[/Quote]", "[/qt]")
}

fn clamp_range(input: &str, start: usize, end: usize) -> (usize, usize) {
    let mut s = start.min(input.len());
    let mut e = end.min(input.len());
    if s > e {
        std::mem::swap(&mut s, &mut e);
    }
    while s > 0 && !input.is_char_boundary(s) {
        s -= 1;
    }
    while e < input.len() && !input.is_char_boundary(e) {
        e += 1;
    }
    (s, e)
}

fn splice(input: &str, s: usize, e: usize, replacement: &str, cursor_offset: usize) -> FormatEdit {
    let mut out = String::with_capacity(input.len() - (e - s) + replacement.len());
    out.push_str(&input[..s]);
    out.push_str(replacement);
    out.push_str(&input[e..]);
    FormatEdit {
        text: out,
        cursor_byte: s + cursor_offset,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_quote_keeps_instructions_outside_the_quote() {
        let draft = format_task_quote(5, 42, "Nội dung [info]gốc[/info]");
        assert!(draft.ends_with("[/Quote]\n\n"));
        let body = task_body_to_chatwork(&(draft + "Việc cần làm"));
        assert_eq!(body, "[qt][qtmeta aid=5 time=42]\nNội dung [info]gốc[/info]\n[/qt]\n\nViệc cần làm");
    }

    #[test]
    fn wraps_info_code_and_hr_correctly() {
        let info = wrap_info("hello world", 6, 11, false);
        assert_eq!(info.text, "hello [info]\nworld\n[/info]");

        let titled = wrap_info("", 0, 0, true);
        assert_eq!(titled.text, "[info][title][/title]\n\n[/info]");
        assert_eq!(&titled.text[..titled.cursor_byte], "[info][title]");

        let code = wrap_code("abc", 0, 3);
        assert_eq!(code.text, "[code]\nabc\n[/code]");

        let hr = insert_hr("line1", 5, 5);
        assert_eq!(hr.text, "line1\n[hr]\n");
    }

    #[test]
    fn pr_template_remembers_project_and_places_cursor() {
        let edit = format_pull_request_template("THK-Chat");
        assert!(edit.text.starts_with("[toall]\n[info]\nProject name: THK-Chat\n"));
        assert!(edit.text[..edit.cursor_byte].ends_with("Pull Request: "));
        assert_eq!(extract_pr_project_name(&edit.text).as_deref(), Some("THK-Chat"));
    }
}
