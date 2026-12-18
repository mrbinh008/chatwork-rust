//! Core Chatwork Internal Web Protocol gateway methods:
//! `init_load`, `load_chat` (with `load_old_chat.php` + `first_chat_id` / `last_chat_id` pagination),
//! `load_chat_around` (`jump_message.php`), `send_chat`, `edit_chat`, `delete_chat`,
//! `toggle_reaction`, `mark_read`, `mark_unread`, `toggle_pin`, `toggle_mute`,
//! `toggle_bookmark`, and `get_bookmarks`.

pub use crate::api::models::parse_bookmarks;
use crate::api::models::{
    extract_bookmarked_message_ids, parse_files, parse_init_load, parse_message, parse_messages,
    parse_reactions, parse_response_accounts, parse_response_room_members, pick_str, Account,
    Bookmark, FileAttachment, InitLoadData, Message, Reaction, RoomMember, RoomType,
};
use crate::api::{ApiError, ChatworkClient};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use tracing::{debug, info, warn};

/// Paginated response returned by `ChatworkClient::load_chat`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct LoadChatResponse {
    pub room_id: u64,
    pub messages: Vec<Message>,
    #[serde(default)]
    pub files: Vec<FileAttachment>,
    #[serde(default)]
    pub accounts: Vec<Account>,
    #[serde(default)]
    pub members: Vec<RoomMember>,
    pub description: Option<String>,
    pub has_more_older: bool,
}

/// Response returned by `ChatworkClient::send_chat`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SendChatResponse {
    pub room_id: u64,
    pub message_id: String,
    pub message: Option<Message>,
    pub returned_messages: Vec<Message>,
}

impl ChatworkClient {
    /// Load full initial workspace snapshot (`rooms`, `contacts`, `categories`, `tasks`,
    /// `my_profile`, `unread_summary`, `ws_config`).
    ///
    /// Matches live Chatwork Web:
    /// `POST /gateway/init_load.php?myid=...&_v=1.80a&_av=5&ln=...&rid=0&with_unconnected_in_organization=1`
    /// with `pdata={"_t":"..."}`.
    pub async fn init_load(&self) -> Result<InitLoadData, ApiError> {
        let query = [
            ("rid", "0".to_string()),
            ("with_unconnected_in_organization", "1".to_string()),
        ];
        let json = match self.post_gateway("init_load.php", &query, json!({})).await {
            Ok(val) => val,
            Err(ApiError::GatewayError { .. }) => {
                debug!("init_load.php with org flag rejected; retrying minimal query");
                self.post_gateway("init_load.php", &[("rid", "0".to_string())], json!({}))
                    .await?
            }
            Err(err) => return Err(err),
        };

        let parsed = parse_init_load(&json, self.my_id(), self.base_url());
        log_init_load_schema_diagnostics(&json, &parsed);
        Ok(parsed)
    }

    /// Load messages for a room.
    ///
    /// - Initial load (`first_chat_id = None`, `last_chat_id = None`):
    ///   `POST /gateway/load_chat.php?myid=...&_v=1.80a&_av=5&ln=...&room_id={id}&last_chat_id=0&first_chat_id=0&jump_to_chat_id=0&unread_num=0&bookmark=1&file=1&desc=1`
    ///   with `pdata={"_t":"...","load_file_version":"2"}`, falling back to the `FormData`
    ///   `src/files.js` transport if the server rejects the query-param form.
    /// - Older history (`first_chat_id = Some(id)`):
    ///   `POST /gateway/load_old_chat.php?myid=...&_v=1.80a&_av=5&ln=...&room_id={id}&first_chat_id={id}`
    ///   with `pdata={"_t":"..."}`, falling back to `load_chat.php?first_chat_id={id}&first_chat_id_flg=1`.
    /// - Newer delta (`last_chat_id = Some(id)`):
    ///   `POST /gateway/load_chat.php?myid=...&room_id={id}&last_chat_id={id}&unread_num=0&bookmark=1&file=0&desc=0`.
    pub async fn load_chat(
        &self,
        room_id: u64,
        first_chat_id: Option<&str>,
        last_chat_id: Option<&str>,
        limit: usize,
    ) -> Result<LoadChatResponse, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        let limit_num = limit.clamp(1, 100);
        let rid_str = room_id.to_string();

