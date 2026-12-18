//! Complete Chatwork BBCode lexer & recursive AST parser.
//!
//! Supports all Chatwork Web tags:
//! - `[info]...[/info]`, `[info][title]...[/title]...[/info]`, and standalone `[title]...[/title]`
//! - `[code]...[/code]` (literal content, no nested tag expansion, HTML entities decoded)
//! - `[qt][qtmeta aid=123 time=1700000000]...[/qt]` (attributes in any order) and bare `[qt]...[/qt]`
//! - `[hr]`
//! - `[To:123]Name` and `[toall]`
//! - `[rp aid=123 to=456-789]Name` (attributes in any order)
//! - `[picon:123]`, `[piconname:123]`, and `[pname:123]`
//! - `[download:123]filename[/download]`
//! - `[preview id=123 ht=150]` (attributes in any order)
//! - `[dtext:key]` (Chatwork system i18n text in Vi/En/Ja)
//! - `[deleted]`
//! - Chatwork HTML entity decoding (`&lt;`, `&gt;`, `&amp;`, `&quot;`, `&#39;`, `&#x27;`, numeric `&#...;`)
//! - Chatwork emoticons (`:)`, `(y)`, `(bow)`, `(roger)`, `(flex)`, `(cracker)`, `(coffee)`, etc.)
//! - Auto-detected HTTP/HTTPS links

use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BbNode {
    Text(String),
    LineBreak,
    Link {
        url: String,
    },
    To {
        account_id: u64,
    },
    ToAll,
    Reply {
        account_id: u64,
        room_id: u64,
        message_id: String,
    },
    Picon {
        account_id: u64,
        with_name: bool,
    },
    Pname {
        account_id: u64,
    },
    Emoticon {
        code: String,
        emoji: &'static str,
        label: &'static str,
    },
    Info {
        title: Option<Vec<BbNode>>,
        body: Vec<BbNode>,
    },
    Code {
        content: String,
    },
    Quote {
        author_id: Option<u64>,
        timestamp: Option<i64>,
        body: Vec<BbNode>,
    },
    Task {
        assignee_ids: Vec<u64>,
        limit_time: Option<i64>,
        limit_type: Option<String>,
        status: Option<String>,
        body: Vec<BbNode>,
    },
    Hr,
    Download {
        file_id: u64,
        filename: String,
    },
    Preview {
        file_id: u64,
        height: Option<u32>,
    },
    SystemText {
        key: String,
    },
    Deleted,
}

#[derive(Debug, Clone, Copy)]
pub struct EmoticonDef {
    pub code: &'static str,
    pub emoji: &'static str,
    pub label: &'static str,
}

/// Official Chatwork emoticon codes mapped to crisp Unicode emoji & descriptive labels.
pub const CHATWORK_EMOTICONS: &[EmoticonDef] = &[
    EmoticonDef { code: ":)", emoji: "😊", label: "Smile" },
    EmoticonDef { code: ":(", emoji: "😞", label: "Sad" },
    EmoticonDef { code: ":D", emoji: "😄", label: "Laugh" },
    EmoticonDef { code: "8-)", emoji: "😎", label: "Cool" },
    EmoticonDef { code: ":o", emoji: "😮", label: "Surprised" },
    EmoticonDef { code: ";)", emoji: "😉", label: "Wink" },
    EmoticonDef { code: ";(", emoji: "😢", label: "Cry" },
    EmoticonDef { code: "(sweat)", emoji: "😅", label: "Sweat" },
    EmoticonDef { code: ":|", emoji: "😐", label: "Neutral" },
    EmoticonDef { code: ":*", emoji: "😘", label: "Kiss" },
    EmoticonDef { code: ":p", emoji: "😛", label: "Tongue" },
    EmoticonDef { code: "(blush)", emoji: "😳", label: "Blush" },
    EmoticonDef { code: ":^)", emoji: "😏", label: "Wonder" },
    EmoticonDef { code: "|-)", emoji: "😴", label: "Sleepy" },
    EmoticonDef { code: "(inlove)", emoji: "😍", label: "In Love" },
    EmoticonDef { code: "]:)", emoji: "😈", label: "Evil" },
    EmoticonDef { code: "(talk)", emoji: "💬", label: "Talk" },
    EmoticonDef { code: "(yawn)", emoji: "🥱", label: "Yawn" },
    EmoticonDef { code: "(puke)", emoji: "🤢", label: "Puke" },
    EmoticonDef { code: "(emo)", emoji: "😔", label: "Emo" },
    EmoticonDef { code: "8-|", emoji: "🤓", label: "Nerd" },
    EmoticonDef { code: ":#)", emoji: "😬", label: "Grimace" },
    EmoticonDef { code: "(nod)", emoji: "🙂", label: "Nod" },
    EmoticonDef { code: "(shake)", emoji: "🙅", label: "Shake" },
    EmoticonDef { code: "(^^;)", emoji: "😅", label: "Wry Smile" },
    EmoticonDef { code: "(whew)", emoji: "😌", label: "Whew" },
    EmoticonDef { code: "(clap)", emoji: "👏", label: "Clap" },
    EmoticonDef { code: "(bow)", emoji: "🙇", label: "Bow" },
    EmoticonDef { code: "(roger)", emoji: "🫡", label: "Roger" },
    EmoticonDef { code: "(flex)", emoji: "💪", label: "Muscle" },
    EmoticonDef { code: "(dance)", emoji: "💃", label: "Dance" },
    EmoticonDef { code: "(:/)", emoji: "🙄", label: "Funny" },
    EmoticonDef { code: "(gogo)", emoji: "🔥", label: "GoGo" },
    EmoticonDef { code: "(think)", emoji: "🤔", label: "Think" },
    EmoticonDef { code: "(please)", emoji: "🙏", label: "Please" },
    EmoticonDef { code: "(quick)", emoji: "🏃", label: "Quick" },
    EmoticonDef { code: "(anger)", emoji: "💢", label: "Anger" },
    EmoticonDef { code: "(devil)", emoji: "👿", label: "Devil" },
    EmoticonDef { code: "(lightbulb)", emoji: "💡", label: "Idea" },
    EmoticonDef { code: "(*)", emoji: "⭐", label: "Star" },
    EmoticonDef { code: "(h)", emoji: "❤️", label: "Heart" },
    EmoticonDef { code: "(F)", emoji: "🌸", label: "Flower" },
    EmoticonDef { code: "(cracker)", emoji: "🎉", label: "Cracker" },
    EmoticonDef { code: "(eat)", emoji: "🍽️", label: "Eat" },
    EmoticonDef { code: "(^)", emoji: "🎂", label: "Cake" },
    EmoticonDef { code: "(coffee)", emoji: "☕", label: "Coffee" },
    EmoticonDef { code: "(beer)", emoji: "🍺", label: "Beer" },
    EmoticonDef { code: "(handshake)", emoji: "🤝", label: "Handshake" },
    EmoticonDef { code: "(y)", emoji: "👍", label: "Yes" },
    EmoticonDef { code: "(ec14)", emoji: "👔", label: "CEO" },
];

/// Public Chatwork CDN base URL serving official `40x40` animated GIF emoticon & reaction assets.
pub const CHATWORK_EMOTICON_CDN_BASE: &str = "https://assets.chatwork.com/images/emoticon2x/";

