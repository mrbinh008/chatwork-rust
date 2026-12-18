//! Accent-insensitive `@` Mention Autocomplete engine (100% parity with `src/injected.js`).

use std::collections::HashSet;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionCandidate {
    pub account_id: Option<u64>, // None represents `@ALL` (`[toall]`)
    pub name: String,
    pub chatwork_id: String,
    pub avatar_url: String,
    pub already_tagged: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveMentionQuery {
    /// Byte offset of the `@` character in the editor text.
    pub at_byte_offset: usize,
    /// Byte offset of the current cursor position.
    pub cursor_byte_offset: usize,
    /// Query text typed after `@`.
    pub query: String,
}

/// Normalize string for Vietnamese/Japanese/Latin accent-insensitive search.
pub fn normalize_search(input: &str) -> String {
    input
        .nfd()
        .filter(|c| !('\u{0300}'..='\u{036f}').contains(c))
        .map(|c| match c {
            'đ' | 'Đ' => 'd',
            other => other,
        })
        .collect::<String>()
        .to_lowercase()
}

/// Detect whether the cursor is currently completing an `@mention` query.
pub fn detect_mention_trigger(text: &str, cursor_byte: usize) -> Option<ActiveMentionQuery> {
    let cursor = cursor_byte.min(text.len());
    if !text.is_char_boundary(cursor) {
        return None;
    }
    let before = &text[..cursor];
    // Find the last `@` on the current line
    let line_start = before.rfind('\n').map(|p| p + 1).unwrap_or(0);
    let current_line = &before[line_start..];
    let at_rel = current_line.rfind('@')?;
    let at_abs = line_start + at_rel;

    // Only reject `@` when immediately preceded by an email local-part character
    // (allowing whitespace, brackets, commas, colons, and Unicode punctuation cleanly).
    if at_rel > 0 {
        let prev = current_line[..at_rel].chars().next_back()?;
        if prev.is_ascii_alphanumeric() || matches!(prev, '.' | '_' | '-') {
            return None;
        }
    }

    let query = &current_line[at_rel + 1..];
    if query.len() > 64 || query.contains(']') || query.contains('\n') {
        return None;
    }

    Some(ActiveMentionQuery {
        at_byte_offset: at_abs,
        cursor_byte_offset: cursor,
        query: query.to_string(),
    })
}

/// Extract account IDs already tagged in `text` via `[To:123]`.
pub fn extract_tagged_member_ids(text: &str) -> HashSet<u64> {
    let mut ids = HashSet::new();
    let lower = text.to_ascii_lowercase();
    let mut start = 0;
    while let Some(rel) = lower[start..].find("[to:") {
        let after = start + rel + 4;
        if let Some(end_rel) = lower[after..].find(']') {
            let num_str = &lower[after..after + end_rel];
            if let Ok(id) = num_str.trim().parse::<u64>() {
                ids.insert(id);
            }
            start = after + end_rel + 1;
        } else {
            break;
        }
    }
    ids
}

/// Filter and rank room members + `@ALL` for an active mention query.
pub fn filter_mention_candidates(
    members: &[(u64, String, String)],
    query: &str,
    draft_text: &str,
    my_id: u64,
) -> Vec<MentionCandidate> {
    let with_ids: Vec<(u64, String, String, String)> = members
        .iter()
        .map(|(aid, name, avatar)| (*aid, name.clone(), String::new(), avatar.clone()))
        .collect();
    filter_mention_candidates_with_ids(&with_ids, query, draft_text, my_id)
}

/// Filter and rank room members + `@ALL` for an active mention query, matching
/// accent-insensitively on either `display_name` or `chatwork_id`.
///
/// Tuple layout: `(account_id, display_name, chatwork_id, avatar_url)`.
pub fn filter_mention_candidates_with_ids(
    members: &[(u64, String, String, String)],
    query: &str,
    draft_text: &str,
    my_id: u64,
) -> Vec<MentionCandidate> {
    let norm_query = normalize_search(query.trim());
    let tagged = extract_tagged_member_ids(draft_text);
    let has_toall = draft_text.to_ascii_lowercase().contains("[toall]");
    let mut results = Vec::new();

    if norm_query.is_empty()
        || "all".contains(&norm_query)
        || "toall".contains(&norm_query)
        || "tat ca".contains(&norm_query)
    {
        results.push(MentionCandidate {
            account_id: None,
            name: "ALL (Thông báo tất cả)".to_string(),
            chatwork_id: String::new(),
            avatar_url: String::new(),
            already_tagged: has_toall,
        });
    }

    let query_tokens: Vec<&str> = norm_query.split_whitespace().collect();
    let mut scored: Vec<(u8, String, MentionCandidate)> = Vec::new();

    for (aid, name, chatwork_id, avatar) in members {
        if *aid == my_id {
            continue;
        }
        let norm_name = normalize_search(name);
        let norm_cid = normalize_search(chatwork_id);
        let matched = if query_tokens.is_empty() {
            true
        } else {
            query_tokens.iter().all(|tok| norm_name.contains(tok))
                || (!norm_cid.is_empty()
                    && query_tokens.iter().all(|tok| norm_cid.contains(tok)))
                || (!norm_cid.is_empty() && {
                    let combined = format!("{norm_name} {norm_cid}");
                    query_tokens.iter().all(|tok| combined.contains(tok))
                })
        };
        if !matched {
            continue;
        }
        let score = if !norm_query.is_empty()
            && (norm_name.starts_with(&norm_query)
                || (!norm_cid.is_empty() && norm_cid.starts_with(&norm_query)))
        {
            0u8
        } else if !norm_query.is_empty()
            && (norm_name.contains(&norm_query)
                || (!norm_cid.is_empty() && norm_cid.contains(&norm_query)))
        {
            1u8
        } else {
            2u8
        };
        scored.push((
            score,
            norm_name,
            MentionCandidate {
                account_id: Some(*aid),
                name: name.clone(),
                chatwork_id: chatwork_id.clone(),
                avatar_url: avatar.clone(),
                already_tagged: tagged.contains(aid),
            },
        ));
    }

    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    results.extend(scored.into_iter().take(30).map(|(_, _, c)| c));
    results
}

/// Build the Chatwork tag string for a selected mention candidate.
pub fn format_mention_insertion(candidate: &MentionCandidate) -> String {
    match candidate.account_id {
        None => "[toall]\n".to_string(),
        Some(aid) => format!("[To:{aid}]{}\n", candidate.name),
    }
}

/// Apply the mention insertion into `text` replacing `[at_byte_offset..cursor_byte_offset]`.
pub fn apply_mention(text: &str, trigger: &ActiveMentionQuery, candidate: &MentionCandidate) -> (String, usize) {
    let insertion = format_mention_insertion(candidate);
    let mut updated = String::with_capacity(text.len() + insertion.len());
    updated.push_str(&text[..trigger.at_byte_offset]);
    updated.push_str(&insertion);
    let new_cursor = updated.len();
    updated.push_str(&text[trigger.cursor_byte_offset..]);
    (updated, new_cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_vietnamese_names_without_accents() {
        let members = vec![
            (10, "Nguyễn Văn Bình".to_string(), String::new()),
            (11, "Đỗ Thị Lan".to_string(), String::new()),
            (12, "Tanaka Taro".to_string(), String::new()),
        ];
        let res = filter_mention_candidates(&members, "do lan", "[To:11]Đỗ Thị Lan\n", 1);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].account_id, Some(11));
        assert!(res[0].already_tagged);

        let res2 = filter_mention_candidates(&members, "binh", "", 1);
        assert!(res2.iter().any(|c| c.account_id == Some(10)));
    }

    #[test]
    fn detects_and_applies_at_all_mention() {
        let text = "Hi @al";
        let trigger = detect_mention_trigger(text, text.len()).unwrap();
        assert_eq!(trigger.query, "al");
        let cand = MentionCandidate {
            account_id: None,
            name: "ALL".into(),
            chatwork_id: String::new(),
            avatar_url: String::new(),
            already_tagged: false,
        };
        let (out, cursor) = apply_mention(text, &trigger, &cand);
        assert_eq!(out, "Hi [toall]\n");
        assert_eq!(cursor, out.len());
    }

    #[test]
    fn allows_non_email_delimiters_and_populates_chatwork_id() {
        let after_bracket = "[To:123]@tan";
        let trig1 = detect_mention_trigger(after_bracket, after_bracket.len()).unwrap();
        assert_eq!(trig1.query, "tan");

        let after_comma = "Alice,@binh";
        let trig2 = detect_mention_trigger(after_comma, after_comma.len()).unwrap();
        assert_eq!(trig2.query, "binh");

        let after_colon = "CC:@tanaka";
        let trig3 = detect_mention_trigger(after_colon, after_colon.len()).unwrap();
        assert_eq!(trig3.query, "tanaka");

        let after_vi = "Chào:@an";
        let trig4 = detect_mention_trigger(after_vi, after_vi.len()).unwrap();
        assert_eq!(trig4.query, "an");

        // Email local-part characters before `@` must NOT trigger mention
        for email in [
            "contact alice@example.com",
            "john.doe@co.jp",
            "user_01@domain",
            "dev-team@org",
        ] {
            assert!(
                detect_mention_trigger(email, email.len()).is_none(),
                "expected no mention trigger for {email}"
            );
        }

        let members = vec![
            (10, "Nguyễn Văn Bình".to_string(), "thk_binh08".to_string(), String::new()),
            (11, "Tanaka Taro".to_string(), "taro_dev".to_string(), String::new()),
        ];
        let by_id = filter_mention_candidates_with_ids(&members, "taro_d", "", 1);
        assert_eq!(by_id.len(), 1);
        assert_eq!(by_id[0].account_id, Some(11));
        assert_eq!(by_id[0].chatwork_id, "taro_dev");

        let by_name = filter_mention_candidates_with_ids(&members, "binh", "", 1);
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].account_id, Some(10));
        assert_eq!(by_name[0].chatwork_id, "thk_binh08");

        // Backward-compatible filter_mention_candidates leaves chatwork_id empty
        let legacy = vec![(10, "Nguyễn Văn Bình".to_string(), String::new())];
        let res = filter_mention_candidates(&legacy, "binh", "", 1);
        assert_eq!(res[0].chatwork_id, "");
    }
}