        let oldest_cursor = first_chat_id
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "0");

        let (json, messages) = if let Some(first_id) = oldest_cursor {
            self.load_older_chat_with_fallbacks(room_id, first_id, limit_num)
                .await?
        } else if let Some(last_id) = last_chat_id.filter(|s| !s.trim().is_empty()) {
            let query = [
                ("room_id", rid_str.clone()),
                ("last_chat_id", last_id.to_string()),
                ("unread_num", "0".to_string()),
                ("bookmark", "1".to_string()),
                ("file", "0".to_string()),
                ("desc", "0".to_string()),
            ];
            let val = match self
                .post_gateway(
                    "load_chat.php",
                    &query,
                    json!({ "load_file_version": "2" }),
                )
                .await
            {
                Ok(val) => val,
                Err(ApiError::GatewayError { .. }) => {
                    self.post_gateway_formdata(
                        "load_chat.php",
                        &[],
                        json!({
                            "room_id": room_id,
                            "last_chat_id": last_id,
                            "limit_num": limit_num,
                        }),
                        true,
                    )
                    .await?
                }
                Err(err) => return Err(err),
            };
            let parsed = parse_messages(&val, room_id, self.my_id());
            (val, parsed)
        } else {
            // Canonical initial room load matching live Chatwork Web client.
            let query = [
                ("room_id", rid_str.clone()),
                ("last_chat_id", "0".to_string()),
                ("first_chat_id", "0".to_string()),
                ("jump_to_chat_id", "0".to_string()),
                ("unread_num", "0".to_string()),
                ("bookmark", "1".to_string()),
                ("file", "1".to_string()),
                ("desc", "1".to_string()),
            ];
            let val = match self
                .post_gateway(
                    "load_chat.php",
                    &query,
                    json!({ "load_file_version": "2" }),
                )
                .await
            {
                Ok(val) => val,
                Err(ApiError::GatewayError { ref message, .. }) => {
                    debug!(
                        "Canonical load_chat.php failed for room {}: {}; retrying FormData fallback",
                        room_id, message
                    );
                    self.post_gateway_formdata(
                        "load_chat.php",
                        &[],
                        json!({
                            "room_id": room_id,
                            "last_chat_id": 0,
                            "limit_num": limit_num,
                            "desc": 1,
                            "file": 1,
                            "bookmark": 1,
                            "load_file_version": "2",
                        }),
                        true,
                    )
                    .await?
                }
                Err(err) => return Err(err),
            };
            let parsed = parse_messages(&val, room_id, self.my_id());
            (val, parsed)
        };

        let resp = build_load_chat_response(&json, room_id, messages, self.my_id(), self.base_url());
        debug!(
            "load_chat room={} (older={}): messages={} files={} accounts={} members={}",
            room_id,
            oldest_cursor.is_some(),
            resp.messages.len(),
            resp.files.len(),
            resp.accounts.len(),
            resp.members.len()
        );
        Ok(resp)
    }

    /// Load a slice of messages centered around `jump_to_chat_id` so the UI can jump directly
    /// to any older message (e.g., from a `#!rid<room>-<msg>` link, `[rp]` reply, or bookmark).
    ///
    /// Uses Chatwork Web's primary endpoint `POST /gateway/jump_message.php?room_id={rid}&message_id={mid}&bookmark=1&task=1&desc=1`
    /// (`pdata: {}`), with `load_chat.php?jump_to_chat_id=...` and `get_message.php?mlink={rid}-{mid}` fallbacks.
    pub async fn load_chat_around(
        &self,
        room_id: u64,
        jump_to_chat_id: &str,
        limit: usize,
    ) -> Result<LoadChatResponse, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        let jump_id = jump_to_chat_id.trim();
        if jump_id.is_empty() || jump_id == "0" {
            return Err(ApiError::InvalidInput(
                "jump_to_chat_id must be non-empty".into(),
            ));
        }

        let limit_num = limit.clamp(1, 100);
        let rid_str = room_id.to_string();
        let jump_str = jump_id.to_string();
        let mlink_str = format!("{room_id}-{jump_id}");
        let jump_query = build_jump_message_query(room_id, jump_id);
        let mut best_non_empty: Option<LoadChatResponse> = None;
        let mut last_ok: Option<LoadChatResponse> = None;
        let mut first_err: Option<ApiError> = None;

        for attempt in 0..5u8 {
            let (label, res) = match attempt {
                0 => (
                    "jump_message.php",
                    self.post_gateway("jump_message.php", &jump_query, json!({}))
                        .await,
                ),
                1 => (
                    "load_chat.php?jump_to_chat_id&desc=1",
                    self.post_gateway(
                        "load_chat.php",
                        &[
                            ("room_id", rid_str.clone()),
                            ("last_chat_id", "0".to_string()),
                            ("first_chat_id", "0".to_string()),
                            ("jump_to_chat_id", jump_str.clone()),
                            ("unread_num", "0".to_string()),
                            ("bookmark", "1".to_string()),
                            ("file", "1".to_string()),
                            ("desc", "1".to_string()),
                        ],
                        json!({ "load_file_version": "2" }),
                    )
                    .await,
                ),
                2 => (
                    "load_chat.php?jump_to_chat_id&desc=0",
                    self.post_gateway(
                        "load_chat.php",
                        &[
                            ("room_id", rid_str.clone()),
                            ("jump_to_chat_id", jump_str.clone()),
                            ("last_chat_id", "0".to_string()),
                            ("first_chat_id", "0".to_string()),
                            ("unread_num", "0".to_string()),
                            ("bookmark", "1".to_string()),
                            ("file", "1".to_string()),
                            ("desc", "0".to_string()),
                        ],
                        json!({
                            "room_id": room_id,
                            "jump_to_chat_id": jump_id,
                            "load_file_version": "2",
                        }),
                    )
                    .await,
                ),
                3 => (
                    "formdata:load_chat.php?jump_to_chat_id",
                    self.post_gateway_formdata(
                        "load_chat.php",
                        &[],
                        json!({
                            "room_id": room_id,
                            "jump_to_chat_id": jump_id,
                            "limit_num": limit_num,
                        }),
                        true,
                    )
                    .await,
                ),
                _ => (
                    "get_message.php?mlink",
                    self.post_gateway(
                        "get_message.php",
                        &[("mlink", mlink_str.clone())],
                        json!({}),
                    )
                    .await,
                ),
            };

            match res {
                Ok(val) => {
                    let parsed = parse_jump_messages(&val, room_id, jump_id, self.my_id());
                    let resp = build_load_chat_response(
                        &val,
                        room_id,
                        parsed,
                        self.my_id(),
                        self.base_url(),
                    );
                    let contains_target = resp.messages.iter().any(|m| m.message_id == jump_id);
                    debug!(
                        "load_chat_around room={} jump={} attempt={} ({}): messages={} contains_target={}",
                        room_id,
                        jump_id,
                        attempt,
                        label,
                        resp.messages.len(),
                        contains_target
                    );
                    if contains_target {
                        return Ok(resp);
                    }
                    if !resp.messages.is_empty() && best_non_empty.is_none() {
                        best_non_empty = Some(resp);
                    } else {
                        last_ok = Some(resp);
                    }
                }
                Err(err) if is_gateway_fallback_err(&err) => {
                    info!(
                        "load_chat_around room={} jump={} attempt={} ({}) rejected: {}",
                        room_id, jump_id, attempt, label, err
                    );
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
                Err(err) => return Err(err),
            }
        }

        if let Some(resp) = best_non_empty.or(last_ok) {
            return Ok(resp);
        }
        Err(first_err.unwrap_or_else(|| ApiError::GatewayError {
            code: String::new(),
            message: format!("Failed to load messages around {jump_id} in room {room_id}"),
        }))
    }

    /// Sequentially probe Chatwork's older-history gateway variants until one yields strictly
    /// older messages (`< first_id`), continuing past empty-200 responses so a silent stub
    /// endpoint never blocks real history pagination.
    async fn load_older_chat_with_fallbacks(
        &self,
        room_id: u64,
        first_id: &str,
        limit_num: usize,
    ) -> Result<(Value, Vec<Message>), ApiError> {
        let rid_str = room_id.to_string();
        let first_str = first_id.to_string();
        let mut last_ok: Option<(Value, Vec<Message>)> = None;
        let mut first_err: Option<ApiError> = None;

        for attempt in 0..7u8 {
            let (label, res) = match attempt {
                0 => (
                    "load_old_chat.php",
                    self.post_gateway(
                        "load_old_chat.php",
                        &[
                            ("room_id", rid_str.clone()),
                            ("first_chat_id", first_str.clone()),
                        ],
                        json!({ "load_file_version": "2" }),
                    )
                    .await,
                ),
                1 => (
                    "load_old_chat.php?desc=1&file=1&bookmark=1",
                    self.post_gateway(
                        "load_old_chat.php",
                        &[
                            ("room_id", rid_str.clone()),
                            ("first_chat_id", first_str.clone()),
                            ("desc", "1".to_string()),
                            ("file", "1".to_string()),
                            ("bookmark", "1".to_string()),
                        ],
                        json!({
                            "room_id": room_id,
                            "first_chat_id": first_id,
                            "load_file_version": "2",
                        }),
                    )
                    .await,
                ),
                2 => (
                    "load_chat.php?first_chat_id",
                    self.post_gateway(
                        "load_chat.php",
                        &[
                            ("room_id", rid_str.clone()),
                            ("last_chat_id", "0".to_string()),
                            ("first_chat_id", first_str.clone()),
                            ("jump_to_chat_id", "0".to_string()),
                            ("unread_num", "0".to_string()),
                            ("bookmark", "1".to_string()),
                            ("file", "1".to_string()),
                            ("desc", "1".to_string()),
                        ],
                        json!({ "load_file_version": "2" }),
                    )
                    .await,
                ),
                3 => (
                    "load_chat.php?first_chat_id_flg=1",
                    self.post_gateway(
                        "load_chat.php",
                        &[
                            ("room_id", rid_str.clone()),
                            ("first_chat_id", first_str.clone()),
                            ("first_chat_id_flg", "1".to_string()),
                            ("last_chat_id", "0".to_string()),
                            ("unread_num", "0".to_string()),
                            ("bookmark", "1".to_string()),
                            ("file", "1".to_string()),
                            ("desc", "1".to_string()),
                        ],
                        json!({
                            "room_id": room_id,
                            "first_chat_id": first_id,
                            "first_chat_id_flg": 1,
                            "load_file_version": "2",
                        }),
                    )
                    .await,
                ),
                4 => (
                    "gateway.php?cmd=load_old_chat",
                    self.post_gateway_cmd(
                        "load_old_chat",
                        &[
                            ("room_id", rid_str.clone()),
                            ("first_chat_id", first_str.clone()),
                        ],
                        json!({
                            "room_id": room_id,
                            "first_chat_id": first_id,
                        }),
                    )
                    .await,
                ),
                5 => (
                    "formdata:load_old_chat.php",
                    self.post_gateway_formdata(
                        "load_old_chat.php",
                        &[],
                        json!({
                            "room_id": room_id,
                            "first_chat_id": first_id,
                            "limit_num": limit_num,
                        }),
                        true,
                    )
                    .await,
                ),
                _ => (
                    "formdata:load_chat.php?first_chat_id_flg=1",
                    self.post_gateway_formdata(
                        "load_chat.php",
                        &[],
                        json!({
                            "room_id": room_id,
                            "first_chat_id": first_id,
                            "first_chat_id_flg": 1,
                            "last_chat_id": 0,
                            "desc": 1,
                            "limit_num": limit_num,
                        }),
                        true,
                    )
                    .await,
                ),
            };

            match res {
                Ok(val) => {
                    let raw_msgs = parse_messages(&val, room_id, self.my_id());
                    let raw_count = raw_msgs.len();
                    let filtered = filter_strictly_older_messages(raw_msgs, first_id);
                    let filtered_count = filtered.len();
                    if filtered_count > 0 {
                        debug!(
                            "load_older_chat room={} succeeded on attempt {} ({}): raw={} filtered={} first_id={}",
                            room_id, attempt, label, raw_count, filtered_count, first_id
                        );
                        return Ok((val, filtered));
                    }
                    let result_keys: Vec<&str> = val
                        .get("result")
                        .unwrap_or(&val)
                        .as_object()
                        .map(|o| o.keys().map(String::as_str).collect())
                        .unwrap_or_default();
                    info!(
                        "load_older_chat room={} attempt={} ({}) returned 0 strictly-older messages: raw_count={} filtered_count=0 first_id={} result_keys={:?}",
                        room_id, attempt, label, raw_count, first_id, result_keys
                    );
                    last_ok = Some((val, filtered));
                }
                Err(err) if is_gateway_fallback_err(&err) => {
                    info!(
                        "load_older_chat room={} attempt={} ({}) rejected (first_id={}): {}",
                        room_id, attempt, label, first_id, err
                    );
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
                Err(err) => return Err(err),
            }
        }

        if let Some(last) = last_ok {
            return Ok(last);
        }
        Err(first_err.unwrap_or_else(|| ApiError::GatewayError {
            code: String::new(),
            message: format!("Failed to load older messages for room {room_id}"),
        }))
    }

    /// Send a new chat message to `room_id`.
    pub async fn send_chat(
        &self,
        room_id: u64,
        text: &str,
        last_chat_id: Option<&str>,
    ) -> Result<SendChatResponse, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        if text.trim().is_empty() {
            return Err(ApiError::InvalidInput("message body cannot be empty".into()));
        }

        let last_id = last_chat_id.unwrap_or("0");
        let (query, pdata) = build_send_chat_request(room_id, text, None);
        let fallback_pdata = json!({
            "room_id": room_id,
            "text": text,
            "last_chat_id": last_id,
            "read": 1,
            "edit_id": 0,
        });

        const SEND_CHAT_HEADERS: &[(&str, &str)] = &[
            ("x-cw-task-edit-multi-enabled", "true"),
            ("X-Requested-With", "XMLHttpRequest"),
        ];
        let json = match self
            .post_gateway_with_headers("send_chat.php", &query, pdata, SEND_CHAT_HEADERS)
            .await
        {
            Ok(val) => val,
            Err(ApiError::GatewayError { .. }) => {
                self.post_gateway_formdata("send_chat.php", &[], fallback_pdata, true)
                    .await?
            }
            Err(err) => return Err(err),
        };

        Ok(parse_send_chat_response(&json, room_id, self.my_id(), text))
    }

    /// Edit an existing message authored by the current user.
    pub async fn edit_chat(
        &self,
        room_id: u64,
        message_id: &str,
        text: &str,
    ) -> Result<Message, ApiError> {
        if room_id == 0 || message_id.trim().is_empty() {
            return Err(ApiError::InvalidInput(
                "room_id and message_id are required".into(),
            ));
        }
        if text.trim().is_empty() {
            return Err(ApiError::InvalidInput("edited text cannot be empty".into()));
        }

        let (query, pdata) = build_send_chat_request(room_id, text, Some(message_id));
        let fallback_pdata = json!({
            "room_id": room_id,
            "text": text,
            "edit_id": message_id,
            "last_chat_id": message_id,
            "read": 1,
        });

        let json = match self.post_gateway("send_chat.php", &query, pdata).await {
            Ok(val) => val,
            Err(ApiError::GatewayError { .. }) => {
                self.post_gateway_formdata("send_chat.php", &[], fallback_pdata, true)
                    .await?
            }
            Err(err) => return Err(err),
        };

        let returned = parse_messages(&json, room_id, self.my_id());
        if let Some(found) = returned.into_iter().find(|m| m.message_id == message_id) {
            return Ok(found);
        }

        let result = json.get("result").unwrap_or(&json);
        if let Some(msg) = parse_message(result, room_id, Some(message_id), self.my_id()) {
            return Ok(msg);
        }

        let now = current_unix_secs();
        Ok(Message {
            message_id: message_id.to_string(),
            room_id,
            account_id: self.my_id(),
            body: text.to_string(),
            send_time: now,
            update_time: now,
            reactions: Vec::new(),
            is_deleted: false,
            is_bookmarked: false,
        })
    }

    /// Delete a chat message from `room_id`.
    pub async fn delete_chat(&self, room_id: u64, message_id: &str) -> Result<(), ApiError> {
        if room_id == 0 || message_id.trim().is_empty() {
            return Err(ApiError::InvalidInput(
                "room_id and message_id are required".into(),
            ));
        }
        let query = [
            ("room_id", room_id.to_string()),
            ("chat_id", message_id.to_string()),
        ];
        let pdata = json!({
            "room_id": room_id,
            "chat_id": message_id,
            "message_id": message_id,
        });
        match self.post_gateway("delete_chat.php", &query, pdata.clone()).await {
            Ok(_) => Ok(()),
            Err(ApiError::GatewayError { .. }) => {
                self.post_gateway_formdata("delete_chat.php", &[], pdata, true)
                    .await?;
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    /// Add or remove a reaction (`yes`, `roger`, `bow`, `cracker`, `heart`, `dance`, etc.).
    ///
    /// Probes Chatwork's internal gateway & web REST reaction endpoints sequentially so
    /// 404/405/400/422, `GatewayError`, or `Parse` errors transparently fall through to the
    /// live working endpoint for the user's Chatwork deployment.
    pub async fn toggle_reaction(
        &self,
        room_id: u64,
        message_id: &str,
        reaction_type: &str,
        add: bool,
    ) -> Result<Vec<Reaction>, ApiError> {
        let mid = message_id.trim();
        let rtype = reaction_type.trim();
        if room_id == 0 || mid.is_empty() || rtype.is_empty() {
            return Err(ApiError::InvalidInput(
                "room_id, message_id, and reaction_type are required".into(),
            ));
        }

        let probes = build_reaction_probes(room_id, mid, rtype, add);
        run_reaction_probe_ladder(&probes, room_id, mid, self.my_id(), |probe| async move {
            self.execute_reaction_probe(probe).await
        })
        .await
    }

    async fn execute_reaction_probe(&self, probe: &ReactionProbe) -> Result<Value, ApiError> {
        const EXTRA_HEADERS: &[(&str, &str)] = &[("x-cw-task-edit-multi-enabled", "true")];
        match &probe.transport {
            ReactionTransport::PostGateway {
                endpoint,
                query,
                pdata,
            } => {
                self.post_gateway_with_headers(endpoint, query, pdata.clone(), EXTRA_HEADERS)
                    .await
            }
            ReactionTransport::PostGatewayCmd { cmd, query, pdata } => {
                self.post_gateway_cmd(cmd, query, pdata.clone()).await
            }
            ReactionTransport::FormData { endpoint, pdata } => {
                self.post_gateway_formdata(endpoint, &[], pdata.clone(), true)
                    .await
            }
        }
    }

    /// Mark messages up to `last_chat_id` as read in `room_id`.
    ///
    /// Uses a 4-probe ladder:
    /// 0. `POST /gateway/read.php?room_id={rid}&last_chat_id={last_id}` (`pdata: {"room_id", "last_chat_id"}`)
    /// 1. `POST /gateway/read.php?room_id={rid}&mid={my_id}&last_chat_id={last_id}&unread=0` (`pdata: {}`)
    /// 2. `POST /gateway/read.php?room_id={rid}&mid={my_id}&unread=0` (`pdata: {}`)
    /// 3. `POST /gateway/read.php` FormData (`room_id`, `last_chat_id`, `chat_id`)
    pub async fn mark_read(&self, room_id: u64, last_chat_id: &str) -> Result<(), ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        let probes = build_mark_read_probes(room_id, self.my_id(), last_chat_id);
        let op = format!("mark_read room={room_id} last_chat_id={}", last_chat_id.trim());
        run_gateway_probe_ladder(&op, &probes, |probe| async move {
            self.execute_reaction_probe(probe).await
        })
        .await?;
        Ok(())
    }

    /// Mark a room as unread starting from `message_id`.
    ///
    /// Uses a 3-probe ladder:
    /// 0. `POST /gateway/read.php?room_id={rid}&mid={my_id}&last_chat_id={msg_id}&unread=1` (`pdata: {}`)
    /// 1. `POST /gateway/read.php?room_id={rid}&last_chat_id={msg_id}&unread=1` (`pdata: {}`)
    /// 2. `POST /gateway/unread.php?room_id={rid}&chat_id={msg_id}` (`pdata: {"room_id", "chat_id", "message_id"}`)
    pub async fn mark_unread(&self, room_id: u64, message_id: &str) -> Result<(), ApiError> {
        let mid = message_id.trim();
        if room_id == 0 || mid.is_empty() {
            return Err(ApiError::InvalidInput(
                "room_id and message_id are required".into(),
            ));
        }
        let probes = build_mark_unread_probes(room_id, self.my_id(), mid);
        let op = format!("mark_unread room={room_id} msg={mid}");
        run_gateway_probe_ladder(&op, &probes, |probe| async move {
            self.execute_reaction_probe(probe).await
        })
        .await?;
        Ok(())
    }

    /// Pin or unpin (sticky) a room in the sidebar.
    ///
    /// Uses Chatwork Web's exact primary endpoint `POST /gateway/stick_room.php` with
    /// query `room_id={room_id}&stick={1|0}` and `pdata={"_t":"..."}`, followed by clean
    /// fallbacks (`FormData stick_room.php`, `gateway.php?cmd=stick_room`, `sticky.php`,
    /// `FormData sticky.php`) and a concise deduplicated error summary if all fail.
    pub async fn toggle_pin(&self, room_id: u64, sticky: bool) -> Result<bool, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        let probes = build_pin_probes(room_id, sticky);
        let op = format!("toggle_pin room={room_id} sticky={sticky}");
        run_gateway_probe_ladder(&op, &probes, |probe| async move {
            self.execute_reaction_probe(probe).await
        })
        .await?;
        Ok(sticky)
    }

    /// Mute or unmute notifications for a room.
    ///
    /// Uses Chatwork Web's exact endpoint `POST /gateway/update_mute_setting.php?rid={room_id}`
    /// with `pdata={"mute": 1|0, "_t": "..."}`, plus a `FormData` fallback.
    pub async fn toggle_mute(&self, room_id: u64, muted: bool) -> Result<bool, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        let probes = build_mute_probes(room_id, muted);
        let op = format!("toggle_mute room={room_id} muted={muted}");
        run_gateway_probe_ladder(&op, &probes, |probe| async move {
            self.execute_reaction_probe(probe).await
        })
        .await?;
        Ok(muted)
    }

    /// Add or remove a message bookmark.
    ///
    /// Matches live Chatwork Web:
    /// - Add Probe #0: `POST /gateway/add_bookmark.php` (no extra query) with `pdata: {"room_id", "message_id"}`
    /// - Remove Probe #0: `POST /gateway/delete_bookmark.php` (no extra query) with `pdata: {"room_id", "message_id"}`
    /// followed by concise fallbacks (`FormData`, query-string variant, `set_bookmark.php`/`unset_bookmark.php`).
    pub async fn toggle_bookmark(
        &self,
        room_id: u64,
        message_id: &str,
        add: bool,
    ) -> Result<bool, ApiError> {
        let mid = message_id.trim();
        if room_id == 0 || mid.is_empty() {
            return Err(ApiError::InvalidInput(
                "room_id and message_id are required".into(),
            ));
        }
        let probes = build_bookmark_probes(room_id, mid, add);
        let op = format!("toggle_bookmark room={room_id} msg={mid} add={add}");
        run_gateway_probe_ladder(&op, &probes, |probe| async move {
            self.execute_reaction_probe(probe).await
        })
        .await?;
        Ok(add)
    }

    /// Fetch the user's bookmarked messages across all rooms.
    ///
    /// Uses Chatwork Web's primary endpoint `POST /gateway/load_my_bookmark_messages.php`
    /// (no extra query, `pdata: {}`) as Probe #0, with fallbacks (`FormData`,
    /// `load_bookmark.php`, `get_bookmark.php`, and `load_chat.php?room_id=0&bookmark=1`).
    pub async fn get_bookmarks(&self) -> Result<Vec<Bookmark>, ApiError> {
        let mut last_err: Option<ApiError> = None;
        let mut attempt_errors: Vec<String> = Vec::new();
        let mut saw_empty_success = false;

        let load_bm_query = [
            ("last_id", "0".to_string()),
            ("limit", "100".to_string()),
        ];
        let load_bm_pdata = json!({ "last_id": 0, "limit": 100 });
        let get_bm_query = [("last_id", "0".to_string())];
        let load_chat_bm_query = [
            ("room_id", "0".to_string()),
            ("last_chat_id", "0".to_string()),
            ("first_chat_id", "0".to_string()),
            ("jump_to_chat_id", "0".to_string()),
            ("unread_num", "0".to_string()),
            ("bookmark", "1".to_string()),
            ("file", "0".to_string()),
            ("desc", "0".to_string()),
        ];

        for attempt in 0..5u8 {
            let (label, res) = match attempt {
                0 => (
                    "load_my_bookmark_messages.php",
                    self.post_gateway("load_my_bookmark_messages.php", &[], json!({}))
                        .await,
                ),
                1 => (
                    "formdata:load_my_bookmark_messages.php",
                    self.post_gateway_formdata("load_my_bookmark_messages.php", &[], json!({}), true)
                        .await,
                ),
                2 => (
                    "load_bookmark.php",
                    self.post_gateway("load_bookmark.php", &load_bm_query, load_bm_pdata.clone())
                        .await,
                ),
                3 => (
                    "get_bookmark.php",
                    self.post_gateway("get_bookmark.php", &get_bm_query, json!({}))
                        .await,
                ),
                _ => (
                    "load_chat.php?room_id=0&bookmark=1",
                    self.post_gateway(
                        "load_chat.php",
                        &load_chat_bm_query,
                        json!({ "load_file_version": "2" }),
                    )
                    .await,
                ),
            };

            match res {
                Ok(val) => {
                    let parsed = parse_bookmarks(&val);
                    let result = val.get("result").unwrap_or(&val);
                    let result_keys: Vec<&str> = result
                        .as_object()
                        .map(|o| o.keys().map(String::as_str).collect())
                        .unwrap_or_default();
                    let has_container = response_has_bookmark_container(&val);
                    info!(
                        "get_bookmarks via '{}': parsed={} has_container={} result_keys={:?}",
                        label,
                        parsed.len(),
                        has_container,
                        result_keys
                    );
                    if !parsed.is_empty() || has_container {
                        return Ok(parsed);
                    }
                    saw_empty_success = true;
                }
                Err(err) if is_gateway_fallback_err(&err) => {
                    attempt_errors.push(format!("{label}: {err}"));
                    if last_err.is_none() {
                        last_err = Some(err);
                    }
                }
                Err(err) => return Err(err),
            }
        }

        if saw_empty_success {
            return Ok(Vec::new());
        }
        warn!(
            "All Chatwork bookmark endpoints failed: {}",
            attempt_errors.join(" | ")
        );
        Err(last_err.unwrap_or_else(|| ApiError::GatewayError {
            code: String::new(),
            message: "Failed to load bookmarks from Chatwork gateway".into(),
        }))
    }
}