/// Resolve an official Chatwork reaction key (50 official keys + aliases, case-insensitive)
/// to its official animated GIF filename under `CHATWORK_EMOTICON_CDN_BASE`.
pub fn emoticon_asset_filename_for_reaction(key: &str) -> Option<&'static str> {
    match key.trim().to_ascii_lowercase().as_str() {
        "smile" => Some("emo_smile.gif"),
        "sad" => Some("emo_sad.gif"),
        "moresmile" | "more_smile" => Some("emo_more_smile.gif"),
        "lucky" => Some("emo_lucky.gif"),
        "surprise" => Some("emo_surprise.gif"),
        "wink" => Some("emo_wink.gif"),
        "tears" | "cry" => Some("emo_tears.gif"),
        "sweat" => Some("emo_sweat.gif"),
        "mumu" => Some("emo_mumu.gif"),
        "kiss" => Some("emo_kiss.gif"),
        "tongueout" => Some("emo_tongueout.gif"),
        "blush" => Some("emo_blush.gif"),
        "wonder" => Some("emo_wonder.gif"),
        "snooze" => Some("emo_snooze.gif"),
        "love" | "inlove" => Some("emo_love.gif"),
        "grin" => Some("emo_grin.gif"),
        "talk" => Some("emo_talk.gif"),
        "yawn" => Some("emo_yawn.gif"),
        "puke" => Some("emo_puke.gif"),
        "ikemen" | "emo" => Some("emo_ikemen.gif"),
        "otaku" => Some("emo_otaku.gif"),
        "ninmari" => Some("emo_ninmari.gif"),
        "nod" => Some("emo_nod.gif"),
        "shake" => Some("emo_shake.gif"),
        "wrysmile" | "wry_smile" => Some("emo_wry_smile.gif"),
        "whew" => Some("emo_whew.gif"),
        "clap" => Some("emo_clap.gif"),
        "bow" => Some("emo_bow.gif"),
        "roger" => Some("emo_roger.gif"),
        "muscle" | "flex" => Some("emo_muscle.gif"),
        "dance" => Some("emo_dance.gif"),
        "komanechi" => Some("emo_komanechi.gif"),
        "gogo" => Some("emo_gogo.gif"),
        "think" => Some("emo_think.gif"),
        "please" => Some("emo_please.gif"),
        "quick" => Some("emo_quick.gif"),
        "anger" => Some("emo_anger.gif"),
        "devil" => Some("emo_devil.gif"),
        "lightbulb" => Some("emo_lightbulb.gif"),
        "star" => Some("emo_star.gif"),
        "heart" | "h" => Some("emo_heart.gif"),
        "flower" | "f" => Some("emo_flower.gif"),
        "cracker" => Some("emo_cracker.gif"),
        "eat" => Some("emo_eat.gif"),
        "cake" => Some("emo_cake.gif"),
        "coffee" => Some("emo_coffee.gif"),
        "beer" => Some("emo_beer.gif"),
        "handshake" => Some("emo_handshake.gif"),
        "yes" | "y" => Some("emo_yes.gif"),
        "ec14" | "ceo" => Some("emo_ceo.gif"),
        _ => None,
    }
}

/// Resolve any official Chatwork BBCode emoticon code (e.g. `":)"`, `":D"`, `"(roger)"`, `"(F)"`)
/// to its official animated GIF filename under `CHATWORK_EMOTICON_CDN_BASE`.
pub fn emoticon_asset_filename_for_code(code: &str) -> Option<&'static str> {
    match code.trim().to_ascii_lowercase().as_str() {
        ":)" => Some("emo_smile.gif"),
        ":(" => Some("emo_sad.gif"),
        ":d" => Some("emo_more_smile.gif"),
        "8-)" => Some("emo_lucky.gif"),
        ":o" => Some("emo_surprise.gif"),
        ";)" => Some("emo_wink.gif"),
        ";(" => Some("emo_tears.gif"),
        "(sweat)" => Some("emo_sweat.gif"),
        ":|" => Some("emo_mumu.gif"),
        ":*" => Some("emo_kiss.gif"),
        ":p" => Some("emo_tongueout.gif"),
        "(blush)" => Some("emo_blush.gif"),
        ":^)" => Some("emo_wonder.gif"),
        "|-)" => Some("emo_snooze.gif"),
        "(inlove)" => Some("emo_love.gif"),
        "]:)" => Some("emo_grin.gif"),
        "(talk)" => Some("emo_talk.gif"),
        "(yawn)" => Some("emo_yawn.gif"),
        "(puke)" => Some("emo_puke.gif"),
        "(emo)" => Some("emo_ikemen.gif"),
        "8-|" => Some("emo_otaku.gif"),
        ":#)" => Some("emo_ninmari.gif"),
        "(nod)" => Some("emo_nod.gif"),
        "(shake)" => Some("emo_shake.gif"),
        "(^^;)" => Some("emo_wry_smile.gif"),
        "(whew)" => Some("emo_whew.gif"),
        "(clap)" => Some("emo_clap.gif"),
        "(bow)" => Some("emo_bow.gif"),
        "(roger)" => Some("emo_roger.gif"),
        "(flex)" => Some("emo_muscle.gif"),
        "(dance)" => Some("emo_dance.gif"),
        "(:/)" => Some("emo_komanechi.gif"),
        "(gogo)" => Some("emo_gogo.gif"),
        "(think)" => Some("emo_think.gif"),
        "(please)" => Some("emo_please.gif"),
        "(quick)" => Some("emo_quick.gif"),
        "(anger)" => Some("emo_anger.gif"),
        "(devil)" => Some("emo_devil.gif"),
        "(lightbulb)" => Some("emo_lightbulb.gif"),
        "(*)" => Some("emo_star.gif"),
        "(h)" => Some("emo_heart.gif"),
        "(f)" => Some("emo_flower.gif"),
        "(cracker)" => Some("emo_cracker.gif"),
        "(eat)" => Some("emo_eat.gif"),
        "(^)" => Some("emo_cake.gif"),
        "(coffee)" => Some("emo_coffee.gif"),
        "(beer)" => Some("emo_beer.gif"),
        "(handshake)" => Some("emo_handshake.gif"),
        "(y)" => Some("emo_yes.gif"),
        "(ec14)" => Some("emo_ceo.gif"),
        _ => None,
    }
}

/// Build the full public CDN URL for an official Chatwork animated reaction icon.
#[cfg(test)]
pub fn emoticon_cdn_url_for_reaction(key: &str) -> Option<String> {
    emoticon_asset_filename_for_reaction(key)
        .map(|file| format!("{CHATWORK_EMOTICON_CDN_BASE}{file}"))
}

/// Build the full public CDN URL for an official Chatwork animated BBCode emoticon code.
#[cfg(test)]
pub fn emoticon_cdn_url_for_code(code: &str) -> Option<String> {
    emoticon_asset_filename_for_code(code).map(|file| format!("{CHATWORK_EMOTICON_CDN_BASE}{file}"))
}

/// Map any official Chatwork Web reaction key (49 live `all_reaction_types` keys + legacy aliases)
/// case-insensitively to its display emoji.
pub fn reaction_emoji(key: &str) -> &str {
    match key.trim().to_ascii_lowercase().as_str() {
        // 6 preset quick reactions
        "roger" => "🫡",
        "bow" => "🙇",
        "cracker" => "🎉",
        "dance" => "💃",
        "clap" => "👏",
        "yes" | "y" | "like" | "thumbsup" | "good" => "👍",
        // Extended 20 ALL_REACTIONS keys
        "heart" | "h" => "❤️",
        "smile" => "😊",
        "moresmile" => "😄",
        "muscle" | "flex" => "💪",
        "lightbulb" => "💡",
        "think" => "🤔",
        "please" | "pray" => "🙏",
        "sweat" => "😅",
        "tears" | "cry" => "😢",
        "gogo" | "fire" => "🔥",
        "coffee" => "☕",
        "beer" => "🍺",
        "handshake" => "🤝",
        "star" => "⭐",
        "cake" => "🎂",
        "love" => "😍",
        "surprise" => "😮",
        "nod" => "😌",
        "blush" => "☺️",
        "quick" => "⚡",
        // Additional 23 live Chatwork Web reaction keys
        "sad" => "😞",
        "lucky" => "🍀",
        "wink" => "😉",
        "mumu" => "😐",
        "kiss" => "😘",
        "tongueout" => "😛",
        "wonder" => "🧐",
        "snooze" => "😴",
        "grin" => "😁",
        "talk" => "💬",
        "yawn" => "🥱",
        "puke" => "🤢",
        "ikemen" => "😎",
        "otaku" => "🤓",
        "ninmari" => "😏",
        "shake" => "🙅",
        "wrysmile" => "😬",
        "whew" => "😮‍💨",
        "komanechi" => "🙌",
        "anger" => "💢",
        "devil" => "👿",
        "flower" => "🌸",
        "eat" => "🍽️",
        "ec14" | "ceo" => "👔",
        // Legacy / fallback aliases
        "ok" => "👌",
        "check" | "done" => "✅",
        "eyes" => "👀",
        _ => "👍",
    }
}