fn is_gateway_fallback_err(err: &ApiError) -> bool {
    matches!(
        err,
        ApiError::GatewayError { .. }
            | ApiError::HttpStatus {
                status: 400 | 404 | 405 | 422 | 500,
                ..
            }
    )
}

fn is_reaction_fallback_err(err: &ApiError) -> bool {
    matches!(
        err,
        ApiError::GatewayError { .. }
            | ApiError::HttpStatus {
                status: 400 | 401 | 404 | 405 | 422 | 500,
                ..
            }
            | ApiError::Parse(_)
    )
}

#[derive(Debug, Clone)]
enum ReactionTransport {
    PostGateway {
        endpoint: &'static str,
        query: Vec<(&'static str, String)>,
        pdata: Value,
    },
    PostGatewayCmd {
        cmd: &'static str,
        query: Vec<(&'static str, String)>,
        pdata: Value,
    },
    FormData {
        endpoint: &'static str,
        pdata: Value,
    },
}

#[derive(Debug, Clone)]
struct ReactionProbe {
    label: String,
    transport: ReactionTransport,
}

/// Build the ordered Chatwork Web reaction probe list:
/// - `add == true`: PRIMARY Probe #0 is exact 1:1 live Chatwork Web
///   `POST /gateway/set_reaction.php?room_id={rid}&message_id={mid}` with
///   `pdata: {"reaction_type": [reaction_type], "_t": token}`.
/// - `add == false`: PRIMARY Probe #0 is exact 1:1 live Chatwork Web
///   `POST /gateway/unset_reaction.php?room_id={rid}&message_id={mid}` with
///   `pdata: {"_t": token}`.
fn build_reaction_probes(
    room_id: u64,
    message_id: &str,
    reaction_type: &str,
    add: bool,
) -> Vec<ReactionProbe> {
    let rid = room_id.to_string();
    let mid = message_id.to_string();
    let rt = reaction_type.to_string();

    let canonical_query = vec![("room_id", rid.clone()), ("message_id", mid.clone())];
    let legacy_query = vec![
        ("room_id", rid.clone()),
        ("chat_id", mid.clone()),
        ("message_id", mid.clone()),
        ("reaction_type", rt),
    ];

    if add {
        let canonical_pdata = json!({ "reaction_type": [reaction_type] });
        let formdata_pdata = json!({
            "room_id": room_id,
            "message_id": message_id,
            "reaction_type": [reaction_type],
        });
        let scalar_pdata = json!({
            "room_id": room_id,
            "chat_id": message_id,
            "message_id": message_id,
            "reaction_type": reaction_type,
        });
        vec![
            ReactionProbe {
                label: "set_reaction.php".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "set_reaction.php",
                    query: canonical_query.clone(),
                    pdata: canonical_pdata.clone(),
                },
            },
            ReactionProbe {
                label: "FormData set_reaction.php".into(),
                transport: ReactionTransport::FormData {
                    endpoint: "set_reaction.php",
                    pdata: formdata_pdata,
                },
            },
            ReactionProbe {
                label: "gateway.php?cmd=set_reaction".into(),
                transport: ReactionTransport::PostGatewayCmd {
                    cmd: "set_reaction",
                    query: canonical_query.clone(),
                    pdata: canonical_pdata,
                },
            },
            ReactionProbe {
                label: "set_reaction.php(scalar)".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "set_reaction.php",
                    query: canonical_query,
                    pdata: json!({ "reaction_type": reaction_type }),
                },
            },
            ReactionProbe {
                label: "add_chat_reaction.php".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "add_chat_reaction.php",
                    query: legacy_query.clone(),
                    pdata: scalar_pdata.clone(),
                },
            },
            ReactionProbe {
                label: "add_reaction.php".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "add_reaction.php",
                    query: legacy_query,
                    pdata: scalar_pdata,
                },
            },
        ]
    } else {
        let canonical_pdata = json!({});
        let formdata_pdata = json!({
            "room_id": room_id,
            "message_id": message_id,
        });
        let legacy_pdata = json!({
            "room_id": room_id,
            "chat_id": message_id,
            "message_id": message_id,
            "reaction_type": reaction_type,
        });
        vec![
            ReactionProbe {
                label: "unset_reaction.php".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "unset_reaction.php",
                    query: canonical_query.clone(),
                    pdata: canonical_pdata.clone(),
                },
            },
            ReactionProbe {
                label: "FormData unset_reaction.php".into(),
                transport: ReactionTransport::FormData {
                    endpoint: "unset_reaction.php",
                    pdata: formdata_pdata,
                },
            },
            ReactionProbe {
                label: "gateway.php?cmd=unset_reaction".into(),
                transport: ReactionTransport::PostGatewayCmd {
                    cmd: "unset_reaction",
                    query: canonical_query.clone(),
                    pdata: canonical_pdata,
                },
            },
            ReactionProbe {
                label: "unset_reaction.php(array)".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "unset_reaction.php",
                    query: canonical_query,
                    pdata: json!({ "reaction_type": [reaction_type] }),
                },
            },
            ReactionProbe {
                label: "delete_chat_reaction.php".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "delete_chat_reaction.php",
                    query: legacy_query.clone(),
                    pdata: legacy_pdata.clone(),
                },
            },
            ReactionProbe {
                label: "delete_reaction.php".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "delete_reaction.php",
                    query: legacy_query,
                    pdata: legacy_pdata,
                },
            },
        ]
    }
}