/// Resolve Chatwork `[dtext:key]` system i18n keys in Vietnamese, English, or Japanese.
pub fn lookup_dtext(key: &str, lang: &str) -> String {
    let norm_lang = lang.trim().to_ascii_lowercase();
    let is_vi = norm_lang.starts_with("vi");
    let is_ja = norm_lang.starts_with("ja");
    let pick = |vi: &str, ja: &str, en: &str| -> String {
        if is_vi {
            vi.to_string()
        } else if is_ja {
            ja.to_string()
        } else {
            en.to_string()
        }
    };

    match key.trim() {
        "chatroom_chat_edited" => pick("Đã chỉnh sửa", "編集済み", "Edited"),
        "chatroom_member_is" => pick("Thành viên: ", "メンバー: ", "Members: "),
        "chatroom_added" => pick(" đã tham gia nhóm.", "が参加しました。", " joined the group."),
        "chatroom_deleted" => pick(" đã rời khỏi nhóm.", "が退席しました。", " left the group."),
        "chatroom_member_removed" => pick(
            " đã bị xóa khỏi nhóm.",
            "がグループから削除されました。",
            " was removed from the group.",
        ),
        "chatroom_member_left" => pick(" đã rời khỏi nhóm.", "が退席しました。", " left the group."),
        "chatroom_groupchat_created" => pick(
            "Đã tạo nhóm trò chuyện.",
            "グループチャットを作成しました。",
            "Group chat created.",
        ),
        "chatroom_roomname_changed" => pick(
            "Đã đổi tên nhóm.",
            "グループ名を変更しました。",
            "Group name changed.",
        ),
        "chatroom_description_changed" | "chatroom_desc_changed" => pick(
            "Đã cập nhật mô tả nhóm.",
            "概要を変更しました。",
            "Description updated.",
        ),
        "chatroom_icon_changed" => pick(
            "Đã thay đổi ảnh đại diện nhóm.",
            "グループアイコンを変更しました。",
            "Group icon changed.",
        ),
        "chatroom_task_added" | "task_added" => pick(
            "Đã thêm công việc mới.",
            "タスクを追加しました。",
            "Added a task.",
        ),
        "chatroom_task_edited" | "task_edited" => pick(
            "Đã chỉnh sửa công việc.",
            "タスクを編集しました。",
            "Edited a task.",
        ),
        "chatroom_task_done" | "task_done" => pick(
            "Đã hoàn thành công việc.",
            "タスクを完了しました。",
            "Completed a task.",
        ),
        "chatroom_task_deleted" | "task_deleted" => pick(
            "Đã xóa công việc.",
            "タスクを削除しました。",
            "Deleted a task.",
        ),
        "chatroom_task_reopened" | "chatroom_task_incomplete" | "task_reopened" => pick(
            "Đã mở lại công việc.",
            "タスクを未完了に戻しました。",
            "Reopened a task.",
        ),
        "task_not_limit" | "chatroom_task_not_limit" => {
            pick("Không giới hạn", "期限なし", "No due date")
        }
        "task_status_done" => pick("Đã hoàn thành", "完了", "Done"),
        "task_status_open" => pick("Chưa hoàn thành", "未完了", "Open"),
        "task_uncompleted" | "task_incomplete" => {
            pick("Chưa hoàn thành", "未完了", "Incomplete")
        }
        "task_limit_date" | "chatroom_task_limit_date" => {
            pick("Hạn hoàn thành: ", "期限: ", "Due date: ")
        }
        "task_limit_time" | "chatroom_task_limit_time" => {
            pick("Thời hạn: ", "期限日時: ", "Due time: ")
        }
        "task_assigned" | "chatroom_task_assigned" | "task_assigned_to" => {
            pick("Người thực hiện: ", "担当者: ", "Assigned to: ")
        }
        "chatroom_file_uploaded" | "file_uploaded" => pick(
            "Đã tải tệp lên.",
            "ファイルをアップロードしました。",
            "Uploaded a file.",
        ),
        "chatroom_priv_changed" => pick(
            "Đã thay đổi quyền hạn.",
            "権限を変更しました。",
            "Permissions changed.",
        ),
        "chatroom_over_limit" => pick(
            "Nhóm đã đạt giới hạn tin nhắn hoặc dung lượng.",
            "グループの上限に達しました。",
            "This group chat has reached its limit.",
        ),
        "chatroom_invite_link_enabled" => pick(
            "Đã bật liên kết mời tham gia nhóm.",
            "招待リンクを有効にしました。",
            "Enabled the group invitation link.",
        ),
        "chatroom_invite_link_disabled" => pick(
            "Đã tắt liên kết mời tham gia nhóm.",
            "招待リンクを無効にしました。",
            "Disabled the group invitation link.",
        ),
        "chatroom_invite_link_changed" => pick(
            "Đã cập nhật liên kết mời nhóm.",
            "招待リンクを変更しました。",
            "Updated the group invitation link.",
        ),
        "chatroom_set_to_readonly" => pick(
            "Đã chuyển nhóm sang chế độ chỉ đọc.",
            "グループを閲覧のみに変更しました。",
            "Set group to read-only.",
        ),
        "chatroom_unset_readonly" => pick(
            "Đã tắt chế độ chỉ đọc của nhóm.",
            "グループの閲覧のみを解除しました。",
            "Removed read-only mode.",
        ),
        "contact_accept" | "contact_accepted" => pick(
            "Đã chấp nhận lời mời kết bạn.",
            "コンタクト承認されました。",
            "Accepted the contact request.",
        ),
        "contact_request" => pick(
            "Đã gửi lời mời kết bạn.",
            "コンタクト申請を送信しました。",
            "Sent a contact request.",
        ),
        "contact_added" => pick(
            "Đã thêm vào danh bạ.",
            "コンタクトに追加されました。",
            "Added to contacts.",
        ),
        "chatroom_live_started" | "live_started" => pick(
            "Đã bắt đầu cuộc gọi Chatwork Live.",
            "Chatwork Liveを開始しました。",
            "Started a Chatwork Live call.",
        ),
        "chatroom_live_ended" | "live_ended" => pick(
            "Cuộc gọi Chatwork Live đã kết thúc.",
            "Chatwork Liveを終了しました。",
            "Ended the Chatwork Live call.",
        ),
        other => other.replace('_', " "),
    }
}

/// Decode Chatwork HTML entities (`&lt;`, `&gt;`, `&amp;`, `&quot;`, `&#39;`, `&#x27;`,
/// `&apos;`, `&nbsp;`, and numeric `&#123;` / `&#x1F600;`) safely without altering unknown `&...;` text.
pub fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp..];
        if let Some(semi) = after.find(';') {
            // Reasonable upper bound for an HTML entity token to avoid scanning huge slices
            if semi > 1 && semi <= 12 {
                let entity = &after[1..semi];
                let decoded_char = if let Some(hex) = entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                {
                    u32::from_str_radix(hex, 16)
                        .ok()
                        .filter(|&cp| cp != 0)
                        .and_then(char::from_u32)
                } else if let Some(dec) = entity.strip_prefix('#') {
                    dec.parse::<u32>()
                        .ok()
                        .filter(|&cp| cp != 0)
                        .and_then(char::from_u32)
                } else {
                    match entity {
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "amp" => Some('&'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        "nbsp" => Some(' '),
                        _ => None,
                    }
                };

                if let Some(ch) = decoded_char {
                    out.push(ch);
                    rest = &after[semi + 1..];
                    continue;
                }
            }
        }
        out.push('&');
        rest = &rest[amp + 1..];
    }

    out.push_str(rest);
    out
}

/// Parse raw Chatwork message body into an AST of `BbNode`.
pub fn parse_bbcode(raw: &str) -> Vec<BbNode> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let (nodes, _) = parse_block(&normalized, 0, None, 0);
    nodes
}

/// Recursively extract all unique `Preview` and `Download` media file IDs (with optional filename)
/// from a parsed BBCode AST, preserving first-seen order and merging filename metadata when both
/// `[preview id=FID]` and `[download:FID]name[/download]` appear.
pub fn extract_media_file_ids(nodes: &[BbNode]) -> Vec<(u64, Option<String>)> {
    let mut ordered: Vec<(u64, Option<String>)> = Vec::new();
    let mut index_by_id: HashMap<u64, usize> = HashMap::new();

    fn record(
        file_id: u64,
        filename: Option<&str>,
        ordered: &mut Vec<(u64, Option<String>)>,
        index_by_id: &mut HashMap<u64, usize>,
    ) {
        let clean_name = filename
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        if let Some(&idx) = index_by_id.get(&file_id) {
            if ordered[idx].1.is_none() && clean_name.is_some() {
                ordered[idx].1 = clean_name;
            }
        } else {
            let idx = ordered.len();
            index_by_id.insert(file_id, idx);
            ordered.push((file_id, clean_name));
        }
    }

    fn walk(
        nodes: &[BbNode],
        ordered: &mut Vec<(u64, Option<String>)>,
        index_by_id: &mut HashMap<u64, usize>,
    ) {
        for node in nodes {
            match node {
                BbNode::Preview { file_id, .. } => {
                    record(*file_id, None, ordered, index_by_id);
                }
                BbNode::Download { file_id, filename } => {
                    record(*file_id, Some(filename), ordered, index_by_id);
                }
                BbNode::Info { title, body } => {
                    if let Some(t) = title {
                        walk(t, ordered, index_by_id);
                    }
                    walk(body, ordered, index_by_id);
                }
                BbNode::Quote { body, .. } => {
                    walk(body, ordered, index_by_id);
                }
                BbNode::Task { body, .. } => {
                    walk(body, ordered, index_by_id);
                }
                _ => {}
            }
        }
    }

    walk(nodes, &mut ordered, &mut index_by_id);
    ordered
}