fn parse_jump_messages(raw: &Value, room_id: u64, jump_id: &str, my_id: u64) -> Vec<Message> {
    let msgs = parse_messages(raw, room_id, my_id);
    if !msgs.is_empty() {
        return msgs;
    }
    let result = raw.get("result").unwrap_or(raw);
    for candidate in [
        result.get("message"),
        result.get("chat"),
        result.get("chat_data"),
        Some(result),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(msg) = parse_message(candidate, room_id, Some(jump_id), my_id) {
            if !msg.body.is_empty() || msg.account_id > 0 || msg.send_time > 0 {
                return vec![msg];
            }
        }
    }
    Vec::new()
}

fn summarize_reaction_error(err: &ApiError) -> String {
    match err {
        ApiError::GatewayError { code, message } => {
            if code.is_empty() {
                message.trim().to_string()
            } else {
                format!("{code}: {}", message.trim())
            }
        }
        ApiError::HttpStatus { status, body } => {
            let trimmed = body.trim();
            if trimmed.is_empty() {
                format!("HTTP {status}")
            } else {
                let snippet: String = trimmed.chars().take(80).collect();
                format!("HTTP {status} ({snippet})")
            }
        }
        ApiError::Parse(msg) => msg.trim().chars().take(100).collect(),
        other => other.to_string(),
    }
}

fn build_pin_probes(room_id: u64, sticky: bool) -> Vec<ReactionProbe> {
    let rid = room_id.to_string();
    let val_num = if sticky { 1 } else { 0 };
    let val_str = val_num.to_string();

    // Exact 1:1 live Chatwork Web contract:
    // POST /gateway/stick_room.php?myid=...&_v=1.80a&_av=5&ln=...&room_id={room_id}&stick={1|0}
    // pdata={"_t":"<token>"} (`post_gateway` injects `_t` into `json!({})`).
    let canonical_query = vec![("room_id", rid.clone()), ("stick", val_str.clone())];
    let formdata_pdata = json!({
        "room_id": room_id,
        "stick": val_num,
    });
    let legacy_query = vec![
        ("room_id", rid),
        ("stick", val_str.clone()),
        ("sticky", val_str.clone()),
        ("val", val_str),
    ];
    let legacy_pdata = json!({
        "room_id": room_id,
        "stick": val_num,
        "sticky": val_num,
        "val": val_num,
    });

    vec![
        ReactionProbe {
            label: "stick_room.php".into(),
            transport: ReactionTransport::PostGateway {
                endpoint: "stick_room.php",
                query: canonical_query.clone(),
                pdata: json!({}),
            },
        },
        ReactionProbe {
            label: "FormData stick_room.php".into(),
            transport: ReactionTransport::FormData {
                endpoint: "stick_room.php",
                pdata: formdata_pdata,
            },
        },
        ReactionProbe {
            label: "gateway.php?cmd=stick_room".into(),
            transport: ReactionTransport::PostGatewayCmd {
                cmd: "stick_room",
                query: canonical_query,
                pdata: json!({}),
            },
        },
        ReactionProbe {
            label: "sticky.php".into(),
            transport: ReactionTransport::PostGateway {
                endpoint: "sticky.php",
                query: legacy_query,
                pdata: legacy_pdata.clone(),
            },
        },
        ReactionProbe {
            label: "FormData sticky.php".into(),
            transport: ReactionTransport::FormData {
                endpoint: "sticky.php",
                pdata: legacy_pdata,
            },
        },
    ]
}

fn build_mute_probes(room_id: u64, muted: bool) -> Vec<ReactionProbe> {
    let rid = room_id.to_string();
    let mute_num = if muted { 1 } else { 0 };
    vec![
        ReactionProbe {
            label: "update_mute_setting.php".into(),
            transport: ReactionTransport::PostGateway {
                endpoint: "update_mute_setting.php",
                query: vec![("rid", rid)],
                pdata: json!({ "mute": mute_num }),
            },
        },
        ReactionProbe {
            label: "FormData update_mute_setting.php".into(),
            transport: ReactionTransport::FormData {
                endpoint: "update_mute_setting.php",
                pdata: json!({
                    "rid": room_id,
                    "room_id": room_id,
                    "mute": mute_num,
                }),
            },
        },
    ]
}

fn build_jump_message_query(room_id: u64, jump_id: &str) -> Vec<(&'static str, String)> {
    vec![
        ("room_id", room_id.to_string()),
        ("message_id", jump_id.to_string()),
        ("bookmark", "1".to_string()),
        ("task", "1".to_string()),
        ("desc", "1".to_string()),
    ]
}

fn parse_send_chat_response(
    json: &Value,
    room_id: u64,
    my_id: u64,
    text: &str,
) -> SendChatResponse {
    let result = json.get("result").unwrap_or(json);
    let returned_messages = parse_messages(json, room_id, my_id);

    let explicit_id = result
        .as_object()
        .map(|o| {
            pick_str(
                o,
                &["new_message_id", "message_id", "chat_id", "id", "mid"],
            )
        })
        .filter(|s| !s.is_empty());

    let message = returned_messages
        .iter()
        .rev()
        .find(|m| {
            explicit_id
                .as_deref()
                .map(|id| m.message_id == id)
                .unwrap_or(m.account_id == my_id)
        })
        .cloned()
        .or_else(|| {
            Some(Message {
                message_id: explicit_id.clone().unwrap_or_default(),
                room_id,
                account_id: my_id,
                body: text.to_string(),
                send_time: current_unix_secs(),
                update_time: 0,
                reactions: Vec::new(),
                is_deleted: false,
                is_bookmarked: false,
            })
        });

    let message_id = explicit_id
        .or_else(|| message.as_ref().map(|m| m.message_id.clone()))
        .unwrap_or_default();

    SendChatResponse {
        room_id,
        message_id,
        message,
        returned_messages,
    }
}