/// Convenience helper extracting media file IDs directly from a raw BBCode message body.
pub fn extract_media_file_ids_from_raw(raw: &str) -> Vec<(u64, Option<String>)> {
    let nodes = parse_bbcode(raw);
    extract_media_file_ids(&nodes)
}

/// Extract clean readable plain text (used for notification previews, search snippets, translation).
pub fn to_plain_text(raw: &str) -> String {
    to_plain_text_with_lang(raw, "vi")
}

/// Extract clean readable plain text using a specific UI language for `[dtext:...]` system messages.
pub fn to_plain_text_with_lang(raw: &str, lang: &str) -> String {
    to_plain_text_resolved(raw, lang, |_| None)
}

/// Extract clean readable plain text while resolving `[pname:AID]`, `[piconname:AID]`,
/// `[To:AID]`, and `[rp aid=AID ...]` account IDs into real user display names.
pub fn to_plain_text_resolved<F>(raw: &str, lang: &str, resolve_name: F) -> String
where
    F: Fn(u64) -> Option<String>,
{
    let nodes = parse_bbcode(raw);
    let mut out = String::new();
    flatten_nodes_text_resolved(&nodes, lang, &resolve_name, &mut out);
    out.trim().to_string()
}

fn next_node_already_has_name(nodes: &[BbNode], idx: usize, account_id: u64, name: &str) -> bool {
    match nodes.get(idx + 1) {
        Some(BbNode::Text(t)) => t.trim_start().starts_with(name),
        Some(BbNode::Pname { account_id: aid }) if *aid == account_id => true,
        Some(BbNode::Picon {
            account_id: aid,
            with_name: true,
        }) if *aid == account_id => true,
        Some(BbNode::Picon {
            account_id: aid,
            with_name: false,
        }) if *aid == account_id => matches!(
            nodes.get(idx + 2),
            Some(BbNode::Pname { account_id: aid2 }) if *aid2 == account_id
        ),
        _ => false,
    }
}

fn emit_addressed_prefix(
    prefix: &str,
    nodes: &[BbNode],
    idx: usize,
    account_id: u64,
    resolved: Option<String>,
    out: &mut String,
) {
    let next_starts_with_space =
        matches!(nodes.get(idx + 1), Some(BbNode::Text(t)) if t.starts_with(' '));
    let next_is_linebreak = matches!(nodes.get(idx + 1), Some(BbNode::LineBreak));

    if let Some(name) = resolved {
        if next_node_already_has_name(nodes, idx, account_id, &name) {
            out.push_str(prefix);
            if !next_starts_with_space {
                out.push(' ');
            }
        } else {
            out.push_str(prefix);
            out.push(' ');
            out.push_str(&name);
            if !next_starts_with_space && !next_is_linebreak {
                out.push(' ');
            }
        }
    } else {
        out.push_str(prefix);
        out.push(' ');
    }
}

fn flatten_nodes_text_resolved<F>(
    nodes: &[BbNode],
    lang: &str,
    resolve_name: &F,
    out: &mut String,
) where
    F: Fn(u64) -> Option<String>,
{
    let lookup_clean = |aid: u64| -> Option<String> {
        resolve_name(aid)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };

    for (idx, node) in nodes.iter().enumerate() {
        match node {
            BbNode::Text(s) => out.push_str(s),
            BbNode::LineBreak => out.push('\n'),
            BbNode::Link { url } => out.push_str(url),
            BbNode::To { account_id } => {
                emit_addressed_prefix(
                    "TO",
                    nodes,
                    idx,
                    *account_id,
                    lookup_clean(*account_id),
                    out,
                );
            }
            BbNode::ToAll => out.push_str("TO ALL "),
            BbNode::Reply { account_id, .. } => {
                emit_addressed_prefix(
                    "RE",
                    nodes,
                    idx,
                    *account_id,
                    lookup_clean(*account_id),
                    out,
                );
            }
            BbNode::Picon {
                account_id,
                with_name,
            } => {
                if *with_name {
                    if let Some(name) = lookup_clean(*account_id) {
                        out.push_str(&name);
                    }
                }
            }
            BbNode::Pname { account_id } => {
                if let Some(name) = lookup_clean(*account_id) {
                    out.push_str(&name);
                }
            }
            BbNode::Emoticon { emoji, .. } => out.push_str(emoji),
            BbNode::Info { title, body } => {
                if let Some(t) = title {
                    flatten_nodes_text_resolved(t, lang, resolve_name, out);
                    out.push('\n');
                }
                flatten_nodes_text_resolved(body, lang, resolve_name, out);
                out.push('\n');
            }
            BbNode::Code { content } => {
                out.push_str(content);
                out.push('\n');
            }
            BbNode::Quote { body, .. } => {
                flatten_nodes_text_resolved(body, lang, resolve_name, out);
                out.push('\n');
            }
            BbNode::Task { body, .. } => {
                flatten_nodes_text_resolved(body, lang, resolve_name, out);
                out.push('\n');
            }
            BbNode::Hr => out.push_str("\n---\n"),
            BbNode::Download { filename, .. } => {
                out.push('[');
                out.push_str(filename);
                out.push(']');
            }
            BbNode::Preview { .. } => {}
            BbNode::SystemText { key } => out.push_str(&lookup_dtext(key, lang)),
            BbNode::Deleted => {
                if lang.starts_with("ja") {
                    out.push_str("メッセージは削除されました");
                } else if lang.starts_with("en") {
                    out.push_str("This message was deleted");
                } else {
                    out.push_str("Tin nhắn đã bị xóa");
                }
            }
        }
    }
}

/// Extract only the inner text of `[code]...[/code]` tags when copying code blocks
/// (with Chatwork HTML entities decoded).
pub fn extract_code_tag_content(text: &str) -> Option<String> {
    static CODE_RE: OnceLock<Regex> = OnceLock::new();
    let re = CODE_RE.get_or_init(|| Regex::new(r"(?is)\[code\]([\s\S]*?)\[/code\]").unwrap());
    let mut parts = Vec::new();
    for cap in re.captures_iter(text) {
        if let Some(inner) = cap.get(1) {
            let trimmed = strip_single_surrounding_newlines(inner.as_str());
            parts.push(decode_html_entities(trimmed));
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

fn strip_single_surrounding_newlines(s: &str) -> &str {
    let s = s.strip_prefix("\r\n").or_else(|| s.strip_prefix('\n')).unwrap_or(s);
    s.strip_suffix("\r\n").or_else(|| s.strip_suffix('\n')).unwrap_or(s)
}

const MAX_DEPTH: usize = 16;

fn parse_block(
    input: &str,
    start: usize,
    closing_tag: Option<&str>,
    depth: usize,
) -> (Vec<BbNode>, usize) {
    let mut nodes: Vec<BbNode> = Vec::new();
    let mut i = start;
    let bytes = input.as_bytes();
    let len = input.len();
    let mut text_buf = String::new();

    let flush_text = |buf: &mut String, out: &mut Vec<BbNode>| {
        if !buf.is_empty() {
            let taken = std::mem::take(buf);
            emit_inline_text(&taken, out);
        }
    };

    while i < len {
        // Check closing tag first
        if let Some(close) = closing_tag {
            if starts_with_ignore_ascii_case(&input[i..], close) {
                flush_text(&mut text_buf, &mut nodes);
                return (nodes, i + close.len());
            }
            // Gracefully terminate an unclosed `[task ...]` before an enclosing `[/info]`
            // without consuming `[/info]` so the parent `[info]` box closes intact.
            if close.eq_ignore_ascii_case("[/task]")
                && starts_with_ignore_ascii_case(&input[i..], "[/info]")
            {
                flush_text(&mut text_buf, &mut nodes);
                return (nodes, i);
            }
        }

        if bytes[i] == b'[' && depth < MAX_DEPTH {
            let rest = &input[i..];

            // [code]...[/code] — raw verbatim body (no inner BBCode expansion, HTML entities decoded)
            if starts_with_ignore_ascii_case(rest, "[code]") {
                if let Some(close_rel) = find_ignore_ascii_case(&rest[6..], "[/code]") {
                    flush_text(&mut text_buf, &mut nodes);
                    let raw_code = strip_single_surrounding_newlines(&rest[6..6 + close_rel]);
                    let content = decode_html_entities(raw_code);
                    nodes.push(BbNode::Code { content });
                    i += 6 + close_rel + 7;
                    if i < len && input.as_bytes()[i] == b'\n' {
                        i += 1;
                    }
                    continue;
                }
            }

            // [info]...[/info] (tolerating arbitrary whitespace/newlines before optional [title])
            if starts_with_ignore_ascii_case(rest, "[info]") {
                flush_text(&mut text_buf, &mut nodes);
                let mut inner_start = i + 6;
                let ws_skip = skip_ws_and_newlines(input, inner_start);
                let mut title = None;

                if starts_with_ignore_ascii_case(&input[ws_skip..], "[title]")
                    && find_ignore_ascii_case(&input[ws_skip + 7..], "[/title]").is_some()
                {
                    let (mut title_nodes, after_title) =
                        parse_block(input, ws_skip + 7, Some("[/title]"), depth + 1);
                    trim_trailing_breaks(&mut title_nodes);
                    title = Some(title_nodes);
                    inner_start = after_title;
                    if inner_start < len && input.as_bytes()[inner_start] == b'\n' {
                        inner_start += 1;
                    }
                } else if inner_start < len && input.as_bytes()[inner_start] == b'\n' {
                    inner_start += 1;
                }

                let (mut body_nodes, next_pos) =
                    parse_block(input, inner_start, Some("[/info]"), depth + 1);
                trim_trailing_breaks(&mut body_nodes);
                nodes.push(BbNode::Info {
                    title,
                    body: body_nodes,
                });
                i = next_pos;
                if i < len && input.as_bytes()[i] == b'\n' {
                    i += 1;
                }
                continue;
            }

            // Standalone [title]...[/title] (rendered as titled Info header block)
            if starts_with_ignore_ascii_case(rest, "[title]")
                && find_ignore_ascii_case(&rest[7..], "[/title]").is_some()
            {
                flush_text(&mut text_buf, &mut nodes);
                let (mut title_nodes, next_pos) =
                    parse_block(input, i + 7, Some("[/title]"), depth + 1);
                trim_trailing_breaks(&mut title_nodes);
                nodes.push(BbNode::Info {
                    title: Some(title_nodes),
                    body: Vec::new(),
                });
                i = next_pos;
                if i < len && input.as_bytes()[i] == b'\n' {
                    i += 1;
                }
                continue;
            }

            // [qt]...[/qt] (tolerating whitespace/newlines before optional [qtmeta ...])
            if starts_with_ignore_ascii_case(rest, "[qt]") {
                flush_text(&mut text_buf, &mut nodes);
                let mut inner_start = i + 4;
                let ws_skip = skip_ws_and_newlines(input, inner_start);
                let mut author_id = None;
                let mut timestamp = None;

                if let Some((aid, ts, meta_len)) = parse_qtmeta(&input[ws_skip..]) {
                    author_id = aid;
                    timestamp = ts;
                    inner_start = ws_skip + meta_len;
                    if inner_start < len && input.as_bytes()[inner_start] == b'\n' {
                        inner_start += 1;
                    }
                } else if inner_start < len && input.as_bytes()[inner_start] == b'\n' {
                    inner_start += 1;
                }

                let (mut body_nodes, next_pos) =
                    parse_block(input, inner_start, Some("[/qt]"), depth + 1);
                trim_trailing_breaks(&mut body_nodes);
                nodes.push(BbNode::Quote {
                    author_id,
                    timestamp,
                    body: body_nodes,
                });
                i = next_pos;
                if i < len && input.as_bytes()[i] == b'\n' {
                    i += 1;
                }
                continue;
            }

            // [task aid=123,456 lt=1700000000 tt=date st=open]...[/task]
            if let Some((assignee_ids, limit_time, limit_type, status, tag_len)) =
                parse_task_tag(rest)
            {
                flush_text(&mut text_buf, &mut nodes);
                let mut inner_start = i + tag_len;
                if inner_start < len && input.as_bytes()[inner_start] == b'\n' {
                    inner_start += 1;
                }
                let (mut body_nodes, next_pos) =
                    parse_block(input, inner_start, Some("[/task]"), depth + 1);
                trim_trailing_breaks(&mut body_nodes);
                nodes.push(BbNode::Task {
                    assignee_ids,
                    limit_time,
                    limit_type,
                    status,
                    body: body_nodes,
                });
                i = next_pos;
                if i < len && input.as_bytes()[i] == b'\n' {
                    i += 1;
                }
                continue;
            }

            // [hr]
            if starts_with_ignore_ascii_case(rest, "[hr]") {
                flush_text(&mut text_buf, &mut nodes);
                nodes.push(BbNode::Hr);
                i += 4;
                if i < len && input.as_bytes()[i] == b'\n' {
                    i += 1;
                }
                continue;
            }

            // [toall]
            if starts_with_ignore_ascii_case(rest, "[toall]") {
                flush_text(&mut text_buf, &mut nodes);
                nodes.push(BbNode::ToAll);
                i += 7;
                continue;
            }

            // [deleted]
            if starts_with_ignore_ascii_case(rest, "[deleted]") {
                flush_text(&mut text_buf, &mut nodes);
                nodes.push(BbNode::Deleted);
                i += 9;
                continue;
            }

            // [To:123]
            if let Some((aid, tag_len)) = parse_bracket_id(rest, "[to:") {
                flush_text(&mut text_buf, &mut nodes);
                nodes.push(BbNode::To { account_id: aid });
                i += tag_len;
                continue;
            }

            // [picon:123] / [piconname:123] / [pname:123]
            if let Some((aid, tag_len)) = parse_bracket_id(rest, "[piconname:") {
                flush_text(&mut text_buf, &mut nodes);
                nodes.push(BbNode::Picon {
                    account_id: aid,
                    with_name: true,
                });
                i += tag_len;
                continue;
            }
            if let Some((aid, tag_len)) = parse_bracket_id(rest, "[picon:") {
                flush_text(&mut text_buf, &mut nodes);
                nodes.push(BbNode::Picon {
                    account_id: aid,
                    with_name: false,
                });
                i += tag_len;
                continue;
            }
            if let Some((aid, tag_len)) = parse_bracket_id(rest, "[pname:") {
                flush_text(&mut text_buf, &mut nodes);
                nodes.push(BbNode::Pname { account_id: aid });
                i += tag_len;
                continue;
            }

            // [rp aid=123 to=456-789] (attributes in any order)
            if let Some((aid, rid, mid, tag_len)) = parse_rp_tag(rest) {
                flush_text(&mut text_buf, &mut nodes);
                nodes.push(BbNode::Reply {
                    account_id: aid,
                    room_id: rid,
                    message_id: mid,
                });
                i += tag_len;
                continue;
            }

            // [download:123]filename[/download]
            if let Some((fid, tag_len)) = parse_bracket_id(rest, "[download:") {
                if let Some(close_rel) = find_ignore_ascii_case(&rest[tag_len..], "[/download]") {
                    flush_text(&mut text_buf, &mut nodes);
                    let raw_name = rest[tag_len..tag_len + close_rel].trim();
                    let filename = decode_html_entities(raw_name);
                    nodes.push(BbNode::Download {
                        file_id: fid,
                        filename,
                    });
                    i += tag_len + close_rel + 11;
                    continue;
                }
            }

            // [preview id=123 ht=150] (attributes in any order)
            if let Some((fid, ht, tag_len)) = parse_preview_tag(rest) {
                flush_text(&mut text_buf, &mut nodes);
                nodes.push(BbNode::Preview {
                    file_id: fid,
                    height: ht,
                });
                i += tag_len;
                continue;
            }

            // [dtext:key]
            if starts_with_ignore_ascii_case(rest, "[dtext:") {
                if let Some(end_bracket) = rest.find(']') {
                    let key = rest[7..end_bracket].trim();
                    if !key.is_empty() && !key.contains('\n') {
                        flush_text(&mut text_buf, &mut nodes);
                        nodes.push(BbNode::SystemText {
                            key: key.to_string(),
                        });
                        i += end_bracket + 1;
                        continue;
                    }
                }
            }
        }

        // Advance one UTF-8 character
        let ch = input[i..].chars().next().unwrap();
        if ch == '\n' {
            flush_text(&mut text_buf, &mut nodes);
            nodes.push(BbNode::LineBreak);
        } else {
            text_buf.push(ch);
        }
        i += ch.len_utf8();
    }

    flush_text(&mut text_buf, &mut nodes);
    (nodes, i)
}

fn skip_ws_and_newlines(input: &str, mut pos: usize) -> usize {
    let bytes = input.as_bytes();
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t' | b'\n') {
        pos += 1;
    }
    pos
}

fn trim_trailing_breaks(nodes: &mut Vec<BbNode>) {
    while matches!(nodes.last(), Some(BbNode::LineBreak)) {
        nodes.pop();
    }
}

fn emit_inline_text(raw_text: &str, out: &mut Vec<BbNode>) {
    // Decode HTML entities AFTER BBCode tag tokenization so encoded brackets like `&#91;info&#93;`
    // never forge BBCode tags, while URLs with `&amp;` and prose with `&lt;`/`&gt;`/`&#39;` decode cleanly.
    let decoded = decode_html_entities(raw_text);
    let text = decoded.as_str();

    static URL_RE: OnceLock<Regex> = OnceLock::new();
    let url_re = URL_RE.get_or_init(|| Regex::new(r#"https?://[^\s<>"'\[\]]+"#).unwrap());

    let mut cursor = 0;
    for m in url_re.find_iter(text) {
        if m.start() > cursor {
            emit_emoticons(&text[cursor..m.start()], out);
        }
        let mut url = m.as_str();
        // Trim trailing punctuation commonly attached to URLs in prose
        while let Some(last) = url.chars().last() {
            if matches!(last, '.' | ',' | ';' | ')' | '!' | '?') && !url.ends_with("()") {
                if last == ')' && url.matches('(').count() == url.matches(')').count() {
                    break;
                }
                url = &url[..url.len() - last.len_utf8()];
            } else {
                break;
            }
        }
        out.push(BbNode::Link {
            url: url.to_string(),
        });
        cursor = m.start() + url.len();
    }
    if cursor < text.len() {
        emit_emoticons(&text[cursor..], out);
    }
}

fn emit_emoticons(segment: &str, out: &mut Vec<BbNode>) {
    let mut i = 0;
    let mut buf = String::new();
    let len = segment.len();

    while i < len {
        let rest = &segment[i..];
        let mut matched: Option<&EmoticonDef> = None;

        // Match Chatwork emoticon codes (parenthesized codes match anywhere; short punctuation codes must be bounded)
        for def in CHATWORK_EMOTICONS {
            if rest.starts_with(def.code) {
                let is_paren = def.code.starts_with('(') && def.code.ends_with(')');
                if is_paren {
                    matched = Some(def);
                    break;
                }
                let prev_ok = i == 0
                    || segment[..i]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_whitespace());
                let after = &rest[def.code.len()..];
                let next_ok = after.is_empty()
                    || after.chars().next().is_some_and(|c| c.is_whitespace());
                if prev_ok && next_ok {
                    matched = Some(def);
                    break;
                }
            }
        }

        if let Some(def) = matched {
            if !buf.is_empty() {
                out.push(BbNode::Text(std::mem::take(&mut buf)));
            }
            out.push(BbNode::Emoticon {
                code: def.code.to_string(),
                emoji: def.emoji,
                label: def.label,
            });
            i += def.code.len();
        } else {
            let ch = rest.chars().next().unwrap();
            buf.push(ch);
            i += ch.len_utf8();
        }
    }

    if !buf.is_empty() {
        out.push(BbNode::Text(buf));
    }
}

fn starts_with_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    haystack.len() >= needle.len()
        && haystack.is_char_boundary(needle.len())
        && haystack[..needle.len()].eq_ignore_ascii_case(needle)
}

fn find_ignore_ascii_case(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    let nb_len = needle.len();
    let hb_len = haystack.len();
    if hb_len < nb_len {
        return None;
    }
    for i in 0..=hb_len - nb_len {
        if haystack.is_char_boundary(i)
            && haystack.is_char_boundary(i + nb_len)
            && haystack[i..i + nb_len].eq_ignore_ascii_case(needle)
        {
            return Some(i);
        }
    }
    None
}

fn parse_bracket_id(rest: &str, prefix: &str) -> Option<(u64, usize)> {
    if !starts_with_ignore_ascii_case(rest, prefix) {
        return None;
    }
    let after = &rest[prefix.len()..];
    let end = after.find(']')?;
    let id_str = after[..end].trim();
    if id_str.is_empty() || !id_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id = id_str.parse::<u64>().ok()?;
    Some((id, prefix.len() + end + 1))
}

/// Extract the attribute body inside `[tagname ...]` (returning `inside` and total byte length).
fn extract_attr_tag<'a>(rest: &'a str, tag_name: &str) -> Option<(&'a str, usize)> {
    if !rest.starts_with('[') {
        return None;
    }
    let after_open = &rest[1..];
    if !starts_with_ignore_ascii_case(after_open, tag_name) {
        return None;
    }
    let after_name = &after_open[tag_name.len()..];
    let next = after_name.chars().next()?;
    if next != ']' && !next.is_whitespace() {
        return None;
    }
    let end = rest.find(']')?;
    // Reject tags spanning newlines
    if rest[..end].contains('\n') {
        return None;
    }
    let inside = &rest[1 + tag_name.len()..end];
    Some((inside, end + 1))
}

fn iter_tag_attrs(inside: &str) -> impl Iterator<Item = (&str, &str)> {
    inside.split_whitespace().filter_map(|token| {
        let (k, v) = token.split_once('=')?;
        let cleaned = v.trim_matches(|c| c == '"' || c == '\'');
        Some((k, cleaned))
    })
}

fn parse_rp_tag(rest: &str) -> Option<(u64, u64, String, usize)> {
    let (inside, total_len) = extract_attr_tag(rest, "rp")?;
    let mut aid = None;
    let mut rid = None;
    let mut mid = None;
    for (k, v) in iter_tag_attrs(inside) {
        if k.eq_ignore_ascii_case("aid") {
            aid = v.parse::<u64>().ok();
        } else if k.eq_ignore_ascii_case("to") {
            if let Some((r, m)) = v.split_once('-') {
                rid = r.parse::<u64>().ok();
                if !m.is_empty() && m.bytes().all(|b| b.is_ascii_digit()) {
                    mid = Some(m.to_string());
                }
            }
        }
    }
    Some((aid?, rid?, mid?, total_len))
}

fn parse_qtmeta(rest: &str) -> Option<(Option<u64>, Option<i64>, usize)> {
    let (inside, total_len) = extract_attr_tag(rest, "qtmeta")?;
    let mut aid = None;
    let mut time = None;
    for (k, v) in iter_tag_attrs(inside) {
        if k.eq_ignore_ascii_case("aid") {
            aid = v.parse::<u64>().ok();
        } else if k.eq_ignore_ascii_case("time") {
            time = v.parse::<i64>().ok();
        }
    }
    Some((aid, time, total_len))
}

fn parse_preview_tag(rest: &str) -> Option<(u64, Option<u32>, usize)> {
    let (inside, total_len) = extract_attr_tag(rest, "preview")?;
    let mut id = None;
    let mut ht = None;
    for (k, v) in iter_tag_attrs(inside) {
        if k.eq_ignore_ascii_case("id") {
            id = v.parse::<u64>().ok();
        } else if k.eq_ignore_ascii_case("ht") {
            ht = v.parse::<u32>().ok();
        }
    }
    Some((id?, ht, total_len))
}

fn parse_task_tag(
    rest: &str,
) -> Option<(
    Vec<u64>,
    Option<i64>,
    Option<String>,
    Option<String>,
    usize,
)> {
    let (inside, total_len) = extract_attr_tag(rest, "task")?;
    let mut assignee_ids: Vec<u64> = Vec::new();
    let mut limit_time: Option<i64> = None;
    let mut limit_type: Option<String> = None;
    let mut status: Option<String> = None;

    for (k, v) in iter_tag_attrs(inside) {
        if k.eq_ignore_ascii_case("aid") {
            for part in v.split(',') {
                if let Ok(id) = part.trim().parse::<u64>() {
                    if id > 0 && !assignee_ids.contains(&id) {
                        assignee_ids.push(id);
                    }
                }
            }
        } else if k.eq_ignore_ascii_case("lt") || k.eq_ignore_ascii_case("limit") {
            if let Ok(ts) = v.parse::<i64>() {
                if ts > 0 {
                    limit_time = Some(ts);
                }
            }
        } else if k.eq_ignore_ascii_case("tt") || k.eq_ignore_ascii_case("ltype") {
            let clean = v.trim().to_ascii_lowercase();
            if !clean.is_empty() {
                limit_type = Some(clean);
            }
        } else if k.eq_ignore_ascii_case("st") || k.eq_ignore_ascii_case("status") {
            let clean = v.trim().to_ascii_lowercase();
            if !clean.is_empty() {
                status = Some(clean);
            }
        }
    }

    Some((assignee_ids, limit_time, limit_type, status, total_len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_info_with_title_code_and_mentions() {
        let raw = "[To:101]Alice\n[info][title]Release v2[/title]Check [code]let x = [info];[/code]\n[hr]\nSee https://example.com/a?b=1 (bow)[/info]";
        let nodes = parse_bbcode(raw);
        assert!(matches!(nodes[0], BbNode::To { account_id: 101 }));
        let info = nodes
            .iter()
            .find(|n| matches!(n, BbNode::Info { .. }))
            .expect("Info box");
        match info {
            BbNode::Info { title, body } => {
                assert_eq!(title.as_ref().unwrap(), &[BbNode::Text("Release v2".into())]);
                assert!(body
                    .iter()
                    .any(|n| matches!(n, BbNode::Code { content } if content == "let x = [info];")));
                assert!(body.iter().any(|n| matches!(n, BbNode::Hr)));
                assert!(body
                    .iter()
                    .any(|n| matches!(n, BbNode::Link { url } if url == "https://example.com/a?b=1")));
                assert!(body
                    .iter()
                    .any(|n| matches!(n, BbNode::Emoticon { code, .. } if code == "(bow)")));
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn parses_quote_reply_download_and_preview_with_any_attribute_order() {
        let raw = "[rp to=999-12345 aid=42 extra=1]Bob\n[qt]\n  [qtmeta time=1700000000 aid=42 lang=ja]\nHello :)[/qt][preview ht=150 id=77 width=200][download:77]spec &amp; notes &#39;v2&#39;.pdf[/download]";
        let nodes = parse_bbcode(raw);
        assert!(nodes.iter().any(|n| matches!(
            n,
            BbNode::Reply { account_id: 42, room_id: 999, message_id } if message_id == "12345"
        )));
        assert!(nodes.iter().any(|n| matches!(
            n,
            BbNode::Quote { author_id: Some(42), timestamp: Some(1700000000), .. }
        )));
        assert!(nodes
            .iter()
            .any(|n| matches!(n, BbNode::Preview { file_id: 77, height: Some(150) })));
        assert!(nodes.iter().any(|n| matches!(
            n,
            BbNode::Download { file_id: 77, filename } if filename == "spec & notes 'v2'.pdf"
        )));
    }

    #[test]
    fn decodes_html_entities_without_forging_bbcode_tags() {
        let raw = "Use &lt;div&gt; &amp; &quot;quotes&quot; don&#39;t &#x27;break&#x27; &#91;info&#93; https://example.com/p?a=1&amp;b=2&gt;\n[code]\nif (a &lt; b &amp;&amp; c &gt; 0) { return &quot;ok&quot;; }\n[/code]";
        let nodes = parse_bbcode(raw);

        // Encoded `&#91;info&#93;` must stay plain text and NOT create a BbNode::Info
        assert!(!nodes.iter().any(|n| matches!(n, BbNode::Info { .. })));

        // Text entities decoded
        let joined_text: String = nodes
            .iter()
            .filter_map(|n| match n {
                BbNode::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert!(joined_text.contains("Use <div> & \"quotes\" don't 'break' [info]"));

        // URL stops before decoded `>` and decodes `&amp;`
        assert!(nodes
            .iter()
            .any(|n| matches!(n, BbNode::Link { url } if url == "https://example.com/p?a=1&b=2")));

        // Code block decodes entities verbatim
        assert!(nodes.iter().any(|n| matches!(
            n,
            BbNode::Code { content } if content == r#"if (a < b && c > 0) { return "ok"; }"#
        )));
        assert_eq!(
            extract_code_tag_content(raw).as_deref(),
            Some(r#"if (a < b && c > 0) { return "ok"; }"#)
        );
    }

    #[test]
    fn handles_whitespace_before_title_standalone_title_and_nested_blocks() {
        let raw = "[info]\n  [title]Outer &amp; Title[/title]\n[qt][qtmeta aid=7 time=100][info][title]Inner[/title][code]x < y[/code][/info][/qt][/info]\n[title]Standalone Header[/title]";
        let nodes = parse_bbcode(raw);

        // Outer info box has title attached despite newline+spaces
        match &nodes[0] {
            BbNode::Info { title, body } => {
                assert_eq!(
                    title.as_ref().unwrap(),
                    &[BbNode::Text("Outer & Title".into())]
                );
                assert!(matches!(body[0], BbNode::Quote { author_id: Some(7), .. }));
                if let BbNode::Quote { body: qbody, .. } = &body[0] {
                    assert!(matches!(qbody[0], BbNode::Info { .. }));
                }
            }
            other => panic!("Expected outer Info node, got {other:?}"),
        }

        // Standalone [title] becomes titled Info header
        assert!(nodes.iter().any(|n| matches!(
            n,
            BbNode::Info { title: Some(t), body } if body.is_empty() && t == &[BbNode::Text("Standalone Header".into())]
        )));
    }

    #[test]
    fn parses_system_dtext_and_piconname_and_localizes_keys() {
        let raw = "[info][title][dtext:chatroom_task_edited][/title][piconname:55] [dtext:task_limit_date]2026/12/20[/info]";
        let nodes = parse_bbcode(raw);
        assert!(nodes.iter().any(|n| matches!(n, BbNode::Info { .. })));

        assert_eq!(
            to_plain_text_with_lang(raw, "vi"),
            "Đã chỉnh sửa công việc.\n Hạn hoàn thành: 2026/12/20"
        );
        assert_eq!(
            to_plain_text_with_lang(raw, "en"),
            "Edited a task.\n Due date: 2026/12/20"
        );
        assert_eq!(
            to_plain_text_with_lang(raw, "ja"),
            "タスクを編集しました。\n 期限: 2026/12/20"
        );
        assert!(!lookup_dtext("chatroom_over_limit", "vi").is_empty());
        assert!(!lookup_dtext("contact_accept", "en").is_empty());
        assert!(!lookup_dtext("chatroom_chat_edited", "ja").is_empty());
    }

    #[test]
    fn extracts_deduplicated_media_file_ids_recursively_and_merges_filenames() {
        let raw = "[preview id=101 ht=150][download:101]photo.png[/download]\n[info][download:202]report.pdf[/download][preview id=202 ht=120][/info]\n[qt][preview id=303][/qt]";
        let nodes = parse_bbcode(raw);
        let media = extract_media_file_ids(&nodes);
        assert_eq!(
            media,
            vec![
                (101, Some("photo.png".to_string())),
                (202, Some("report.pdf".to_string())),
                (303, None),
            ]
        );
        assert_eq!(extract_media_file_ids_from_raw(raw), media);
    }

    #[test]
    fn extracts_code_only_and_maps_all_49_live_reaction_keys() {
        let extracted = extract_code_tag_content("Intro\n[code]\nfn main() {}\n[/code]\nOutro");
        assert_eq!(extracted.as_deref(), Some("fn main() {}"));

        // Verify all 49 official live Chatwork Web reaction keys resolve accurately & case-insensitively.
        assert_eq!(reaction_emoji("yes"), "👍");
        assert_eq!(reaction_emoji("YES"), "👍");
        assert_eq!(reaction_emoji("moreSmile"), "😄");
        assert_eq!(reaction_emoji("moresmile"), "😄");
        assert_eq!(reaction_emoji("wrySmile"), "😬");
        assert_eq!(reaction_emoji("WRYSMILE"), "😬");

        let non_yes_48 = [
            "roger", "bow", "cracker", "dance", "clap", "heart", "smile", "moreSmile", "muscle",
            "lightbulb", "think", "please", "sweat", "tears", "gogo", "coffee", "beer",
            "handshake", "star", "cake", "love", "surprise", "nod", "blush", "quick", "sad",
            "lucky", "wink", "mumu", "kiss", "tongueout", "wonder", "snooze", "grin", "talk",
            "yawn", "puke", "ikemen", "otaku", "ninmari", "shake", "wrySmile", "whew",
            "komanechi", "anger", "devil", "flower", "eat",
        ];
        assert_eq!(non_yes_48.len(), 48);
        for key in non_yes_48 {
            let mapped = reaction_emoji(key);
            assert_ne!(
                mapped, "👍",
                "live Chatwork reaction key '{key}' should have a dedicated emoji instead of fallback 👍"
            );
            assert_eq!(
                mapped,
                reaction_emoji(&key.to_ascii_uppercase()),
                "reaction_emoji must be case-insensitive for '{key}'"
            );
        }
    }

    #[test]
    fn parses_task_tags_with_multiple_assignees_status_media_and_unclosed_fallback() {
        let raw = "[info][title][dtext:task_added][/title][task aid=101,202 lt=1700000000 tt=date]Review &amp; deploy\n[preview id=88][download:88]plan.pdf[/download][/task][/info]";
        let nodes = parse_bbcode(raw);
        let BbNode::Info { title, body } = &nodes[0] else {
            panic!("Expected Info wrapper");
        };
        assert!(title.is_some());
        match &body[0] {
            BbNode::Task {
                assignee_ids,
                limit_time,
                limit_type,
                status,
                body: task_body,
            } => {
                assert_eq!(assignee_ids, &vec![101, 202]);
                assert_eq!(*limit_time, Some(1700000000));
                assert_eq!(limit_type.as_deref(), Some("date"));
                assert_eq!(*status, None);
                assert!(task_body
                    .iter()
                    .any(|n| matches!(n, BbNode::Text(t) if t == "Review & deploy")));
            }
            other => panic!("Expected Task node, got {other:?}"),
        }
        assert_eq!(
            extract_media_file_ids(&nodes),
            vec![(88, Some("plan.pdf".to_string()))]
        );
        assert!(to_plain_text_with_lang(raw, "en").contains("Review & deploy"));

        // Arbitrary attribute order + done status
        let done_raw = "[task st=done aid=101]Finished![/task]";
        let done_nodes = parse_bbcode(done_raw);
        assert!(matches!(
            &done_nodes[0],
            BbNode::Task {
                assignee_ids,
                status: Some(st),
                body,
                ..
            } if assignee_ids == &vec![101] && st == "done" && body == &vec![BbNode::Text("Finished!".into())]
        ));

        // Unclosed [task ...] stops cleanly before enclosing [/info]
        let unclosed_raw = "[info][task aid=77]Body without close[/info]After";
        let unclosed_nodes = parse_bbcode(unclosed_raw);
        assert!(matches!(&unclosed_nodes[0], BbNode::Info { body, .. } if matches!(&body[0], BbNode::Task { assignee_ids, .. } if assignee_ids == &vec![77])));
        assert!(unclosed_nodes
            .iter()
            .any(|n| matches!(n, BbNode::Text(t) if t == "After")));

        // Expanded task dtext keys
        assert_eq!(lookup_dtext("task_not_limit", "en"), "No due date");
        assert_eq!(lookup_dtext("task_status_done", "vi"), "Đã hoàn thành");
        assert_eq!(lookup_dtext("task_uncompleted", "ja"), "未完了");
        assert_eq!(lookup_dtext("chatroom_task_limit_date", "en"), "Due date: ");
    }

    #[test]
    fn parses_pname_and_resolves_user_names_in_plain_text_without_leaking_tags() {
        let parsed = parse_bbcode("[picon:55][pname:55] [PNAME: 77]");
        assert_eq!(
            parsed,
            vec![
                BbNode::Picon {
                    account_id: 55,
                    with_name: false
                },
                BbNode::Pname { account_id: 55 },
                BbNode::Text(" ".into()),
                BbNode::Pname { account_id: 77 },
            ]
        );

        let resolver = |aid: u64| match aid {
            55 => Some("Alice Nguyen".to_string()),
            77 => Some("Bob Tran".to_string()),
            _ => None,
        };

        // [pname:55] resolves cleanly; unknown IDs become "" (never leak "[pname:...]")
        assert_eq!(
            to_plain_text_resolved("[pname:55] joined", "en", resolver),
            "Alice Nguyen joined"
        );
        assert_eq!(
            to_plain_text_resolved("[pname:999] joined", "en", resolver),
            "joined"
        );
        assert!(!to_plain_text("[pname:55] hello").contains("pname"));

        // [piconname:55] and paired [picon:55][pname:55] resolve once without duplication
        assert_eq!(
            to_plain_text_resolved("[piconname:55][dtext:chatroom_added]", "en", resolver),
            "Alice Nguyen joined the group."
        );
        assert_eq!(
            to_plain_text_resolved("[picon:55][pname:55] completed task", "en", resolver),
            "Alice Nguyen completed task"
        );

        // Bare [To:55] injects resolved name; [To:55]Alice Nguyen and [To:55][pname:55] deduplicate cleanly
        assert_eq!(
            to_plain_text_resolved("[To:55] please review", "en", resolver),
            "TO Alice Nguyen please review"
        );
        assert_eq!(
            to_plain_text_resolved("[To:55]", "en", resolver),
            "TO Alice Nguyen"
        );
        assert_eq!(
            to_plain_text_resolved("[To:55]Alice Nguyen\nPlease review", "en", resolver),
            "TO Alice Nguyen\nPlease review"
        );
        assert_eq!(
            to_plain_text_resolved("[To:55][pname:55] please review", "en", resolver),
            "TO Alice Nguyen please review"
        );

        // [rp ...] injects resolved name when bare and deduplicates when followed by name
        assert_eq!(
            to_plain_text_resolved("[rp aid=77 to=10-20]Thanks!", "en", resolver),
            "RE Bob Tran Thanks!"
        );
        assert_eq!(
            to_plain_text_resolved("[rp aid=77 to=10-20]Bob Tran\nThanks!", "en", resolver),
            "RE Bob Tran\nThanks!"
        );
    }

    #[test]
    fn maps_all_official_reactions_and_emoticon_codes_to_chatwork_cdn_gifs() {
        let all_50_reactions = [
            "smile", "sad", "moreSmile", "lucky", "surprise", "wink", "tears", "sweat", "mumu",
            "kiss", "tongueout", "blush", "wonder", "snooze", "love", "grin", "talk", "yawn",
            "puke", "ikemen", "otaku", "ninmari", "nod", "shake", "wrySmile", "whew", "clap",
            "bow", "roger", "muscle", "dance", "komanechi", "gogo", "think", "please", "quick",
            "anger", "devil", "lightbulb", "star", "heart", "flower", "cracker", "eat", "cake",
            "coffee", "beer", "handshake", "yes", "ec14",
        ];
        assert_eq!(all_50_reactions.len(), 50);

        for key in all_50_reactions {
            let url = emoticon_cdn_url_for_reaction(key)
                .unwrap_or_else(|| panic!("missing CDN URL for reaction '{key}'"));
            assert!(
                url.starts_with(CHATWORK_EMOTICON_CDN_BASE) && url.ends_with(".gif"),
                "unexpected reaction CDN URL for '{key}': {url}"
            );
            assert_eq!(
                Some(url),
                emoticon_cdn_url_for_reaction(&key.to_ascii_uppercase()),
                "reaction CDN URL lookup must be case-insensitive for '{key}'"
            );
        }

        // Spot-check non-obvious filenames from live index.js
        assert_eq!(
            emoticon_asset_filename_for_reaction("moreSmile"),
            Some("emo_more_smile.gif")
        );
        assert_eq!(
            emoticon_asset_filename_for_reaction("wrySmile"),
            Some("emo_wry_smile.gif")
        );
        assert_eq!(
            emoticon_asset_filename_for_reaction("ec14"),
            Some("emo_ceo.gif")
        );
        assert_eq!(emoticon_asset_filename_for_reaction("unknown_xyz"), None);

        // Every single entry in CHATWORK_EMOTICONS must resolve to a valid CDN GIF URL
        assert_eq!(CHATWORK_EMOTICONS.len(), 50);
        for def in CHATWORK_EMOTICONS {
            let url = emoticon_cdn_url_for_code(def.code)
                .unwrap_or_else(|| panic!("missing CDN URL for emoticon code '{}'", def.code));
            assert!(
                url.starts_with("https://assets.chatwork.com/images/emoticon2x/emo_")
                    && url.ends_with(".gif"),
                "unexpected emoticon CDN URL for '{}': {url}",
                def.code
            );
        }

        assert_eq!(
            emoticon_asset_filename_for_code(":D"),
            Some("emo_more_smile.gif")
        );
        assert_eq!(
            emoticon_asset_filename_for_code("(^^;)"),
            Some("emo_wry_smile.gif")
        );
        assert_eq!(
            emoticon_asset_filename_for_code("(flex)"),
            Some("emo_muscle.gif")
        );
        assert_eq!(
            emoticon_asset_filename_for_code("(ec14)"),
            Some("emo_ceo.gif")
        );
        assert_eq!(
            emoticon_asset_filename_for_code("(F)"),
            Some("emo_flower.gif")
        );
        assert_eq!(emoticon_asset_filename_for_code("not_an_emo"), None);
    }
}