fn build_send_chat_request(
    room_id: u64,
    text: &str,
    edit_id: Option<&str>,
) -> (Vec<(&'static str, String)>, Value) {
    let mut query = vec![("room_id", room_id.to_string())];
    if let Some(mid) = edit_id.map(str::trim).filter(|s| !s.is_empty()) {
        query.push(("edit_id", mid.to_string()));
    }
    query.push(("read", "1".to_string()));
    (query, json!({ "text": text }))
}

fn build_mark_read_probes(room_id: u64, my_id: u64, last_chat_id: &str) -> Vec<ReactionProbe> {
    let rid = room_id.to_string();
    let my_id_str = my_id.to_string();
    let last_id = last_chat_id.trim().to_string();

    vec![
        // Probe #0: live-proven `FormData read.php` runs FIRST so background room switches
        // succeed on attempt 0 without noisy intermediate gateway retries.
        ReactionProbe {
            label: "FormData read.php".into(),
            transport: ReactionTransport::FormData {
                endpoint: "read.php",
                pdata: json!({
                    "room_id": room_id,
                    "last_chat_id": last_id.clone(),
                    "chat_id": last_id.clone(),
                }),
            },
        },
        ReactionProbe {
            label: "read.php?room_id&last_chat_id".into(),
            transport: ReactionTransport::PostGateway {
                endpoint: "read.php",
                query: vec![("room_id", rid.clone()), ("last_chat_id", last_id.clone())],
                pdata: json!({
                    "room_id": room_id,
                    "last_chat_id": last_id.clone(),
                }),
            },
        },
        ReactionProbe {
            label: "read.php?room_id&mid&last_chat_id&unread=0".into(),
            transport: ReactionTransport::PostGateway {
                endpoint: "read.php",
                query: vec![
                    ("room_id", rid.clone()),
                    ("mid", my_id_str.clone()),
                    ("last_chat_id", last_id),
                    ("unread", "0".to_string()),
                ],
                pdata: json!({}),
            },
        },
        ReactionProbe {
            label: "read.php?room_id&mid&unread=0".into(),
            transport: ReactionTransport::PostGateway {
                endpoint: "read.php",
                query: vec![
                    ("room_id", rid),
                    ("mid", my_id_str),
                    ("unread", "0".to_string()),
                ],
                pdata: json!({}),
            },
        },
    ]
}

fn build_mark_unread_probes(room_id: u64, my_id: u64, message_id: &str) -> Vec<ReactionProbe> {
    let rid = room_id.to_string();
    let my_id_str = my_id.to_string();
    let mid = message_id.trim().to_string();

    vec![
        ReactionProbe {
            label: "read.php?room_id&mid&last_chat_id&unread=1".into(),
            transport: ReactionTransport::PostGateway {
                endpoint: "read.php",
                query: vec![
                    ("room_id", rid.clone()),
                    ("mid", my_id_str),
                    ("last_chat_id", mid.clone()),
                    ("unread", "1".to_string()),
                ],
                pdata: json!({}),
            },
        },
        ReactionProbe {
            label: "read.php?room_id&last_chat_id&unread=1".into(),
            transport: ReactionTransport::PostGateway {
                endpoint: "read.php",
                query: vec![
                    ("room_id", rid.clone()),
                    ("last_chat_id", mid.clone()),
                    ("unread", "1".to_string()),
                ],
                pdata: json!({}),
            },
        },
        ReactionProbe {
            label: "unread.php?room_id&chat_id".into(),
            transport: ReactionTransport::PostGateway {
                endpoint: "unread.php",
                query: vec![("room_id", rid), ("chat_id", mid.clone())],
                pdata: json!({
                    "room_id": room_id,
                    "chat_id": mid,
                    "message_id": message_id.trim(),
                }),
            },
        },
    ]
}

fn build_bookmark_probes(room_id: u64, message_id: &str, add: bool) -> Vec<ReactionProbe> {
    let rid = room_id.to_string();
    let mid = message_id.to_string();
    let mlink = format!("{room_id}-{message_id}");

    // Exact 1:1 live Chatwork Web contract:
    // POST /gateway/add_bookmark.php    (no extra query), pdata={"room_id": rid, "message_id": mid, "_t": ...}
    // POST /gateway/delete_bookmark.php (no extra query), pdata={"room_id": rid, "message_id": mid, "_t": ...}
    let canonical_pdata = json!({
        "room_id": room_id,
        "message_id": message_id,
    });
    let legacy_query = vec![
        ("room_id", rid),
        ("message_id", mid.clone()),
        ("chat_id", mid),
        ("mlink", mlink.clone()),
    ];
    let legacy_pdata = json!({
        "room_id": room_id,
        "message_id": message_id,
        "chat_id": message_id,
        "mlink": mlink,
    });

    if add {
        vec![
            ReactionProbe {
                label: "add_bookmark.php".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "add_bookmark.php",
                    query: Vec::new(),
                    pdata: canonical_pdata.clone(),
                },
            },
            ReactionProbe {
                label: "FormData add_bookmark.php".into(),
                transport: ReactionTransport::FormData {
                    endpoint: "add_bookmark.php",
                    pdata: canonical_pdata,
                },
            },
            ReactionProbe {
                label: "add_bookmark.php(query)".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "add_bookmark.php",
                    query: legacy_query.clone(),
                    pdata: legacy_pdata.clone(),
                },
            },
            ReactionProbe {
                label: "set_bookmark.php".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "set_bookmark.php",
                    query: legacy_query,
                    pdata: legacy_pdata,
                },
            },
        ]
    } else {
        vec![
            ReactionProbe {
                label: "delete_bookmark.php".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "delete_bookmark.php",
                    query: Vec::new(),
                    pdata: canonical_pdata.clone(),
                },
            },
            ReactionProbe {
                label: "FormData delete_bookmark.php".into(),
                transport: ReactionTransport::FormData {
                    endpoint: "delete_bookmark.php",
                    pdata: canonical_pdata,
                },
            },
            ReactionProbe {
                label: "delete_bookmark.php(query)".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "delete_bookmark.php",
                    query: legacy_query.clone(),
                    pdata: legacy_pdata.clone(),
                },
            },
            ReactionProbe {
                label: "unset_bookmark.php".into(),
                transport: ReactionTransport::PostGateway {
                    endpoint: "unset_bookmark.php",
                    query: legacy_query,
                    pdata: legacy_pdata,
                },
            },
        ]
    }
}

async fn run_gateway_probe_ladder<'a, F, Fut>(
    op_name: &str,
    probes: &'a [ReactionProbe],
    mut exec: F,
) -> Result<Value, ApiError>
where
    F: FnMut(&'a ReactionProbe) -> Fut,
    Fut: std::future::Future<Output = Result<Value, ApiError>>,
{
    let mut first_code = String::new();
    let mut attempts_summary: Vec<String> = Vec::new();
    let mut unique_reasons: Vec<String> = Vec::new();
    let mut seen_reasons = std::collections::HashSet::new();

    for (idx, probe) in probes.iter().enumerate() {
        match exec(probe).await {
            Ok(val) => {
                debug!(
                    "{} succeeded on attempt {} ({})",
                    op_name, idx, probe.label
                );
                return Ok(val);
            }
            Err(err) if is_reaction_fallback_err(&err) => {
                debug!(
                    "{} attempt {} ({}) failed (trying fallback): {}",
                    op_name, idx, probe.label, err
                );
                if first_code.is_empty() {
                    if let ApiError::GatewayError { code, .. } = &err {
                        first_code = code.clone();
                    }
                }
                let reason = summarize_reaction_error(&err);
                attempts_summary.push(format!("{}: {}", probe.label, reason));
                if seen_reasons.insert(reason.clone()) && unique_reasons.len() < 3 {
                    unique_reasons.push(format!("{}: {}", probe.label, reason));
                }
            }
            Err(err) => return Err(err),
        }
    }

    warn!(
        "All {} endpoints failed for {}: {}",
        probes.len(),
        op_name,
        attempts_summary.join(" | ")
    );
    let fallback_count = probes.len().saturating_sub(1);
    let message = if unique_reasons.is_empty() {
        format!("{op_name} failed ({} endpoints tried)", probes.len())
    } else {
        format!(
            "{} (+{} fallback endpoints failed)",
            unique_reasons.join(" | "),
            fallback_count
        )
    };
    Err(ApiError::GatewayError {
        code: first_code,
        message,
    })
}

async fn run_reaction_probe_ladder<'a, F, Fut>(
    probes: &'a [ReactionProbe],
    room_id: u64,
    message_id: &str,
    my_id: u64,
    exec: F,
) -> Result<Vec<Reaction>, ApiError>
where
    F: FnMut(&'a ReactionProbe) -> Fut,
    Fut: std::future::Future<Output = Result<Value, ApiError>>,
{
    let op = format!("toggle_reaction room={room_id} msg={message_id}");
    let val = run_gateway_probe_ladder(&op, probes, exec).await?;
    parse_reaction_response(&val, room_id, message_id, my_id)
}

fn parse_reaction_response(
    json: &Value,
    room_id: u64,
    message_id: &str,
    my_id: u64,
) -> Result<Vec<Reaction>, ApiError> {
    if let Some(err_code) = json
        .get("result")
        .and_then(Value::as_object)
        .map(|o| pick_str(o, &["error", "error_code"]))
        .filter(|s| !s.is_empty())
    {
        return Err(ApiError::GatewayError {
            code: err_code.clone(),
            message: format!("Chatwork rejected reaction ({err_code})"),
        });
    }

    let result = json.get("result").unwrap_or(json);
    if result.is_array() {
        return Ok(parse_reactions(result, my_id));
    }
    if let Some(v) = result.get("reactions").or_else(|| result.get("r")) {
        return Ok(parse_reactions(v, my_id));
    }
    let msgs = parse_messages(json, room_id, my_id);
    if !msgs.is_empty() {
        if let Some(found) = msgs.iter().find(|m| m.message_id == message_id) {
            return Ok(found.reactions.clone());
        }
        return Ok(msgs[0].reactions.clone());
    }
    if let Some(v) = json.get("reactions").or_else(|| json.get("r")) {
        return Ok(parse_reactions(v, my_id));
    }
    Ok(Vec::new())
}

fn compute_has_more_older(messages: &[Message]) -> bool {
    !messages.is_empty()
}

fn build_load_chat_response(
    json: &Value,
    room_id: u64,
    mut messages: Vec<Message>,
    _my_id: u64,
    base_url: &str,
) -> LoadChatResponse {
    let bookmarked_ids = extract_bookmarked_message_ids(json, room_id);
    if !bookmarked_ids.is_empty() {
        for msg in &mut messages {
            if bookmarked_ids.contains(&msg.message_id) {
                msg.is_bookmarked = true;
            }
        }
    }
    let accounts = parse_response_accounts(json, Some(room_id), base_url);
    let account_map: HashMap<u64, Account> = accounts
        .iter()
        .cloned()
        .map(|a| (a.account_id, a))
        .collect();
    let members = parse_response_room_members(json, room_id, &account_map, base_url);
    let files = parse_files(json, room_id, base_url, Some(&account_map));
    let result = json.get("result").unwrap_or(json);
    let description = result
        .as_object()
        .map(|o| pick_str(o, &["description", "d", "desc"]))
        .filter(|s| !s.is_empty());

    // Chatwork often returns 30–40 messages even when `limit_num = 50` and more history exists;
    // keep `has_more_older = true` whenever any messages were returned so scrolling up always works.
    let has_more_older = compute_has_more_older(&messages);

    LoadChatResponse {
        room_id,
        messages,
        files,
        accounts,
        members,
        description,
        has_more_older,
    }
}

fn filter_strictly_older_messages(messages: Vec<Message>, first_chat_id: &str) -> Vec<Message> {
    let clean = first_chat_id.trim();
    if clean.is_empty() {
        return messages;
    }
    let cursor_num = clean.parse::<u64>().ok().filter(|&n| n > 0);
    messages
        .into_iter()
        .filter(|m| {
            if m.message_id.trim() == clean {
                return false;
            }
            match (cursor_num, m.numeric_id()) {
                (Some(cursor), mid) if mid > 0 => mid < cursor,
                _ => true,
            }
        })
        .collect()
}

fn response_has_bookmark_container(raw: &Value) -> bool {
    let result = raw.get("result").unwrap_or(raw);
    if result.is_array() {
        return true;
    }
    let Some(obj) = result.as_object() else {
        return false;
    };
    [
        "bookmark_message_list",
        "bookmark_list",
        "bookmark_dat",
        "bookmarks",
        "my_bookmark_dat",
        "my_bookmarks",
        "bookmark_chat_list",
        "chat_list",
    ]
    .iter()
    .any(|k| obj.contains_key(*k))
}

fn log_init_load_schema_diagnostics(raw: &Value, parsed: &InitLoadData) {
    let result = raw.get("result").unwrap_or(raw);
    let Some(obj) = result.as_object() else {
        return;
    };
    let top_keys: Vec<&str> = obj.keys().map(String::as_str).collect();
    let sample_room_keys: Vec<&str> = obj
        .get("room_dat")
        .or_else(|| obj.get("rooms"))
        .and_then(Value::as_object)
        .and_then(|m| m.values().next())
        .and_then(Value::as_object)
        .map(|r| r.keys().map(String::as_str).collect())
        .unwrap_or_default();
    let sample_contact_keys: Vec<&str> = obj
        .get("contact_dat")
        .or_else(|| obj.get("contacts"))
        .and_then(Value::as_object)
        .and_then(|m| m.values().next())
        .and_then(Value::as_object)
        .map(|c| c.keys().map(String::as_str).collect())
        .unwrap_or_default();

    // Collect every category/filter container key & sample category object keys.
    let mut category_containers: Vec<String> = Vec::new();
    let mut sample_category_keys: Vec<&str> = Vec::new();
    for (k, v) in obj {
        let lower = k.to_ascii_lowercase();
        if lower.contains("cat") || lower.contains("filter") {
            category_containers.push(k.clone());
            if sample_category_keys.is_empty() {
                sample_category_keys = extract_sample_entry_keys(v);
            }
        }
    }
    for sub_name in ["my_dat", "setting_dat"] {
        if let Some(sub) = obj.get(sub_name).and_then(Value::as_object) {
            for (k, v) in sub {
                let lower = k.to_ascii_lowercase();
                if lower.contains("cat") || lower.contains("filter") {
                    category_containers.push(format!("{sub_name}.{k}"));
                    if sample_category_keys.is_empty() {
                        sample_category_keys = extract_sample_entry_keys(v);
                    }
                }
            }
        }
    }

    let contact_avatars = parsed
        .contacts
        .values()
        .filter(|c| !c.avatar_image_url.is_empty())
        .count();
    let room_icons = parsed
        .rooms
        .iter()
        .filter(|r| !r.icon_path.is_empty())
        .count();
    let rooms_with_members = parsed
        .rooms
        .iter()
        .filter(|r| !r.member_ids.is_empty())
        .count();
    let pinned_count = parsed.rooms.iter().filter(|r| r.sticky).count();
    let direct_count = parsed
        .rooms
        .iter()
        .filter(|r| r.room_type == RoomType::Direct)
        .count();
    let group_count = parsed
        .rooms
        .iter()
        .filter(|r| r.room_type == RoomType::Group)
        .count();
    let unread_rooms_count = parsed
        .rooms
        .iter()
        .filter(|r| r.unread_num > 0 || r.mention_num > 0)
        .count();

    info!(
        "init_load schema keys: top={:?} sample_room={:?} sample_contact={:?} cat_containers={:?} sample_cat={:?}",
        top_keys, sample_room_keys, sample_contact_keys, category_containers, sample_category_keys
    );
    info!(
        "init_load parsed summary: rooms={} (pinned={}, direct={}, group={}, unread={}, icons={}, with_members={}) accounts={} contacts={} (avatars={}) categories={} tasks={} bookmarks={}",
        parsed.rooms.len(),
        pinned_count,
        direct_count,
        group_count,
        unread_rooms_count,
        room_icons,
        rooms_with_members,
        parsed.accounts.len(),
        parsed.contacts.len(),
        contact_avatars,
        parsed.categories.len(),
        parsed.tasks.len(),
        parsed.bookmarks.len()
    );
}

fn extract_sample_entry_keys(val: &Value) -> Vec<&str> {
    match val {
        Value::Array(arr) => arr
            .first()
            .and_then(Value::as_object)
            .map(|o| o.keys().map(String::as_str).collect())
            .unwrap_or_default(),
        Value::Object(map) => map
            .values()
            .find_map(Value::as_object)
            .map(|o| o.keys().map(String::as_str).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn current_unix_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bookmarks_handles_array_and_map_shapes() {
        let arr_json = json!({
            "status": { "success": true },
            "result": {
                "bookmark_list": [
                    {
                        "id": "bm-1",
                        "rid": "5001",
                        "mid": "100001",
                        "aid": 2002,
                        "msg": "Important spec",
                        "tm": 1700000100,
                        "ct": 1700000500
                    }
                ]
            }
        });
        let list = parse_bookmarks(&arr_json);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].bookmark_id, "bm-1");
        assert_eq!(list[0].room_id, 5001);
        assert_eq!(list[0].message_id, "100001");
        assert_eq!(list[0].body, "Important spec");
        assert!(response_has_bookmark_container(&arr_json));
    }

    #[test]
    fn load_chat_response_exposes_inline_file_dat_attachments() {
        let payload = json!({
            "status": { "success": true },
            "result": {
                "chat_list": [
                    {
                        "id": "184500001",
                        "aid": 2002,
                        "msg": "[preview id=42 ht=120][download:42]photo.png[/download]",
                        "tm": 1700000100
                    }
                ],
                "file_dat": {
                    "42": {
                        "fn": "photo.png",
                        "aid": 2002,
                        "fs": 204800,
                        "tm": 1700000100,
                        "mime_type": "image/png",
                        "thumbnail_url": "//appdata.chatwork.com/thumbnail/42.png",
                        "preview_url": "/gateway/download_file.php?file_id=42&bin=1&preview=1"
                    }
                },
                "bookmark_list": ["184500001"]
            }
        });

        let mut messages = parse_messages(&payload, 5001, 1001);
        let bm_ids = extract_bookmarked_message_ids(&payload, 5001);
        for m in &mut messages {
            if bm_ids.contains(&m.message_id) {
                m.is_bookmarked = true;
            }
        }
        let accounts = parse_response_accounts(&payload, Some(5001), "https://www.chatwork.com");
        let acc_map: HashMap<u64, Account> = accounts
            .iter()
            .cloned()
            .map(|a| (a.account_id, a))
            .collect();
        let members =
            parse_response_room_members(&payload, 5001, &acc_map, "https://www.chatwork.com");
        let files = parse_files(&payload, 5001, "https://www.chatwork.com", Some(&acc_map));
        let resp = LoadChatResponse {
            room_id: 5001,
            messages,
            files,
            accounts,
            members,
            description: None,
            has_more_older: false,
        };

        assert_eq!(resp.messages.len(), 1);
        assert!(resp.messages[0].is_bookmarked);
        assert_eq!(resp.files.len(), 1);
        assert_eq!(resp.files[0].file_id, 42);
        assert_eq!(resp.files[0].filename, "photo.png");
        assert_eq!(resp.files[0].mime_type, "image/png");
        assert_eq!(
            resp.files[0].thumbnail_url,
            "https://appdata.chatwork.com/thumbnail/42.png"
        );
        assert_eq!(
            resp.files[0].preview_url,
            "https://www.chatwork.com/gateway/download_file.php?file_id=42&bin=1&preview=1"
        );
        assert_eq!(
            resp.files[0].download_url,
            "https://www.chatwork.com/gateway/download_file.php?file_id=42&bin=1"
        );
    }

    #[test]
    fn older_history_pagination_keeps_has_more_older_and_filters_strictly_before_cursor() {
        let make_msg = |id: &str, ts: i64| Message {
            message_id: id.to_string(),
            room_id: 5001,
            account_id: 2002,
            body: format!("msg {id}"),
            send_time: ts,
            update_time: 0,
            reactions: Vec::new(),
            is_deleted: false,
            is_bookmarked: false,
        };

        // Even when Chatwork returns fewer than 40/50 messages on initial load, `has_more_older`
        // must remain `true` so scrolling up still fetches older history.
        let short_page = vec![make_msg("10030", 1700000030), make_msg("10031", 1700000031)];
        assert!(compute_has_more_older(&short_page));
        assert!(!compute_has_more_older(&[]));

        // Older history fetch must return strictly messages before `first_chat_id` (excluding
        // the anchor itself and any accidental newer messages).
        let raw_older = vec![
            make_msg("10010", 1700000010),
            make_msg("10029", 1700000029),
            make_msg("10030", 1700000030), // anchor — must be excluded
            make_msg("10035", 1700000035), // newer — must be excluded
        ];
        let filtered = filter_strictly_older_messages(raw_older, "10030");
        let ids: Vec<&str> = filtered.iter().map(|m| m.message_id.as_str()).collect();
        assert_eq!(ids, vec!["10010", "10029"]);
        assert!(compute_has_more_older(&filtered));

        // If server returns only the anchor message itself, filtered is empty -> `has_more_older = false`.
        let only_anchor = filter_strictly_older_messages(vec![make_msg("10030", 1700000030)], "10030");
        assert!(only_anchor.is_empty());
        assert!(!compute_has_more_older(&only_anchor));
    }

    #[tokio::test]
    async fn load_chat_around_parses_jumped_messages_and_validates_inputs() {
        let jump_payload = json!({
            "status": { "success": true },
            "result": {
                "description": "Engineering room",
                "account_dat": {
                    "2002": { "aid": 2002, "nm": "An Nguyen", "av": "2002.rsz.png" }
                },
                "member_dat": {
                    "1001": "admin",
                    "2002": "member"
                },
                "chat_list": [
                    { "id": "2185239775869800447", "aid": 2002, "msg": "Before target", "tm": 1700000090 },
                    { "id": "2185239775869800448", "aid": 2002, "msg": "Target message", "tm": 1700000100 },
                    { "id": "2185239775869800449", "aid": 1001, "msg": "After target", "tm": 1700000110 }
                ],
                "bookmark_list": ["2185239775869800448"],
                "file_dat": {
                    "77": { "fn": "diagram.png", "aid": 2002, "fs": 10240, "tm": 1700000100 }
                }
            }
        });

        let parsed = parse_messages(&jump_payload, 450501794, 1001);
        let resp = build_load_chat_response(
            &jump_payload,
            450501794,
            parsed,
            1001,
            "https://www.chatwork.com",
        );
        assert_eq!(resp.room_id, 450501794);
        assert_eq!(resp.messages.len(), 3);
        assert!(resp.has_more_older);
        assert_eq!(resp.description.as_deref(), Some("Engineering room"));
        assert_eq!(resp.files.len(), 1);
        assert_eq!(resp.accounts.len(), 1);
        assert_eq!(resp.members.len(), 2);
        let target = resp
            .messages
            .iter()
            .find(|m| m.message_id == "2185239775869800448")
            .unwrap();
        assert_eq!(target.body, "Target message");
        assert!(target.is_bookmarked);

        // Single-message `get_message.php?mlink` shapes (object in `result` or `result.message`).
        let get_msg_single = json!({
            "status": { "success": true },
            "result": {
                "id": "2185239775869800448",
                "aid": 2002,
                "msg": "Direct mlink message",
                "tm": 1700000100
            }
        });
        let single_msgs = parse_jump_messages(&get_msg_single, 450501794, "2185239775869800448", 1001);
        assert_eq!(single_msgs.len(), 1);
        assert_eq!(single_msgs[0].message_id, "2185239775869800448");
        assert_eq!(single_msgs[0].body, "Direct mlink message");

        let get_msg_wrapped = json!({
            "status": { "success": true },
            "result": {
                "message": {
                    "id": "2185239775869800448",
                    "aid": 2002,
                    "msg": "Wrapped mlink message",
                    "tm": 1700000100
                }
            }
        });
        let wrapped_msgs = parse_jump_messages(&get_msg_wrapped, 450501794, "2185239775869800448", 1001);
        assert_eq!(wrapped_msgs.len(), 1);
        assert_eq!(wrapped_msgs[0].body, "Wrapped mlink message");

        // Input validation guards reject zero room_id and blank/zero jump_to_chat_id.
        let bundle = crate::session::SessionBundle::new(
            "https://www.chatwork.com",
            1001,
            "tok_12345678",
            "en",
            Vec::new(),
        );
        let client = ChatworkClient::from_session(&bundle).unwrap();
        assert!(matches!(
            client.load_chat_around(0, "2185239775869800448", 40).await,
            Err(ApiError::InvalidInput(_))
        ));
        assert!(matches!(
            client.load_chat_around(450501794, "  ", 40).await,
            Err(ApiError::InvalidInput(_))
        ));
        assert!(matches!(
            client.load_chat_around(450501794, "0", 40).await,
            Err(ApiError::InvalidInput(_))
        ));
    }

    #[tokio::test]
    async fn toggle_reaction_ladder_probes_past_404_and_gateway_error_and_parses_all_shapes() {
        // 1. Add reaction Probe #0 MUST match live Chatwork Web 1:1:
        //    POST /gateway/set_reaction.php?room_id=...&message_id=... with pdata={"reaction_type":["roger"]}
        let add_probes = build_reaction_probes(5001, "184500001", "roger", true);
        assert!(add_probes.len() >= 4);
        assert_eq!(add_probes[0].label, "set_reaction.php");
        assert!(add_probes.iter().all(|p| !p.label.contains("/api/")));
        match &add_probes[0].transport {
            ReactionTransport::PostGateway {
                endpoint,
                query,
                pdata,
            } => {
                assert_eq!(*endpoint, "set_reaction.php");
                assert_eq!(
                    query,
                    &vec![
                        ("room_id", "5001".to_string()),
                        ("message_id", "184500001".to_string()),
                    ]
                );
                assert_eq!(*pdata, json!({ "reaction_type": ["roger"] }));
            }
            other => panic!("expected PostGateway for add probe #0, got {other:?}"),
        }

        // 2. Remove reaction Probe #0 MUST match live Chatwork Web 1:1:
        //    POST /gateway/unset_reaction.php?room_id=...&message_id=... with pdata={}
        let del_probes = build_reaction_probes(5001, "184500001", "roger", false);
        assert!(del_probes.len() >= 4);
        assert_eq!(del_probes[0].label, "unset_reaction.php");
        assert!(del_probes.iter().all(|p| !p.label.contains("/api/")));
        match &del_probes[0].transport {
            ReactionTransport::PostGateway {
                endpoint,
                query,
                pdata,
            } => {
                assert_eq!(*endpoint, "unset_reaction.php");
                assert_eq!(
                    query,
                    &vec![
                        ("room_id", "5001".to_string()),
                        ("message_id", "184500001".to_string()),
                    ]
                );
                assert_eq!(*pdata, json!({}));
            }
            other => panic!("expected PostGateway for remove probe #0, got {other:?}"),
        }

        // 3. Simulate 404 -> GatewayError -> Parse -> Ok(chat_list reaction response)
        let mut seen_labels = Vec::new();
        let res = run_reaction_probe_ladder(&add_probes, 5001, "184500001", 1001, |probe| {
            let idx = seen_labels.len();
            seen_labels.push(probe.label.clone());
            async move {
                match idx {
                    0 => Err(ApiError::HttpStatus {
                        status: 404,
                        body: "Not Found".into(),
                    }),
                    1 => Err(ApiError::GatewayError {
                        code: "UNKNOWN_CMD".into(),
                        message: "Unknown endpoint".into(),
                    }),
                    2 => Err(ApiError::Parse("HTML error page".into())),
                    _ => Ok(json!({
                        "status": { "success": true },
                        "result": {
                            "chat_list": [
                                {
                                    "id": "184500001",
                                    "aid": 2002,
                                    "msg": "Nice!",
                                    "tm": 1700000100,
                                    "reactions": [
                                        { "reaction_type": "roger", "account_ids": [1001, 2002] }
                                    ]
                                }
                            ]
                        }
                    })),
                }
            }
        })
        .await
        .expect("fallback probe should succeed");

        assert_eq!(seen_labels.len(), 4);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].reaction_type, "roger");
        assert_eq!(res[0].count, 2);
        assert!(res[0].reacted_by_me);

        // 4. When all probes fail, error summarizes unique server reasons + fallback count concisely.
        let all_fail = run_reaction_probe_ladder(&add_probes, 5001, "184500001", 1001, |probe| {
            let is_first = probe.label == "set_reaction.php";
            async move {
                if is_first {
                    Err(ApiError::GatewayError {
                        code: "BAD_PARAM".into(),
                        message: "invalid reaction_type".into(),
                    })
                } else {
                    Err(ApiError::GatewayError {
                        code: "UNKNOWN_CMD".into(),
                        message: "unknown command".into(),
                    })
                }
            }
        })
        .await;
        match all_fail {
            Err(ApiError::GatewayError { message, .. }) => {
                assert!(message.contains("set_reaction.php: BAD_PARAM: invalid reaction_type"));
                assert!(message.contains("fallback endpoints failed"));
            }
            other => panic!("expected summarized GatewayError, got {other:?}"),
        }

        // 5. SessionExpired must abort immediately without probing remaining candidates.
        let mut abort_count = 0usize;
        let expired = run_reaction_probe_ladder(&add_probes, 5001, "184500001", 1001, |_| {
            abort_count += 1;
            async { Err(ApiError::SessionExpired("NO LOGIN".into())) }
        })
        .await;
        assert!(matches!(expired, Err(ApiError::SessionExpired(_))));
        assert_eq!(abort_count, 1);

        // 6. Unset ladder handles `{"status":{"success":true}}` (empty reaction echo) cleanly.
        let del_res = run_reaction_probe_ladder(&del_probes, 5001, "184500001", 1001, |_| async {
            Ok(json!({ "status": { "success": true } }))
        })
        .await
        .expect("unset should succeed even when server does not echo reactions");
        assert!(del_res.is_empty());

        // 7. Top-level reactions response shape
        let top_level = parse_reaction_response(
            &json!({ "reactions": [{ "reaction_type": "bow", "account_ids": [1001] }] }),
            5001,
            "184500001",
            1001,
        )
        .expect("top-level reactions should parse");
        assert_eq!(top_level.len(), 1);
        assert_eq!(top_level[0].reaction_type, "bow");

        // 8. Live `result: []` (empty array success), `result: [{ reaction_type, accounts }]`,
        //    and logical error `result: { "error": "REACTION_DENIED" }` under `status.success == true`.
        let empty_arr = parse_reaction_response(
            &json!({ "status": { "success": true }, "result": [] }),
            5001,
            "184500001",
            100001,
        )
        .expect("result: [] must succeed cleanly");
        assert!(empty_arr.is_empty());

        let direct_arr = parse_reaction_response(
            &json!({
                "status": { "success": true },
                "result": [
                    { "reaction_type": "roger", "accounts": [{ "id": "100001" }] }
                ]
            }),
            5001,
            "184500001",
            100001,
        )
        .expect("result array of live reactions must parse");
        assert_eq!(direct_arr.len(), 1);
        assert_eq!(direct_arr[0].reaction_type, "roger");
        assert_eq!(direct_arr[0].count, 1);
        assert!(direct_arr[0].reacted_by_me);

        let logical_err = parse_reaction_response(
            &json!({
                "status": { "success": true },
                "result": { "error": "REACTION_DENIED" }
            }),
            5001,
            "184500001",
            100001,
        );
        assert!(matches!(
            logical_err,
            Err(ApiError::GatewayError { ref code, .. }) if code == "REACTION_DENIED"
        ));
    }

    #[tokio::test]
    async fn toggle_pin_and_bookmark_ladders_probe_fallbacks_and_summarize_errors() {
        // 1. Pin ladder: exact live Chatwork Web `stick_room.php` is Probe #0 with
        //    query `room_id={room_id}&stick={1|0}` and `pdata={}` (`post_gateway` adds `_t`).
        let pin_probes = build_pin_probes(5001, true);
        let labels: Vec<&str> = pin_probes.iter().map(|p| p.label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "stick_room.php",
                "FormData stick_room.php",
                "gateway.php?cmd=stick_room",
                "sticky.php",
                "FormData sticky.php",
            ]
        );
        if let ReactionTransport::PostGateway {
            endpoint,
            query,
            pdata,
        } = &pin_probes[0].transport
        {
            assert_eq!(*endpoint, "stick_room.php");
            assert_eq!(
                query,
                &vec![("room_id", "5001".to_string()), ("stick", "1".to_string())]
            );
            assert_eq!(*pdata, json!({}));
        } else {
            panic!("expected PostGateway for pin probe 0");
        }

        // Unpin ladder uses `stick_room.php` with `stick=0` and `pdata={}`
        let unpin_probes = build_pin_probes(5001, false);
        assert_eq!(unpin_probes[0].label, "stick_room.php");
        if let ReactionTransport::PostGateway {
            endpoint,
            query,
            pdata,
        } = &unpin_probes[0].transport
        {
            assert_eq!(*endpoint, "stick_room.php");
            assert_eq!(
                query,
                &vec![("room_id", "5001".to_string()), ("stick", "0".to_string())]
            );
            assert_eq!(*pdata, json!({}));
        } else {
            panic!("expected PostGateway for unpin probe 0");
        }

        // Probe falls through 404 & GatewayError to succeed on `gateway.php?cmd=stick_room`
        let mut pin_attempts = 0usize;
        run_gateway_probe_ladder("toggle_pin", &pin_probes, |probe| {
            pin_attempts += 1;
            let is_cmd_fallback = probe.label == "gateway.php?cmd=stick_room";
            async move {
                if is_cmd_fallback {
                    Ok(json!({ "status": { "success": true } }))
                } else {
                    Err(ApiError::GatewayError {
                        code: "UNKNOWN_CMD".into(),
                        message: "bad endpoint".into(),
                    })
                }
            }
        })
        .await
        .expect("pin fallback should succeed");
        assert_eq!(pin_attempts, 3);

        // 2. Bookmark add & remove Probe #0 MUST match live Chatwork Web 1:1:
        //    POST /gateway/add_bookmark.php    (NO extra query), pdata={"room_id", "message_id"}
        //    POST /gateway/delete_bookmark.php (NO extra query), pdata={"room_id", "message_id"}
        let add_bm = build_bookmark_probes(5001, "184500001", true);
        let add_bm_labels: Vec<&str> = add_bm.iter().map(|p| p.label.as_str()).collect();
        assert_eq!(
            add_bm_labels,
            vec![
                "add_bookmark.php",
                "FormData add_bookmark.php",
                "add_bookmark.php(query)",
                "set_bookmark.php",
            ]
        );
        if let ReactionTransport::PostGateway {
            endpoint,
            query,
            pdata,
        } = &add_bm[0].transport
        {
            assert_eq!(*endpoint, "add_bookmark.php");
            assert!(query.is_empty(), "add_bookmark.php Probe #0 must carry no extra query");
            assert_eq!(
                *pdata,
                json!({ "room_id": 5001, "message_id": "184500001" })
            );
        } else {
            panic!("expected PostGateway for bookmark add probe 0");
        }

        let del_bm = build_bookmark_probes(5001, "184500001", false);
        let del_bm_labels: Vec<&str> = del_bm.iter().map(|p| p.label.as_str()).collect();
        assert_eq!(
            del_bm_labels,
            vec![
                "delete_bookmark.php",
                "FormData delete_bookmark.php",
                "delete_bookmark.php(query)",
                "unset_bookmark.php",
            ]
        );
        if let ReactionTransport::PostGateway {
            endpoint,
            query,
            pdata,
        } = &del_bm[0].transport
        {
            assert_eq!(*endpoint, "delete_bookmark.php");
            assert!(query.is_empty(), "delete_bookmark.php Probe #0 must carry no extra query");
            assert_eq!(
                *pdata,
                json!({ "room_id": 5001, "message_id": "184500001" })
            );
        } else {
            panic!("expected PostGateway for bookmark remove probe 0");
        }

        // All-fail produces concise deduplicated error summary with fallback count
        let bm_fail = run_gateway_probe_ladder("toggle_bookmark", &del_bm, |_| async {
            Err(ApiError::GatewayError {
                code: "NOT_FOUND".into(),
                message: "bookmark missing".into(),
            })
        })
        .await;
        match bm_fail {
            Err(ApiError::GatewayError { code, message }) => {
                assert_eq!(code, "NOT_FOUND");
                assert!(message.contains("delete_bookmark.php: NOT_FOUND: bookmark missing"));
                assert!(message.contains("+3 fallback endpoints failed"));
            }
            other => panic!("expected summarized GatewayError, got {other:?}"),
        }

        // 3. Mute room Probe #0 MUST match live Chatwork Web 1:1:
        //    POST /gateway/update_mute_setting.php?rid={rid} with pdata={"mute": 1|0}
        let mute_on = build_mute_probes(5001, true);
        assert_eq!(mute_on[0].label, "update_mute_setting.php");
        if let ReactionTransport::PostGateway {
            endpoint,
            query,
            pdata,
        } = &mute_on[0].transport
        {
            assert_eq!(*endpoint, "update_mute_setting.php");
            assert_eq!(query, &vec![("rid", "5001".to_string())]);
            assert_eq!(*pdata, json!({ "mute": 1 }));
        } else {
            panic!("expected PostGateway for mute probe 0");
        }
        let mute_off = build_mute_probes(5001, false);
        if let ReactionTransport::PostGateway { pdata, .. } = &mute_off[0].transport {
            assert_eq!(*pdata, json!({ "mute": 0 }));
        } else {
            panic!("expected PostGateway for unmute probe 0");
        }
    }

    #[tokio::test]
    async fn exact_live_gateway_request_shapes_match_chatwork_web_index_js() {
        // 1. `jump_message.php` query
        assert_eq!(
            build_jump_message_query(5001, "184500001"),
            vec![
                ("room_id", "5001".to_string()),
                ("message_id", "184500001".to_string()),
                ("bookmark", "1".to_string()),
                ("task", "1".to_string()),
                ("desc", "1".to_string()),
            ]
        );

        // 2. `send_chat.php` send & edit
        let (send_q, send_p) = build_send_chat_request(5001, "Hello team", None);
        assert_eq!(
            send_q,
            vec![("room_id", "5001".to_string()), ("read", "1".to_string())]
        );
        assert_eq!(send_p, json!({ "text": "Hello team" }));

        let (edit_q, edit_p) = build_send_chat_request(5001, "Edited", Some("184500001"));
        assert_eq!(
            edit_q,
            vec![
                ("room_id", "5001".to_string()),
                ("edit_id", "184500001".to_string()),
                ("read", "1".to_string()),
            ]
        );
        assert_eq!(edit_p, json!({ "text": "Edited" }));

        // 3. `read.php` 4-probe `mark_read` (live-proven `FormData read.php` FIRST!) & 3-probe `mark_unread` ladders
        let read_probes = build_mark_read_probes(5001, 1001, "184500001");
        let read_labels: Vec<&str> = read_probes.iter().map(|p| p.label.as_str()).collect();
        assert_eq!(
            read_labels,
            vec![
                "FormData read.php",
                "read.php?room_id&last_chat_id",
                "read.php?room_id&mid&last_chat_id&unread=0",
                "read.php?room_id&mid&unread=0",
            ]
        );
        // Probe #0: live-proven `FormData read.php` carrying `room_id`, `last_chat_id`, `chat_id`
        if let ReactionTransport::FormData { endpoint, pdata } = &read_probes[0].transport {
            assert_eq!(*endpoint, "read.php");
            assert_eq!(
                *pdata,
                json!({
                    "room_id": 5001,
                    "last_chat_id": "184500001",
                    "chat_id": "184500001",
                })
            );
        } else {
            panic!("expected FormData for mark_read probe 0");
        }
        // Probe #1: `read.php?room_id&last_chat_id` + pdata `{"room_id", "last_chat_id"}`
        if let ReactionTransport::PostGateway {
            endpoint,
            query,
            pdata,
        } = &read_probes[1].transport
        {
            assert_eq!(*endpoint, "read.php");
            assert_eq!(
                query,
                &vec![
                    ("room_id", "5001".to_string()),
                    ("last_chat_id", "184500001".to_string()),
                ]
            );
            assert_eq!(
                *pdata,
                json!({ "room_id": 5001, "last_chat_id": "184500001" })
            );
        } else {
            panic!("expected PostGateway for mark_read probe 1");
        }
        // Probe #2: live `index.js` `Qce.sendReadRequest` exact param order
        if let ReactionTransport::PostGateway {
            endpoint,
            query,
            pdata,
        } = &read_probes[2].transport
        {
            assert_eq!(*endpoint, "read.php");
            assert_eq!(
                query,
                &vec![
                    ("room_id", "5001".to_string()),
                    ("mid", "1001".to_string()),
                    ("last_chat_id", "184500001".to_string()),
                    ("unread", "0".to_string()),
                ]
            );
            assert_eq!(*pdata, json!({}));
        } else {
            panic!("expected PostGateway for mark_read probe 2");
        }
        // Probe #3: `Qce.readAll` without `last_chat_id`
        if let ReactionTransport::PostGateway {
            endpoint,
            query,
            pdata,
        } = &read_probes[3].transport
        {
            assert_eq!(*endpoint, "read.php");
            assert_eq!(
                query,
                &vec![
                    ("room_id", "5001".to_string()),
                    ("mid", "1001".to_string()),
                    ("unread", "0".to_string()),
                ]
            );
            assert_eq!(*pdata, json!({}));
        } else {
            panic!("expected PostGateway for mark_read probe 3");
        }

        // `is_gateway_fallback_err` covers 400|404|405|422|500 and `mark_read` falls through HTTP 500 & 422!
        assert!(is_gateway_fallback_err(&ApiError::HttpStatus {
            status: 422,
            body: String::new(),
        }));
        assert!(is_gateway_fallback_err(&ApiError::HttpStatus {
            status: 500,
            body: String::new(),
        }));
        let mut read_attempts = 0usize;
        run_gateway_probe_ladder("mark_read", &read_probes, |probe| {
            read_attempts += 1;
            let attempt = read_attempts;
            let label = probe.label.clone();
            async move {
                match attempt {
                    1 => Err(ApiError::HttpStatus {
                        status: 500,
                        body: "server hiccup".into(),
                    }),
                    2 => Err(ApiError::HttpStatus {
                        status: 422,
                        body: "unprocessable".into(),
                    }),
                    _ => {
                        assert_eq!(label, "read.php?room_id&mid&last_chat_id&unread=0");
                        Ok(json!({ "status": { "success": true } }))
                    }
                }
            }
        })
        .await
        .expect("mark_read should fall through HTTP 500 and 422 to Probe #2");
        assert_eq!(read_attempts, 3);

        // Fatal `SessionExpired` aborts immediately without probing fallbacks
        let mut expired_attempts = 0usize;
        let expired_res = run_gateway_probe_ladder("mark_read", &read_probes, |_| {
            expired_attempts += 1;
            async { Err(ApiError::SessionExpired("HTTP 401".into())) }
        })
        .await;
        assert!(matches!(expired_res, Err(ApiError::SessionExpired(_))));
        assert_eq!(expired_attempts, 1);

        // `mark_unread` 3-probe ladder: `read.php?room_id&mid&last_chat_id&unread=1`
        // -> `read.php?room_id&last_chat_id&unread=1` -> `unread.php?room_id&chat_id`
        let unread_probes = build_mark_unread_probes(5001, 1001, "184500001");
        let unread_labels: Vec<&str> = unread_probes.iter().map(|p| p.label.as_str()).collect();
        assert_eq!(
            unread_labels,
            vec![
                "read.php?room_id&mid&last_chat_id&unread=1",
                "read.php?room_id&last_chat_id&unread=1",
                "unread.php?room_id&chat_id",
            ]
        );
        let mut unread_attempts = 0usize;
        run_gateway_probe_ladder("mark_unread", &unread_probes, |probe| {
            unread_attempts += 1;
            let is_unread_ep = probe.label == "unread.php?room_id&chat_id";
            async move {
                if is_unread_ep {
                    Ok(json!({ "status": { "success": true } }))
                } else {
                    Err(ApiError::GatewayError {
                        code: "BAD_PARAM".into(),
                        message: "rejected".into(),
                    })
                }
            }
        })
        .await
        .expect("mark_unread should fall back to unread.php");
        assert_eq!(unread_attempts, 3);

        // 4. `load_my_bookmark_messages.php` container key recognition
        assert!(response_has_bookmark_container(&json!({
            "status": { "success": true },
            "result": { "bookmark_message_list": [] }
        })));

        // 5. `toggle_mute` rejects zero room_id
        let bundle = crate::session::SessionBundle::new(
            "https://www.chatwork.com",
            1001,
            "tok_12345678",
            "en",
            Vec::new(),
        );
        let client = ChatworkClient::from_session(&bundle).unwrap();
        assert!(matches!(
            client.toggle_mute(0, true).await,
            Err(ApiError::InvalidInput(_))
        ));
    }

    #[test]
    fn parse_send_chat_response_handles_live_new_message_id_and_synthesizes_message() {
        let live_resp = json!({
            "status": { "success": true },
            "result": { "new_message_id": "2185999" }
        });
        let parsed = parse_send_chat_response(&live_resp, 5001, 1001, "Hello live!");
        assert_eq!(parsed.room_id, 5001);
        assert_eq!(parsed.message_id, "2185999");
        let msg = parsed.message.expect("synthesized message must be present");
        assert_eq!(msg.message_id, "2185999");
        assert_eq!(msg.room_id, 5001);
        assert_eq!(msg.account_id, 1001);
        assert_eq!(msg.body, "Hello live!");
        assert!(msg.send_time > 0);

        // Even when server omits `new_message_id` on a `status.success == true` response,
        // `SendChatResponse.message` is still synthesized so the UI renders immediately.
        let minimal_ok = json!({
            "status": { "success": true },
            "result": {}
        });
        let parsed_min = parse_send_chat_response(&minimal_ok, 5001, 1001, "No-ID ok");
        assert_eq!(parsed_min.message_id, "");
        let msg_min = parsed_min
            .message
            .expect("message must be synthesized even without explicit_id");
        assert_eq!(msg_min.account_id, 1001);
        assert_eq!(msg_min.body, "No-ID ok");
        assert!(msg_min.send_time > 0);
    }
}
