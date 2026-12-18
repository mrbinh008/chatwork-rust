//! Chatwork room management, member roles, invite links, direct chats, and contacts endpoints.
//!
//! Synchronized 1:1 with live Chatwork Web `index.js` (`CLIENT_VER = "1.80a"`):
//! - Account hydration (`load_account_info` via `/gateway/get_account_info.php`)
//! - Room members & info (`get_room_members_with_fallback` via `/gateway/get_room_info.php?rid={rid}&load_file_version=2`)
//! - Room CRUD (`create_group_room`, `update_room_description`, `update_room_settings`, `update_room_members`, `leave_or_delete_room`)
//! - Room invite links (`get_invite_link` via `get_room_info.php`, `create/update/delete_invite_link` via `update_invitation_link_setting.php`)
//! - Contacts, requests & direct chat (`get_contacts`, `get_contact_requests`, `search_users`, `send/approve/reject_contact_request`, `start_direct_chat`)

use crate::api::models::{
    is_default_user_avatar_url, parse_account, parse_accounts_into, parse_room, pick_bool,
    pick_str, pick_u64, resolve_chatwork_asset_url, sanitize_chatwork_url, value_to_bool,
    value_to_string, value_to_u64, Account, Contact, ContactRequest, InviteLinkInfo, Room,
    RoomMember, RoomRole, RoomType,
};
use crate::api::{ApiError, ChatworkClient};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use tracing::debug;

/// Maximum account IDs per `load_account_info.php` / `get_account_info.php` batch request.
const MAX_ACCOUNT_INFO_BATCH: usize = 100;

/// Action for `ChatworkClient::leave_or_delete_room`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LeaveOrDeleteAction {
    Leave,
    Delete,
}

impl LeaveOrDeleteAction {
    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::Leave => "leave",
            Self::Delete => "delete",
        }
    }
}

/// Request payload for `ChatworkClient::create_group_room`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreateGroupRoomRequest {
    pub name: String,
    pub description: String,
    pub members: HashMap<u64, RoomRole>,
    pub icon_preset: Option<String>,
}

/// Request payload for `ChatworkClient::update_room_settings`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateRoomSettingsRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub icon_preset: Option<String>,
}

fn is_gateway_fallback_err(err: &ApiError) -> bool {
    matches!(
        err,
        ApiError::GatewayError { .. }
            | ApiError::HttpStatus {
                status: 400 | 404 | 405,
                ..
            }
    )
}

fn is_invite_probe_fallback_err(err: &ApiError) -> bool {
    is_gateway_fallback_err(err) || matches!(err, ApiError::Parse(_))
}

fn resolve_invite_link_fallback_result(
    last_parsed: Option<InviteLinkInfo>,
    fatal_err: Option<ApiError>,
) -> Result<InviteLinkInfo, ApiError> {
    if let Some(err) = fatal_err {
        return Err(err);
    }
    Ok(last_parsed.unwrap_or_default())
}

impl ChatworkClient {
    /// Fetch full Chatwork user profiles (names, avatars, `@chatwork_id`, org, dept) for
    /// arbitrary account IDs (including non-contact members of group rooms).
    ///
    /// Deduplicates IDs, skips `0`, chunks requests into batches of 100, and tries Chatwork's
    /// internal `load_account_info.php` / `get_account_info.php` (both form-urlencoded `pdata`,
    /// `FormData`, query CSV, and `gateway.php?cmd=*`) with automatic fallback on `GatewayError`.
    pub async fn load_account_info(&self, account_ids: &[u64]) -> Result<Vec<Account>, ApiError> {
        let mut seen = HashSet::new();
        let clean_ids: Vec<u64> = account_ids
            .iter()
            .copied()
            .filter(|&id| id > 0 && seen.insert(id))
            .collect();
        if clean_ids.is_empty() {
            return Ok(Vec::new());
        }

        let mut merged: HashMap<u64, Account> = HashMap::new();
        let mut last_err: Option<ApiError> = None;
        let mut any_batch_ok = false;

        for chunk in clean_ids.chunks(MAX_ACCOUNT_INFO_BATCH) {
            match self.load_account_info_batch(chunk).await {
                Ok(accounts) => {
                    any_batch_ok = true;
                    for acc in accounts {
                        merged.entry(acc.account_id).or_insert(acc);
                    }
                }
                Err(err @ ApiError::SessionExpired(_)) => return Err(err),
                Err(err) => {
                    debug!(
                        "load_account_info batch ({} IDs) failed: {}",
                        chunk.len(),
                        err
                    );
                    last_err = Some(err);
                }
            }
        }

        if !any_batch_ok {
            if let Some(err) = last_err {
                return Err(err);
            }
        }

        let mut out: Vec<Account> = merged.into_values().collect();
        out.sort_by_key(|a| a.account_id);
        Ok(out)
    }

    /// Fetch a single member's full Chatwork profile via `get_account_info.php?get_private_data=1`
    /// (matching live Chatwork Web's Profile Modal), falling back cleanly to `load_account_info`.
    pub async fn get_account_profile(&self, account_id: u64) -> Result<Option<Account>, ApiError> {
        if account_id == 0 {
            return Ok(None);
        }

        let query = [("get_private_data", "1".to_string())];
        let pdata = json!({ "aid": [account_id] });
        match self
            .post_gateway_with_headers(
                "get_account_info.php",
                &query,
                pdata,
                &[("x-cw-task-edit-multi-enabled", "true")],
            )
            .await
        {
            Ok(raw) => {
                let parsed = parse_account_info_response(&raw, self.base_url());
                if let Some(acc) = parsed.into_iter().find(|a| a.account_id == account_id) {
                    return Ok(Some(acc));
                }
            }
            Err(err @ ApiError::SessionExpired(_)) => return Err(err),
            Err(err) => {
                debug!(
                    "get_account_profile(get_private_data=1) for aid={} failed, falling back: {}",
                    account_id, err
                );
            }
        }

        let fallback = self.load_account_info(&[account_id]).await?;
        Ok(fallback.into_iter().find(|a| a.account_id == account_id))
    }

    async fn load_account_info_batch(&self, chunk: &[u64]) -> Result<Vec<Account>, ApiError> {
        let csv = join_ids(chunk);
        let pdata_primary = build_account_info_pdata(chunk);
        let pdata_compact = json!({
            "aid": chunk,
            "get_private_data": 0,
        });
        let pdata_full = json!({
            "aid": chunk,
            "account_ids": chunk,
            "get_private_data": 0,
        });
        let query_private = vec![("get_private_data", "0".to_string())];
        let query_csv = vec![
            ("aid", csv.clone()),
            ("get_private_data", "0".to_string()),
        ];

        let mut saw_empty_ok = false;
        let mut last_err: Option<ApiError> = None;
        let mut attempt_errors: Vec<String> = Vec::new();

        // Probe #0 matches live Chatwork Web `index.js`: `POST /gateway/get_account_info.php` with `pdata: {"aid": ids}`.
        for attempt in 0..6u8 {
            let (label, res) = match attempt {
                0 => (
                    "get_account_info.php",
                    self.post_gateway("get_account_info.php", &[], pdata_primary.clone())
                        .await,
                ),
                1 => (
                    "get_account_info.php?get_private_data=0",
                    self.post_gateway(
                        "get_account_info.php",
                        &query_private,
                        pdata_compact.clone(),
                    )
                    .await,
                ),
                2 => (
                    "load_account_info.php",
                    self.post_gateway(
                        "load_account_info.php",
                        &query_private,
                        pdata_compact.clone(),
                    )
                    .await,
                ),
                3 => (
                    "formdata:get_account_info.php",
                    self.post_gateway_formdata(
                        "get_account_info.php",
                        &query_private,
                        pdata_full.clone(),
                        true,
                    )
                    .await,
                ),
                4 => (
                    "formdata:load_account_info.php",
                    self.post_gateway_formdata(
                        "load_account_info.php",
                        &query_private,
                        pdata_full.clone(),
                        true,
                    )
                    .await,
                ),
                _ => (
                    "get_account_info.php?aid=csv",
                    self.post_gateway("get_account_info.php", &query_csv, pdata_compact.clone())
                        .await,
                ),
            };

            match res {
                Ok(raw) => {
                    let parsed = parse_account_info_response(&raw, self.base_url());
                    if !parsed.is_empty() {
                        debug!(
                            "load_account_info via '{}' hydrated {}/{} profiles",
                            label,
                            parsed.len(),
                            chunk.len()
                        );
                        return Ok(parsed);
                    }
                    let result = raw.get("result").unwrap_or(&raw);
                    let result_keys: Vec<&str> = result
                        .as_object()
                        .map(|o| o.keys().map(String::as_str).collect())
                        .unwrap_or_default();
                    debug!(
                        "load_account_info via '{}' returned 0 profiles for {} requested IDs (result_kind={}, result_keys={:?})",
                        label,
                        chunk.len(),
                        json_value_kind(result),
                        result_keys
                    );
                    saw_empty_ok = true;
                }
                Err(err) if is_gateway_fallback_err(&err) => {
                    debug!("load_account_info via '{}' rejected: {}", label, err);
                    attempt_errors.push(format!("{label}: {err}"));
                    last_err = Some(err);
                }
                Err(err) => return Err(err),
            }
        }

        if saw_empty_ok {
            debug!(
                "load_account_info_batch returned 0 profiles across all attempts for {} requested IDs (rejected_attempts={})",
                chunk.len(),
                attempt_errors.len()
            );
            Ok(Vec::new())
        } else {
            debug!(
                "load_account_info_batch failed for {} requested IDs: {}",
                chunk.len(),
                attempt_errors.join(" | ")
            );
            Err(last_err
                .unwrap_or_else(|| ApiError::Parse("failed to load account info".into())))
        }
    }

    /// Fetch all members (and their roles/profiles) for `room_id`.
    ///
    /// Optionally enriches member profiles using a cached `contacts` directory map when
    /// Chatwork returns compact `{ account_id: role }` payloads, and automatically calls
    /// `load_account_info` for any member still missing a name or avatar.
    #[allow(dead_code)]
    pub async fn get_room_members(
        &self,
        room_id: u64,
        contacts: Option<&HashMap<u64, Account>>,
    ) -> Result<Vec<RoomMember>, ApiError> {
        self.get_room_members_with_fallback(room_id, contacts, &[], None)
            .await
    }

    /// Fetch room members for `room_id`, merging with known `fallback_member_ids` / `fallback_roles`
    /// (e.g. from `init_load`'s `room_dat[rid].m`) so a room with known members NEVER yields an
    /// empty list, and automatically hydrating any member missing a name or avatar via
    /// `load_account_info`.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/get_room_info.php?rid={rid}&load_file_version=2` (`pdata: {}`).
    pub async fn get_room_members_with_fallback(
        &self,
        room_id: u64,
        known_accounts: Option<&HashMap<u64, Account>>,
        fallback_member_ids: &[u64],
        fallback_roles: Option<&HashMap<u64, RoomRole>>,
    ) -> Result<Vec<RoomMember>, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }

        let room_info_query = build_room_info_query(room_id);
        let room_query = [("room_id", room_id.to_string())];
        let mut server_members: Vec<RoomMember> = Vec::new();
        let mut last_err: Option<ApiError> = None;
        let mut server_succeeded = false;

        // 1. Probe #0: exact live Chatwork Web `get_room_info.php?rid={rid}&load_file_version=2` (`pdata: {}`).
        match self
            .post_gateway("get_room_info.php", &room_info_query, json!({}))
            .await
        {
            Ok(v) => {
                server_succeeded = true;
                server_members = parse_room_members(&v, room_id, known_accounts, self.base_url());
                debug!(
                    "get_room_members(room_id={}) via get_room_info.php returned {} members",
                    room_id,
                    server_members.len()
                );
            }
            Err(err) if is_gateway_fallback_err(&err) => {
                debug!(
                    "get_room_members(room_id={}) get_room_info.php fallback: {}",
                    room_id, err
                );
                last_err = Some(err);
            }
            Err(err) => return Err(err),
        }

        // 2. Canonical `load_chat.php` with full query parameters (only if `get_room_info.php` returned 0 members).
        if server_members.is_empty() {
            let load_chat_query = vec![
                ("room_id", room_id.to_string()),
                ("last_chat_id", "0".to_string()),
                ("first_chat_id", "0".to_string()),
                ("jump_to_chat_id", "0".to_string()),
                ("unread_num", "0".to_string()),
                ("desc", "1".to_string()),
                ("member", "1".to_string()),
                ("task", "0".to_string()),
                ("file", "0".to_string()),
            ];
            match self
                .post_gateway(
                    "load_chat.php",
                    &load_chat_query,
                    json!({
                        "load_file_version": "2",
                        "room_id": room_id,
                        "last_chat_id": 0,
                        "first_chat_id": 0,
                        "limit_num": 1,
                        "desc": 1,
                        "member": 1,
                        "task": 0,
                        "file": 0,
                    }),
                )
                .await
            {
                Ok(v) => {
                    server_succeeded = true;
                    server_members =
                        parse_room_members(&v, room_id, known_accounts, self.base_url());
                }
                Err(err) if is_gateway_fallback_err(&err) => {
                    debug!(
                        "get_room_members(room_id={}) load_chat.php fallback rejected: {}",
                        room_id, err
                    );
                    last_err = Some(err);
                }
                Err(err) => return Err(err),
            }
        }

        // 3. Legacy fallback endpoints (`get_room_member.php`, `load_room_members.php`, `get_room_info.php?room_id=`)
        //    ONLY when neither `get_room_info.php` nor `load_chat.php` returned members AND no cached fallback IDs exist.
        if server_members.is_empty() && fallback_member_ids.is_empty() {
            for attempt in 0..3u8 {
                let (label, res) = match attempt {
                    0 => (
                        "get_room_member.php",
                        self.post_gateway(
                            "get_room_member.php",
                            &room_query,
                            json!({ "room_id": room_id }),
                        )
                        .await,
                    ),
                    1 => (
                        "load_room_members.php",
                        self.post_gateway(
                            "load_room_members.php",
                            &room_query,
                            json!({ "room_id": room_id }),
                        )
                        .await,
                    ),
                    _ => (
                        "get_room_info.php?room_id",
                        self.post_gateway(
                            "get_room_info.php",
                            &room_query,
                            json!({ "room_id": room_id }),
                        )
                        .await,
                    ),
                };
                match res {
                    Ok(v) => {
                        server_succeeded = true;
                        server_members =
                            parse_room_members(&v, room_id, known_accounts, self.base_url());
                        if !server_members.is_empty() {
                            debug!(
                                "get_room_members(room_id={}) recovered {} members via {}",
                                room_id,
                                server_members.len(),
                                label
                            );
                            break;
                        }
                    }
                    Err(err) if is_gateway_fallback_err(&err) => {
                        debug!(
                            "get_room_members(room_id={}) fallback '{}' rejected: {}",
                            room_id, label, err
                        );
                        if last_err.is_none() {
                            last_err = Some(err);
                        }
                    }
                    Err(err) => return Err(err),
                }
            }
        }

        let mut merged = merge_room_members_with_fallbacks(
            server_members,
            known_accounts,
            fallback_member_ids,
            fallback_roles,
        );

        if merged.is_empty() && !server_succeeded {
            if let Some(err) = last_err {
                return Err(err);
            }
        }

        // 4. Automatically hydrate any member missing a display name or avatar URL.
        let missing_ids = find_members_needing_hydration(&merged);
        if !missing_ids.is_empty() {
            match self.load_account_info(&missing_ids).await {
                Ok(hydrated) => {
                    let map: HashMap<u64, Account> =
                        hydrated.into_iter().map(|a| (a.account_id, a)).collect();
                    hydrate_room_members_from_accounts(&mut merged, &map);
                    sort_room_members(&mut merged);
                }
                Err(err @ ApiError::SessionExpired(_)) => return Err(err),
                Err(err) => {
                    debug!(
                        "Could not hydrate {} room member profiles for room {}: {}",
                        missing_ids.len(),
                        room_id,
                        err
                    );
                }
            }
        }

        Ok(merged)
    }

    /// Update the description (BBCode supported) of `room_id`.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/update_room.php` with `pdata: {"room_id": rid, "description": desc}`.
    pub async fn update_room_description(
        &self,
        room_id: u64,
        description: &str,
    ) -> Result<String, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }

        let pdata_primary = json!({
            "room_id": room_id,
            "description": description,
        });
        let query = [("room_id", room_id.to_string())];
        let legacy_pdata = json!({
            "room_id": room_id,
            "description": description,
            "d": description,
        });

        let json = match self
            .post_gateway("update_room.php", &[], pdata_primary)
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                match self
                    .post_gateway("update_room_description.php", &query, legacy_pdata.clone())
                    .await
                {
                    Ok(v) => v,
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        self.post_gateway("change_room_info.php", &query, legacy_pdata)
                            .await?
                    }
                    Err(err2) => return Err(err2),
                }
            }
            Err(err) => return Err(err),
        };

        let result = json.get("result").unwrap_or(&json);
        let returned_desc = result
            .as_object()
            .and_then(|o| {
                o.get("description")
                    .or_else(|| o.get("d"))
                    .map(value_to_string)
            })
            .unwrap_or_else(|| description.to_string());
        Ok(returned_desc)
    }

    /// Create a new group chat room.
    ///
    /// Automatically ensures the current user (`my_id`) is included as `RoomRole::Admin`
    /// if not already present in `req.members`.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`: multipart FormData
    /// `POST /gateway/add_room.php` (`name`, `description`, `link_code`, `public`,
    /// `add_room_version=2`, `join_need_accept`, `icon_type=preset`, `preset`, `role[{aid}]`, `_t`).
    pub async fn create_group_room(
        &self,
        req: &CreateGroupRoomRequest,
    ) -> Result<Room, ApiError> {
        let name = req.name.trim();
        if name.is_empty() {
            return Err(ApiError::InvalidInput("group room name cannot be empty".into()));
        }

        let mut members = req.members.clone();
        if self.my_id() > 0 {
            members.entry(self.my_id()).or_insert(RoomRole::Admin);
        }
        let (admin_ids, member_ids, readonly_ids, role_map) = split_member_roles(&members);
        if admin_ids.is_empty() {
            return Err(ApiError::InvalidInput(
                "group room must have at least one admin".into(),
            ));
        }

        let form_fields = build_create_group_room_fields(
            name,
            &req.description,
            req.icon_preset.as_deref(),
            &members,
        );

        let json = match self
            .post_gateway_multipart_fields("add_room.php", &[], &form_fields)
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                let mut pdata = Map::new();
                pdata.insert("name".into(), json!(name));
                pdata.insert("description".into(), json!(req.description));
                pdata.insert("members".into(), Value::Object(role_map));
                pdata.insert("members_admin_ids".into(), json!(join_ids(&admin_ids)));
                if !member_ids.is_empty() {
                    pdata.insert("members_member_ids".into(), json!(join_ids(&member_ids)));
                }
                if !readonly_ids.is_empty() {
                    pdata.insert("members_readonly_ids".into(), json!(join_ids(&readonly_ids)));
                }
                if let Some(icon) = req.icon_preset.as_deref().filter(|s| !s.trim().is_empty()) {
                    pdata.insert("icon_preset".into(), json!(icon.trim()));
                }
                let payload = Value::Object(pdata);
                match self
                    .post_gateway("add_room.php", &[], payload.clone())
                    .await
                {
                    Ok(v) => v,
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        self.post_gateway("create_room.php", &[], payload).await?
                    }
                    Err(err2) => return Err(err2),
                }
            }
            Err(err) => return Err(err),
        };

        let result = json.get("result").unwrap_or(&json);
        let empty_contacts = HashMap::new();

        // Check nested `room_dat` first, then `result` directly.
        if let Some(room_dat) = result.get("room_dat").and_then(Value::as_object) {
            for (k, v) in room_dat {
                if let Some(mut room) = parse_room(
                    v,
                    k.parse::<u64>().ok(),
                    0,
                    self.my_id(),
                    &empty_contacts,
                    self.base_url(),
                ) {
                    if room.name.is_empty() {
                        room.name = name.to_string();
                    }
                    if room.description.is_empty() && !req.description.is_empty() {
                        room.description = req.description.clone();
                    }
                    return Ok(room);
                }
            }
        }

        let created_id = result
            .as_object()
            .and_then(|o| pick_u64(o, &["room_id", "rid", "id"]))
            .or_else(|| value_to_u64(result))
            .unwrap_or(0);

        if let Some(mut room) = parse_room(
            result,
            (created_id > 0).then_some(created_id),
            0,
            self.my_id(),
            &empty_contacts,
            self.base_url(),
        ) {
            if room.name.is_empty() {
                room.name = name.to_string();
            }
            if room.description.is_empty() && !req.description.is_empty() {
                room.description = req.description.clone();
            }
            if room.members.is_empty() {
                room.member_ids = members.keys().copied().collect();
                room.member_roles = members.clone();
                room.members = members;
            }
            return Ok(room);
        }

        if created_id == 0 {
            return Err(ApiError::Parse(
                "add_room.php succeeded but did not return a valid room_id".into(),
            ));
        }

        let mut all_ids: Vec<u64> = members.keys().copied().collect();
        all_ids.sort_unstable();
        Ok(Room {
            room_id: created_id,
            name: name.to_string(),
            room_type: RoomType::Group,
            role: members
                .get(&self.my_id())
                .copied()
                .unwrap_or(RoomRole::Admin),
            description: req.description.clone(),
            member_ids: all_ids,
            member_roles: members.clone(),
            members,
            ..Default::default()
        })
    }

    /// Update general settings (name, description, icon preset) for `room_id`.
    ///
    /// Matches live Chatwork Web `index.js`:
    /// - Description-only: `POST /gateway/update_room.php` with `pdata: {"room_id": rid, "description": desc}`.
    /// - Name/desc/icon: Probe #0 multipart FormData `POST /gateway/update_room.php`
    ///   (`room_id`, `name`, `description`, `icon_type="preset"`, `preset`, `_t`), with `pdata` fallback.
    pub async fn update_room_settings(
        &self,
        room_id: u64,
        req: &UpdateRoomSettingsRequest,
    ) -> Result<Room, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        if req.name.is_none() && req.description.is_none() && req.icon_preset.is_none() {
            return Err(ApiError::InvalidInput(
                "at least one room setting field must be provided".into(),
            ));
        }
        if let Some(name) = req.name.as_deref() {
            if name.trim().is_empty() {
                return Err(ApiError::InvalidInput("room name cannot be empty".into()));
            }
        }

        let mut fallback_pdata = Map::new();
        fallback_pdata.insert("room_id".into(), json!(room_id));
        if let Some(name) = req.name.as_deref() {
            let trimmed = name.trim();
            fallback_pdata.insert("name".into(), json!(trimmed));
            fallback_pdata.insert("n".into(), json!(trimmed));
        }
        if let Some(desc) = req.description.as_deref() {
            fallback_pdata.insert("description".into(), json!(desc));
            fallback_pdata.insert("d".into(), json!(desc));
        }
        if let Some(icon) = req.icon_preset.as_deref().filter(|s| !s.trim().is_empty()) {
            fallback_pdata.insert("icon_preset".into(), json!(icon.trim()));
        }
        let fallback_payload = Value::Object(fallback_pdata);
        let query = [("room_id", room_id.to_string())];

        let primary_res = if req.name.is_none() && req.icon_preset.is_none() {
            // Description-only update: direct JSON pdata per live Chatwork Web.
            self.post_gateway(
                "update_room.php",
                &[],
                json!({
                    "room_id": room_id,
                    "description": req.description.as_deref().unwrap_or(""),
                }),
            )
            .await
        } else {
            let fields = build_update_room_settings_fields(room_id, req);
            self.post_gateway_multipart_fields("update_room.php", &[], &fields)
                .await
        };

        let json = match primary_res {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                match self
                    .post_gateway("update_room.php", &query, fallback_payload.clone())
                    .await
                {
                    Ok(v) => v,
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        self.post_gateway("change_room_info.php", &query, fallback_payload)
                            .await?
                    }
                    Err(err2) => return Err(err2),
                }
            }
            Err(err) => return Err(err),
        };

        let result = json.get("result").unwrap_or(&json);
        let empty_contacts = HashMap::new();
        if let Some(room_val) = result
            .get("room_dat")
            .and_then(|rd| rd.get(&room_id.to_string()))
        {
            if let Some(room) = parse_room(
                room_val,
                Some(room_id),
                0,
                self.my_id(),
                &empty_contacts,
                self.base_url(),
            ) {
                return Ok(room);
            }
        }
        if let Some(mut room) = parse_room(
            result,
            Some(room_id),
            0,
            self.my_id(),
            &empty_contacts,
            self.base_url(),
        ) {
            if room.name.is_empty() {
                if let Some(n) = req.name.as_deref() {
                    room.name = n.trim().to_string();
                }
            }
            if room.description.is_empty() {
                if let Some(d) = req.description.as_deref() {
                    room.description = d.to_string();
                }
            }
            return Ok(room);
        }

        Ok(Room {
            room_id,
            name: req.name.as_deref().unwrap_or("").trim().to_string(),
            description: req.description.clone().unwrap_or_default(),
            room_type: RoomType::Group,
            role: RoomRole::Admin,
            ..Default::default()
        })
    }

    /// Replace the member/role assignments for `room_id`.
    ///
    /// At least one member must have `RoomRole::Admin`.
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/update_room.php?room_id={rid}` with `pdata: {"role": {"<aid>": "admin"|"member"|"readonly"}}`.
    pub async fn update_room_members(
        &self,
        room_id: u64,
        members: &HashMap<u64, RoomRole>,
    ) -> Result<Vec<RoomMember>, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        let (admin_ids, member_ids, readonly_ids, role_map) = split_member_roles(members);
        if admin_ids.is_empty() {
            return Err(ApiError::InvalidInput(
                "room must keep at least one admin member".into(),
            ));
        }

        let query = [("room_id", room_id.to_string())];
        let pdata_primary = build_update_room_members_pdata(&role_map);

        let json = match self
            .post_gateway("update_room.php", &query, pdata_primary)
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                let legacy_pdata = json!({
                    "room_id": room_id,
                    "members": Value::Object(role_map),
                    "members_admin_ids": join_ids(&admin_ids),
                    "members_member_ids": join_ids(&member_ids),
                    "members_readonly_ids": join_ids(&readonly_ids),
                });
                match self
                    .post_gateway("update_room_member.php", &query, legacy_pdata.clone())
                    .await
                {
                    Ok(v) => v,
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        self.post_gateway("change_room_member.php", &query, legacy_pdata)
                            .await?
                    }
                    Err(err2) => return Err(err2),
                }
            }
            Err(err) => return Err(err),
        };

        let parsed = parse_room_members(&json, room_id, None, self.base_url());
        if !parsed.is_empty() {
            return Ok(parsed);
        }

        // Server often returns `{ status: { success: true } }` without echoing member details.
        let mut fallback: Vec<RoomMember> = members
            .iter()
            .filter(|(&aid, _)| aid > 0)
            .map(|(&account_id, &role)| RoomMember {
                account_id,
                role,
                ..Default::default()
            })
            .collect();
        sort_room_members(&mut fallback);
        Ok(fallback)
    }

    /// Leave a group room or permanently delete it (admin only).
    ///
    /// Matches live Chatwork Web `index.js`:
    /// `POST /gateway/leave_room.php?room_id={rid}` (`pdata: {}`) /
    /// `POST /gateway/delete_room.php?room_id={rid}` (`pdata: {}`).
    pub async fn leave_or_delete_room(
        &self,
        room_id: u64,
        action: LeaveOrDeleteAction,
    ) -> Result<(), ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }

        let endpoint = match action {
            LeaveOrDeleteAction::Leave => "leave_room.php",
            LeaveOrDeleteAction::Delete => "delete_room.php",
        };
        let query_primary = [("room_id", room_id.to_string())];

        match self
            .post_gateway(endpoint, &query_primary, json!({}))
            .await
        {
            Ok(_) => Ok(()),
            Err(err) if is_gateway_fallback_err(&err) => {
                let fallback_query = vec![
                    ("room_id", room_id.to_string()),
                    ("action_type", action.as_api_str().to_string()),
                ];
                let fallback_pdata = json!({
                    "room_id": room_id,
                    "action_type": action.as_api_str(),
                });
                self.post_gateway(endpoint, &fallback_query, fallback_pdata)
                    .await?;
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    /// Fetch the invite link configuration for `room_id`.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/get_room_info.php?rid={rid}&load_file_version=2` (`pdata: {}`),
    /// parsing `link`, `link_code`, `public`, `public_description`, `join_need_accept`
    /// from `result.room_dat[rid]` / `result`. Gracefully returns `Ok(InviteLinkInfo::default())`
    /// when disabled, absent, or rejected with non-fatal fallback errors while propagating
    /// `SessionExpired`, `RateLimited`, and `Network` immediately.
    pub async fn get_invite_link(&self, room_id: u64) -> Result<InviteLinkInfo, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        let room_info_query = build_room_info_query(room_id);
        let query = [("room_id", room_id.to_string())];
        let pdata = json!({ "room_id": room_id });
        let mut attempt_errors: Vec<String> = Vec::new();
        let mut last_parsed: Option<InviteLinkInfo> = None;

        for attempt in 0..6u8 {
            let (label, is_authoritative, res) = match attempt {
                0 => (
                    "get_room_info.php?rid",
                    true,
                    self.post_gateway("get_room_info.php", &room_info_query, json!({}))
                        .await,
                ),
                1 => (
                    "get_invite_link.php",
                    true,
                    self.post_gateway("get_invite_link.php", &query, pdata.clone())
                        .await,
                ),
                2 => (
                    "load_invite_link.php",
                    true,
                    self.post_gateway("load_invite_link.php", &query, pdata.clone())
                        .await,
                ),
                3 => (
                    "get_room_invite_link.php",
                    true,
                    self.post_gateway("get_room_invite_link.php", &query, pdata.clone())
                        .await,
                ),
                4 => (
                    "load_room_invite_link.php",
                    true,
                    self.post_gateway("load_room_invite_link.php", &query, pdata.clone())
                        .await,
                ),
                _ => (
                    "load_room_info.php",
                    false,
                    self.post_gateway("load_room_info.php", &query, pdata.clone())
                        .await,
                ),
            };

            match res {
                Ok(val) => {
                    let (info, has_invite_fields) =
                        parse_invite_link_for_room(&val, Some(room_id), self.base_url());
                    if info.enabled || !info.url.is_empty() || !info.code.is_empty() {
                        debug!(
                            "get_invite_link(room_id={}) resolved via '{}'",
                            room_id, label
                        );
                        return Ok(info);
                    }
                    if has_invite_fields {
                        if is_authoritative {
                            debug!(
                                "get_invite_link(room_id={}) disabled via '{}'",
                                room_id, label
                            );
                            return Ok(info);
                        }
                        last_parsed = Some(info);
                    }
                }
                Err(err) if is_invite_probe_fallback_err(&err) => {
                    debug!(
                        "get_invite_link(room_id={}) via '{}' rejected: {}",
                        room_id, label, err
                    );
                    attempt_errors.push(format!("{label}: {err}"));
                }
                Err(err) => return resolve_invite_link_fallback_result(None, Some(err)),
            }
        }

        if last_parsed.is_none() && !attempt_errors.is_empty() {
            debug!(
                "get_invite_link(room_id={}) unavailable across probes ({}); returning disabled default",
                room_id,
                attempt_errors.join(" | ")
            );
        }
        resolve_invite_link_fallback_result(last_parsed, None)
    }

    /// Enable / create an invite link for `room_id`.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`: multipart FormData
    /// `POST /gateway/update_invitation_link_setting.php` (`rid`, `link_code`, `public="1"`,
    /// `public_description`, `join_need_accept`, `header_delete="0"`, `_t`).
    pub async fn create_invite_link(
        &self,
        room_id: u64,
        need_acceptance: bool,
        description: Option<&str>,
        code: Option<&str>,
    ) -> Result<InviteLinkInfo, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        let fields = build_invitation_link_setting_fields(
            room_id,
            true,
            need_acceptance,
            description,
            code,
        );
        let query = [("room_id", room_id.to_string())];
        let pdata = build_invite_link_pdata(room_id, need_acceptance, description, code);
        let mut first_err: Option<ApiError> = None;
        let mut response: Option<Value> = None;

        for attempt in 0..5u8 {
            let res = match attempt {
                0 => {
                    self.post_gateway_multipart_fields(
                        "update_invitation_link_setting.php",
                        &[],
                        &fields,
                    )
                    .await
                }
                1 => {
                    self.post_gateway("create_invite_link.php", &query, pdata.clone())
                        .await
                }
                2 => {
                    self.post_gateway("add_invite_link.php", &query, pdata.clone())
                        .await
                }
                3 => {
                    self.post_gateway("create_room_invite_link.php", &query, pdata.clone())
                        .await
                }
                _ => {
                    self.post_gateway_formdata(
                        "create_invite_link.php",
                        &query,
                        pdata.clone(),
                        true,
                    )
                    .await
                }
            };
            match res {
                Ok(v) => {
                    response = Some(v);
                    break;
                }
                Err(err) if is_gateway_fallback_err(&err) => {
                    debug!("create_invite_link attempt {} rejected: {}", attempt, err);
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
                Err(err) => return Err(err),
            }
        }

        let json = match response {
            Some(v) => v,
            None => {
                return Err(first_err.unwrap_or_else(|| {
                    ApiError::Parse("failed to create room invite link".into())
                }));
            }
        };
        let (mut info, _) = parse_invite_link_for_room(&json, Some(room_id), self.base_url());
        if info.url.is_empty() {
            if let Ok(refreshed) = self.get_invite_link(room_id).await {
                if !refreshed.url.is_empty() || !refreshed.code.is_empty() {
                    info = refreshed;
                }
            }
        }
        info.enabled = true;
        if !info.need_acceptance && need_acceptance {
            info.need_acceptance = true;
        }
        Ok(info)
    }

    /// Update an existing invite link's acceptance flag, description, or custom code.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`: multipart FormData
    /// `POST /gateway/update_invitation_link_setting.php` (`public="1"`).
    pub async fn update_invite_link(
        &self,
        room_id: u64,
        need_acceptance: bool,
        description: Option<&str>,
        code: Option<&str>,
    ) -> Result<InviteLinkInfo, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        let fields = build_invitation_link_setting_fields(
            room_id,
            true,
            need_acceptance,
            description,
            code,
        );
        let query = [("room_id", room_id.to_string())];
        let pdata = build_invite_link_pdata(room_id, need_acceptance, description, code);
        let mut first_err: Option<ApiError> = None;
        let mut response: Option<Value> = None;

        for attempt in 0..5u8 {
            let res = match attempt {
                0 => {
                    self.post_gateway_multipart_fields(
                        "update_invitation_link_setting.php",
                        &[],
                        &fields,
                    )
                    .await
                }
                1 => {
                    self.post_gateway("update_invite_link.php", &query, pdata.clone())
                        .await
                }
                2 => {
                    self.post_gateway("edit_invite_link.php", &query, pdata.clone())
                        .await
                }
                3 => {
                    self.post_gateway("update_room_invite_link.php", &query, pdata.clone())
                        .await
                }
                _ => {
                    self.post_gateway_formdata(
                        "update_invite_link.php",
                        &query,
                        pdata.clone(),
                        true,
                    )
                    .await
                }
            };
            match res {
                Ok(v) => {
                    response = Some(v);
                    break;
                }
                Err(err) if is_gateway_fallback_err(&err) => {
                    debug!("update_invite_link attempt {} rejected: {}", attempt, err);
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
                Err(err) => return Err(err),
            }
        }

        let json = match response {
            Some(v) => v,
            None => {
                return Err(first_err.unwrap_or_else(|| {
                    ApiError::Parse("failed to update room invite link".into())
                }));
            }
        };
        let (mut info, _) = parse_invite_link_for_room(&json, Some(room_id), self.base_url());
        if info.url.is_empty() {
            if let Ok(refreshed) = self.get_invite_link(room_id).await {
                if !refreshed.url.is_empty() || !refreshed.code.is_empty() {
                    info = refreshed;
                }
            }
        }
        info.enabled = true;
        Ok(info)
    }

    /// Disable / delete the invite link for `room_id`.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`: multipart FormData
    /// `POST /gateway/update_invitation_link_setting.php` (`public="0"`).
    pub async fn delete_invite_link(&self, room_id: u64) -> Result<(), ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        let fields = build_invitation_link_setting_fields(room_id, false, false, None, None);
        let query = [("room_id", room_id.to_string())];
        let pdata = json!({ "room_id": room_id });
        let mut first_err: Option<ApiError> = None;

        for attempt in 0..5u8 {
            let res = match attempt {
                0 => {
                    self.post_gateway_multipart_fields(
                        "update_invitation_link_setting.php",
                        &[],
                        &fields,
                    )
                    .await
                }
                1 => {
                    self.post_gateway("delete_invite_link.php", &query, pdata.clone())
                        .await
                }
                2 => {
                    self.post_gateway("remove_invite_link.php", &query, pdata.clone())
                        .await
                }
                3 => {
                    self.post_gateway("delete_room_invite_link.php", &query, pdata.clone())
                        .await
                }
                _ => {
                    self.post_gateway_formdata(
                        "delete_invite_link.php",
                        &query,
                        pdata.clone(),
                        true,
                    )
                    .await
                }
            };
            match res {
                Ok(_) => return Ok(()),
                Err(err) if is_gateway_fallback_err(&err) => {
                    debug!("delete_invite_link attempt {} rejected: {}", attempt, err);
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
                Err(err) => return Err(err),
            }
        }

        Err(first_err.unwrap_or_else(|| {
            ApiError::Parse("failed to delete room invite link".into())
        }))
    }

    /// Fetch the full contacts directory for the logged-in account.
    pub async fn get_contacts(&self) -> Result<Vec<Contact>, ApiError> {
        let json = match self
            .post_gateway("get_contact_list.php", &[], json!({}))
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                self.post_gateway("load_contact.php", &[], json!({})).await?
            }
            Err(err) => return Err(err),
        };
        Ok(parse_contacts_response(&json, self.base_url()))
    }

    /// Fetch incoming (`request_dat`) and outgoing (`myrequest_dat`) contact requests.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`: `POST /gateway/get_contact_list.php` (`pdata: {}`).
    pub async fn get_contact_requests(&self) -> Result<Vec<ContactRequest>, ApiError> {
        let json = match self
            .post_gateway("get_contact_list.php", &[], json!({}))
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                match self
                    .post_gateway("load_contact_request.php", &[], json!({}))
                    .await
                {
                    Ok(v) => v,
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        self.post_gateway("get_contact_request.php", &[], json!({}))
                            .await?
                    }
                    Err(err2) => return Err(err2),
                }
            }
            Err(err) => return Err(err),
        };
        Ok(parse_contact_requests(&json, self.base_url()))
    }

    /// Search Chatwork users by name, Chatwork ID, or email address.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/search_contact.php` with `pdata: {"q": query}`.
    pub async fn search_users(&self, query: &str) -> Result<Vec<Account>, ApiError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Err(ApiError::InvalidInput("search query cannot be empty".into()));
        }

        let json = match self
            .post_gateway("search_contact.php", &[], json!({ "q": trimmed }))
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                let extra_query = [("keyword", trimmed.to_string())];
                let legacy_pdata = json!({
                    "keyword": trimmed,
                    "query": trimmed,
                });
                self.post_gateway("search_contact.php", &extra_query, legacy_pdata)
                    .await?
            }
            Err(err) => return Err(err),
        };
        Ok(parse_user_search_results(&json, self.base_url()))
    }

    /// Send a contact request to `account_id` with an optional introductory message.
    /// Returns the created `request_id` if provided by the server.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/request_contact.php` with `pdata: {"a": account_id, "message": msg}`.
    pub async fn send_contact_request(
        &self,
        account_id: u64,
        message: &str,
    ) -> Result<Option<u64>, ApiError> {
        if account_id == 0 {
            return Err(ApiError::InvalidInput("account_id must be non-zero".into()));
        }
        let msg_trimmed = message.trim();
        let pdata_primary = json!({
            "a": account_id,
            "message": msg_trimmed,
        });
        let json = match self
            .post_gateway("request_contact.php", &[], pdata_primary)
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                let query = [("account_id", account_id.to_string())];
                let legacy_pdata = json!({
                    "account_id": account_id,
                    "aid": account_id,
                    "message": msg_trimmed,
                });
                self.post_gateway("add_contact_request.php", &query, legacy_pdata)
                    .await?
            }
            Err(err) => return Err(err),
        };
        let result = json.get("result").unwrap_or(&json);
        let request_id = result
            .as_object()
            .and_then(|o| pick_u64(o, &["request_id", "id", "req_id"]))
            .or_else(|| value_to_u64(result))
            .filter(|&id| id > 0);
        Ok(request_id)
    }

    /// Approve an incoming contact request by `account_or_request_id`.
    /// Returns the newly connected `Contact` profile if included in the response.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/accept_contact_request.php` with `pdata: {"a": account_or_request_id}`.
    pub async fn approve_contact_request(
        &self,
        account_or_request_id: u64,
    ) -> Result<Option<Contact>, ApiError> {
        if account_or_request_id == 0 {
            return Err(ApiError::InvalidInput(
                "account_or_request_id must be non-zero".into(),
            ));
        }
        let json = match self
            .post_gateway(
                "accept_contact_request.php",
                &[],
                json!({ "a": account_or_request_id }),
            )
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                let query = [("request_id", account_or_request_id.to_string())];
                let legacy_pdata = json!({
                    "request_id": account_or_request_id,
                    "id": account_or_request_id,
                });
                self.post_gateway("accept_contact_request.php", &query, legacy_pdata)
                    .await?
            }
            Err(err) => return Err(err),
        };
        let result = json.get("result").unwrap_or(&json);
        let contact = result
            .get("contact")
            .or_else(|| result.get("account"))
            .and_then(|v| parse_account(v, None, self.base_url(), true))
            .or_else(|| parse_account(result, None, self.base_url(), true));
        Ok(contact)
    }

    /// Reject / delete an incoming contact request by `account_or_request_id`.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/reject_contact_request.php?aid={aid}` (`pdata: {}`).
    pub async fn reject_contact_request(&self, account_or_request_id: u64) -> Result<(), ApiError> {
        if account_or_request_id == 0 {
            return Err(ApiError::InvalidInput(
                "account_or_request_id must be non-zero".into(),
            ));
        }
        let query_primary = [("aid", account_or_request_id.to_string())];
        match self
            .post_gateway("reject_contact_request.php", &query_primary, json!({}))
            .await
        {
            Ok(_) => Ok(()),
            Err(err) if is_gateway_fallback_err(&err) => {
                let legacy_query = [("request_id", account_or_request_id.to_string())];
                let legacy_pdata = json!({
                    "request_id": account_or_request_id,
                    "id": account_or_request_id,
                });
                self.post_gateway("delete_contact_request.php", &legacy_query, legacy_pdata)
                    .await?;
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    /// Open or start a Direct Chat room with `account_id`, returning its `room_id`.
    ///
    /// Matches live Chatwork Web `index.js`:
    /// `POST /gateway/request_start_direct_chat.php?aid={aid}&stick=0` (`pdata: {}`) -> `result.room_id`.
    pub async fn start_direct_chat(&self, account_id: u64) -> Result<u64, ApiError> {
        if account_id == 0 {
            return Err(ApiError::InvalidInput("account_id must be non-zero".into()));
        }
        let query = build_start_direct_chat_query(account_id);
        let json = self
            .post_gateway("request_start_direct_chat.php", &query, json!({}))
            .await?;

        parse_started_direct_chat_room_id(&json).ok_or_else(|| {
            ApiError::Parse(
                "request_start_direct_chat.php succeeded but did not return a valid room_id".into(),
            )
        })
    }
}

// ── Schema-Tolerant Parsers & Helpers ────────────────────────────────────────

fn build_account_info_pdata(chunk: &[u64]) -> Value {
    json!({ "aid": chunk })
}

fn build_room_info_query(room_id: u64) -> [(&'static str, String); 2] {
    [
        ("rid", room_id.to_string()),
        ("load_file_version", "2".to_string()),
    ]
}

fn build_create_group_room_fields(
    name: &str,
    description: &str,
    icon_preset: Option<&str>,
    members: &HashMap<u64, RoomRole>,
) -> Vec<(String, String)> {
    let preset = icon_preset
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("group");
    let mut fields = vec![
        ("name".to_string(), name.to_string()),
        ("description".to_string(), description.to_string()),
        ("link_code".to_string(), String::new()),
        ("public".to_string(), "0".to_string()),
        ("add_room_version".to_string(), "2".to_string()),
        ("join_need_accept".to_string(), "0".to_string()),
        ("icon_type".to_string(), "preset".to_string()),
        ("preset".to_string(), preset.to_string()),
    ];
    let mut sorted: Vec<(u64, RoomRole)> = members
        .iter()
        .filter(|(&aid, _)| aid > 0)
        .map(|(&aid, &role)| (aid, role))
        .collect();
    sorted.sort_by_key(|(aid, _)| *aid);
    for (aid, role) in sorted {
        fields.push((format!("role[{aid}]"), role.as_api_str().to_string()));
    }
    fields
}

fn build_update_room_settings_fields(
    room_id: u64,
    req: &UpdateRoomSettingsRequest,
) -> Vec<(String, String)> {
    let mut fields = vec![("room_id".to_string(), room_id.to_string())];
    if let Some(name) = req.name.as_deref() {
        fields.push(("name".to_string(), name.trim().to_string()));
    }
    if let Some(desc) = req.description.as_deref() {
        fields.push(("description".to_string(), desc.to_string()));
    }
    if let Some(icon) = req.icon_preset.as_deref().filter(|s| !s.trim().is_empty()) {
        fields.push(("icon_type".to_string(), "preset".to_string()));
        fields.push(("preset".to_string(), icon.trim().to_string()));
    }
    fields
}

fn build_update_room_members_pdata(role_map: &Map<String, Value>) -> Value {
    json!({ "role": Value::Object(role_map.clone()) })
}

fn build_invitation_link_setting_fields(
    room_id: u64,
    public: bool,
    need_acceptance: bool,
    description: Option<&str>,
    code: Option<&str>,
) -> Vec<(String, String)> {
    vec![
        ("rid".to_string(), room_id.to_string()),
        (
            "link_code".to_string(),
            code.map(str::trim).unwrap_or("").to_string(),
        ),
        (
            "public".to_string(),
            if public { "1" } else { "0" }.to_string(),
        ),
        (
            "public_description".to_string(),
            description.unwrap_or("").to_string(),
        ),
        (
            "join_need_accept".to_string(),
            if need_acceptance { "1" } else { "0" }.to_string(),
        ),
        ("header_delete".to_string(), "0".to_string()),
    ]
}

fn build_start_direct_chat_query(account_id: u64) -> [(&'static str, String); 2] {
    [
        ("aid", account_id.to_string()),
        ("stick", "0".to_string()),
    ]
}

pub fn parse_started_direct_chat_room_id(raw: &Value) -> Option<u64> {
    let result = raw.get("result").unwrap_or(raw);
    if let Some(obj) = result.as_object() {
        if let Some(id) = pick_u64(obj, &["room_id", "rid", "id"]).filter(|&id| id > 0) {
            return Some(id);
        }
        if let Some(room_obj) = obj.get("room").and_then(Value::as_object) {
            if let Some(id) = pick_u64(room_obj, &["room_id", "rid", "id"]).filter(|&id| id > 0) {
                return Some(id);
            }
        }
        if let Some(rd) = obj.get("room_dat").and_then(Value::as_object) {
            for (k, v) in rd {
                if let Some(id) = v
                    .as_object()
                    .and_then(|o| pick_u64(o, &["room_id", "rid", "id"]))
                    .or_else(|| k.parse::<u64>().ok())
                    .filter(|&id| id > 0)
                {
                    return Some(id);
                }
            }
        }
    }
    value_to_u64(result).filter(|&id| id > 0)
}

fn build_invite_link_pdata(
    room_id: u64,
    need_acceptance: bool,
    description: Option<&str>,
    code: Option<&str>,
) -> Value {
    let mut map = Map::new();
    map.insert("room_id".into(), json!(room_id));
    map.insert(
        "need_acceptance".into(),
        json!(if need_acceptance { 1 } else { 0 }),
    );
    if let Some(desc) = description {
        map.insert("description".into(), json!(desc));
    }
    if let Some(c) = code.filter(|s| !s.trim().is_empty()) {
        map.insert("code".into(), json!(c.trim()));
    }
    Value::Object(map)
}

fn split_member_roles(
    members: &HashMap<u64, RoomRole>,
) -> (Vec<u64>, Vec<u64>, Vec<u64>, Map<String, Value>) {
    let mut admin_ids = Vec::new();
    let mut member_ids = Vec::new();
    let mut readonly_ids = Vec::new();
    let mut role_map = Map::new();

    let mut sorted_entries: Vec<(u64, RoomRole)> = members
        .iter()
        .filter(|(&id, _)| id > 0)
        .map(|(&k, &v)| (k, v))
        .collect();
    sorted_entries.sort_by_key(|(id, _)| *id);

    for (aid, role) in sorted_entries {
        role_map.insert(aid.to_string(), json!(role.as_api_str()));
        match role {
            RoomRole::Admin => admin_ids.push(aid),
            RoomRole::Member => member_ids.push(aid),
            RoomRole::Readonly => readonly_ids.push(aid),
        }
    }
    (admin_ids, member_ids, readonly_ids, role_map)
}

fn join_ids(ids: &[u64]) -> String {
    ids.iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn json_value_kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn account_has_profile_fields(acc: &Account) -> bool {
    !acc.name.is_empty()
        || !acc.avatar_image_url.is_empty()
        || !acc.chatwork_id.is_empty()
        || acc.is_deleted
}

fn scan_account_info_container(
    container: &Value,
    base_url: &str,
    map: &mut HashMap<u64, Account>,
    depth: usize,
    allow_flat_and_single: bool,
) {
    if depth > 2 {
        return;
    }

    for key in [
        "account_dat",
        "contact_dat",
        "contacts",
        "contact_list",
        "user_dat",
        "users",
        "accounts",
        "account_list",
        "account_info",
        "member_dat",
        "members",
        "organization_dat",
        "org_dat",
    ] {
        if let Some(val) = container.get(key) {
            let mark_contact = matches!(key, "contact_dat" | "contacts" | "contact_list");
            let before = map.len();
            parse_accounts_into(val, base_url, mark_contact, map);
            if map.len() == before && val.is_object() {
                if let Some(single) = parse_account(val, None, base_url, mark_contact) {
                    if account_has_profile_fields(&single) {
                        map.entry(single.account_id).or_insert(single);
                    }
                }
            }
        }
    }

    if !allow_flat_and_single {
        return;
    }

    if let Some(data) = container.get("data") {
        scan_account_info_container(data, base_url, map, depth + 1, true);
    }

    // Flat `result: [ { ... } ]` or `result: { "<aid>": { ... } }` (only numeric account ID keys
    // so unrelated metadata sub-objects like `"status": { "id": 1 }` are never misread).
    match container {
        Value::Array(_) => {
            parse_accounts_into(container, base_url, false, map);
        }
        Value::Object(obj) => {
            for (k, v) in obj {
                if let Ok(aid) = k.parse::<u64>() {
                    if aid > 0 && v.is_object() {
                        if let Some(acc) = parse_account(v, Some(aid), base_url, false) {
                            map.entry(acc.account_id).or_insert(acc);
                        }
                    }
                }
            }
        }
        _ => {}
    }

    // Direct single-account object `result: { "aid": 123, "nm": "...", ... }`.
    if map.is_empty() && container.is_object() {
        if let Some(single) = parse_account(container, None, base_url, false) {
            if account_has_profile_fields(&single) {
                map.insert(single.account_id, single);
            }
        }
    }
}

/// Parse account profiles from `load_account_info.php` / `get_account_info.php`.
///
/// Handles Chatwork's known account response containers (`result.account_dat`,
/// `result.contact_dat`, `result.accounts`, `result.user_dat`, `result.users`,
/// `result.account_list`, `result.account_info`, nested `result.data`), flat
/// `result: { "<aid>": { ... } }` maps, arrays, and single-account objects.
pub fn parse_account_info_response(raw: &Value, base_url: &str) -> Vec<Account> {
    let result = raw.get("result").unwrap_or(raw);
    let mut map: HashMap<u64, Account> = HashMap::new();

    scan_account_info_container(result, base_url, &mut map, 0, true);
    if map.is_empty() && !std::ptr::eq(raw, result) {
        scan_account_info_container(raw, base_url, &mut map, 0, false);
    }

    let mut out: Vec<Account> = map.into_values().collect();
    out.sort_by_key(|a| a.account_id);
    out
}

/// Merge server-fetched `RoomMember`s with known `fallback_member_ids` / `fallback_roles`
/// (from `init_load`'s `room_dat[rid].m`) and enrich with `known_accounts`.
pub fn merge_room_members_with_fallbacks(
    server_members: Vec<RoomMember>,
    known_accounts: Option<&HashMap<u64, Account>>,
    fallback_member_ids: &[u64],
    fallback_roles: Option<&HashMap<u64, RoomRole>>,
) -> Vec<RoomMember> {
    let mut by_id: HashMap<u64, RoomMember> = HashMap::new();

    for member in server_members {
        if member.account_id > 0 {
            by_id.insert(member.account_id, member);
        }
    }

    if let Some(roles) = fallback_roles {
        for (&aid, &role) in roles {
            if aid == 0 {
                continue;
            }
            by_id.entry(aid).or_insert_with(|| RoomMember {
                account_id: aid,
                role,
                ..Default::default()
            });
        }
    }

    for &aid in fallback_member_ids {
        if aid == 0 {
            continue;
        }
        let role = fallback_roles
            .and_then(|r| r.get(&aid).copied())
            .unwrap_or(RoomRole::Member);
        by_id.entry(aid).or_insert_with(|| RoomMember {
            account_id: aid,
            role,
            ..Default::default()
        });
    }

    let mut members: Vec<RoomMember> = by_id.into_values().collect();
    if let Some(accounts) = known_accounts {
        hydrate_room_members_from_accounts(&mut members, accounts);
    }
    sort_room_members(&mut members);
    members
}

/// Return member account IDs that still lack either a display name or an avatar image URL.
pub fn find_members_needing_hydration(members: &[RoomMember]) -> Vec<u64> {
    let mut seen = HashSet::new();
    members
        .iter()
        .filter(|m| m.account_id > 0 && (m.name.trim().is_empty() || m.avatar_image_url.trim().is_empty()))
        .map(|m| m.account_id)
        .filter(|&id| seen.insert(id))
        .collect()
}

/// Backfill missing `RoomMember` display fields from hydrated `Account` profiles.
pub fn hydrate_room_members_from_accounts(
    members: &mut [RoomMember],
    accounts: &HashMap<u64, Account>,
) {
    for member in members {
        let Some(acc) = accounts.get(&member.account_id) else {
            continue;
        };
        if member.name.trim().is_empty() && !acc.name.trim().is_empty() {
            member.name = acc.name.clone();
        }
        if member.chatwork_id.trim().is_empty() && !acc.chatwork_id.trim().is_empty() {
            member.chatwork_id = acc.chatwork_id.clone();
        }
        if member.organization_name.trim().is_empty() && !acc.organization_name.trim().is_empty() {
            member.organization_name = acc.organization_name.clone();
        }
        if member.department.trim().is_empty() && !acc.department.trim().is_empty() {
            member.department = acc.department.clone();
        }
        if !acc.avatar_image_url.trim().is_empty()
            && (member.avatar_image_url.trim().is_empty()
                || (is_default_user_avatar_url(&member.avatar_image_url)
                    && !is_default_user_avatar_url(&acc.avatar_image_url)))
        {
            member.avatar_image_url = acc.avatar_image_url.clone();
        }
    }
}

const ROLE_BUCKET_KEYS: &[(&str, RoomRole)] = &[
    ("admin", RoomRole::Admin),
    ("admin_ids", RoomRole::Admin),
    ("members_admin_ids", RoomRole::Admin),
    ("member", RoomRole::Member),
    ("member_ids", RoomRole::Member),
    ("members_member_ids", RoomRole::Member),
    ("readonly", RoomRole::Readonly),
    ("readonly_ids", RoomRole::Readonly),
    ("members_readonly_ids", RoomRole::Readonly),
    ("ro", RoomRole::Readonly),
    ("ro_ids", RoomRole::Readonly),
];

fn parse_role_token(raw: &str) -> Option<RoomRole> {
    RoomRole::try_from_str_strict(raw).or_else(|| match raw.trim() {
        "1" => Some(RoomRole::Admin),
        "2" => Some(RoomRole::Member),
        "3" => Some(RoomRole::Readonly),
        _ => None,
    })
}

fn extract_member_obj_role(obj: &Map<String, Value>) -> (RoomRole, bool) {
    for key in ["role", "member_type", "permission", "type"] {
        if let Some(val) = obj.get(key) {
            let s = value_to_string(val);
            if let Some(role) = parse_role_token(&s) {
                return (role, true);
            }
        }
    }
    if let Some(val) = obj.get("r") {
        let s = value_to_string(val);
        if let Some(role) = parse_role_token(&s) {
            return (role, true);
        }
    }
    if pick_bool(obj, &["readonly", "read_only", "is_readonly", "ro"]) == Some(true) {
        return (RoomRole::Readonly, true);
    }
    if pick_bool(obj, &["admin", "is_admin"]) == Some(true) {
        return (RoomRole::Admin, true);
    }
    (RoomRole::Member, false)
}

fn is_role_bucket_key(key: &str) -> bool {
    ROLE_BUCKET_KEYS.iter().any(|(k, _)| *k == key)
}

fn ingest_role_bucket<F>(val: &Value, role: RoomRole, upsert: &mut F)
where
    F: FnMut(u64, RoomRole, bool, Option<&Map<String, Value>>),
{
    match val {
        Value::Array(arr) => {
            for item in arr {
                if let Some(obj) = item.as_object() {
                    if let Some(aid) = pick_u64(obj, &["account_id", "aid", "id", "user_id"]) {
                        upsert(aid, role, true, Some(obj));
                    }
                } else if let Some(aid) = value_to_u64(item) {
                    upsert(aid, role, true, None);
                }
            }
        }
        Value::String(csv) => {
            for part in csv.split(',') {
                if let Ok(aid) = part.trim().parse::<u64>() {
                    upsert(aid, role, true, None);
                }
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                let key_id = k.parse::<u64>().ok();
                if let Some(obj) = v.as_object() {
                    if let Some(aid) =
                        pick_u64(obj, &["account_id", "aid", "id", "user_id"]).or(key_id)
                    {
                        upsert(aid, role, true, Some(obj));
                    }
                } else if let Some(aid) = key_id {
                    if value_to_bool(v) != Some(false) {
                        upsert(aid, role, true, None);
                    }
                }
            }
        }
        _ => {}
    }
}

fn ingest_member_collection<F>(src: &Value, room_key: &str, upsert: &mut F)
where
    F: FnMut(u64, RoomRole, bool, Option<&Map<String, Value>>),
{
    match src {
        Value::Array(arr) => {
            for item in arr {
                if let Some(obj) = item.as_object() {
                    if let Some(aid) = pick_u64(obj, &["account_id", "aid", "id", "user_id"]) {
                        let (role, explicit) = extract_member_obj_role(obj);
                        upsert(aid, role, explicit, Some(obj));
                    }
                } else if let Some(aid) = value_to_u64(item) {
                    upsert(aid, RoomRole::Member, false, None);
                }
            }
        }
        Value::Object(map) => {
            // Handle `{ "<room_id>": { "<aid>": "admin" } }` or `{ "<room_id>": { "admin": [...], "readonly": [...] } }`.
            let inner_map = map
                .get(room_key)
                .and_then(Value::as_object)
                .filter(|nested| {
                    nested
                        .keys()
                        .any(|k| k.parse::<u64>().is_ok() || is_role_bucket_key(k))
                })
                .unwrap_or(map);

            // Split role arrays nested inside `members` / `member_dat` (e.g. `{ admin: [...], member: [...], readonly: [...] }`).
            for &(bucket_key, role) in ROLE_BUCKET_KEYS {
                if let Some(val) = inner_map.get(bucket_key) {
                    ingest_role_bucket(val, role, upsert);
                }
            }

            for (k, v) in inner_map {
                if is_role_bucket_key(k) {
                    continue;
                }
                let key_id = k.parse::<u64>().ok();
                match v {
                    Value::Object(obj) => {
                        let aid = pick_u64(obj, &["account_id", "aid", "id", "user_id"]).or(key_id);
                        if let Some(aid) = aid {
                            let (role, explicit) = extract_member_obj_role(obj);
                            upsert(aid, role, explicit, Some(obj));
                        }
                    }
                    _ => {
                        if let Some(aid) = key_id {
                            let s = value_to_string(v);
                            let (role, explicit) = match parse_role_token(&s) {
                                Some(r) => (r, true),
                                None => (RoomRole::from_str_tolerant(&s), false),
                            };
                            upsert(aid, role, explicit, None);
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

/// Parse room members from `get_room_info.php`, `load_chat.php`, `get_room_member.php`,
/// `load_room_members.php`, or `update_room_member.php`.
///
/// Extracts both member role maps/lists (`member_dat`, `members`, `member_list`, `room_members`,
/// `m`) AND split role arrays (`admin`, `member`, `readonly`, `admin_ids`, `member_ids`,
/// `readonly_ids`, `members_*_ids`) at top-level `result`, `result.room`, and
/// `result.room_dat[room_id]` so `RoomRole::Readonly` is never missed.
pub fn parse_room_members(
    raw: &Value,
    room_id: u64,
    contacts: Option<&HashMap<u64, Account>>,
    base_url: &str,
) -> Vec<RoomMember> {
    let result = raw.get("result").unwrap_or(raw);
    let room_key = room_id.to_string();

    // Candidate containers that may hold member maps, split role arrays, or inline account profiles.
    let mut containers: Vec<&Value> = Vec::with_capacity(6);
    containers.push(result);
    for key in ["room", "room_info", "data"] {
        if let Some(sub) = result.get(key) {
            if sub.is_object() {
                containers.push(sub);
            }
        }
    }
    for rd_key in ["room_dat", "rooms"] {
        if let Some(room_obj) = result.get(rd_key).and_then(|rd| rd.get(&room_key)) {
            if room_obj.is_object() {
                containers.push(room_obj);
            }
        }
    }

    // Collect any inline account profiles returned alongside member roles.
    let mut inline_accounts: HashMap<u64, Account> = HashMap::new();
    for container in &containers {
        for key in [
            "account_dat",
            "contact_dat",
            "user_dat",
            "users",
            "accounts",
            "account_list",
        ] {
            if let Some(val) = container.get(key) {
                parse_accounts_into(val, base_url, false, &mut inline_accounts);
            }
        }
    }

    let mut by_id: HashMap<u64, (RoomMember, bool)> = HashMap::new();

    let mut upsert_member =
        |aid: u64, role: RoomRole, explicit_role: bool, profile_obj: Option<&Map<String, Value>>| {
            if aid == 0 {
                return;
            }
            let inline_acc = profile_obj.and_then(|o| {
                parse_account(&Value::Object(o.clone()), Some(aid), base_url, false)
            });
            let cached_acc = inline_accounts
                .get(&aid)
                .or_else(|| contacts.and_then(|c| c.get(&aid)));

            let pick_field = |inline_val: Option<&str>, cached_val: Option<&str>| -> String {
                if let Some(s) = inline_val.filter(|s| !s.is_empty()) {
                    return s.to_string();
                }
                if let Some(s) = cached_val.filter(|s| !s.is_empty()) {
                    return s.to_string();
                }
                String::new()
            };

            let pick_avatar = |inline_val: Option<&str>, cached_val: Option<&str>| -> String {
                let inline_s = inline_val.map(str::trim).filter(|s| !s.is_empty());
                let cached_s = cached_val.map(str::trim).filter(|s| !s.is_empty());
                match (inline_s, cached_s) {
                    (Some(i), Some(c))
                        if is_default_user_avatar_url(i) && !is_default_user_avatar_url(c) =>
                    {
                        c.to_string()
                    }
                    (Some(i), _) => i.to_string(),
                    (None, Some(c)) => c.to_string(),
                    (None, None) => String::new(),
                }
            };

            let incoming = RoomMember {
                account_id: aid,
                role,
                name: pick_field(
                    inline_acc.as_ref().map(|a| a.name.as_str()),
                    cached_acc.map(|a| a.name.as_str()),
                ),
                chatwork_id: pick_field(
                    inline_acc.as_ref().map(|a| a.chatwork_id.as_str()),
                    cached_acc.map(|a| a.chatwork_id.as_str()),
                ),
                organization_name: pick_field(
                    inline_acc.as_ref().map(|a| a.organization_name.as_str()),
                    cached_acc.map(|a| a.organization_name.as_str()),
                ),
                department: pick_field(
                    inline_acc.as_ref().map(|a| a.department.as_str()),
                    cached_acc.map(|a| a.department.as_str()),
                ),
                avatar_image_url: pick_avatar(
                    inline_acc.as_ref().map(|a| a.avatar_image_url.as_str()),
                    cached_acc.map(|a| a.avatar_image_url.as_str()),
                ),
            };

            by_id
                .entry(aid)
                .and_modify(|(existing, existing_explicit)| {
                    if explicit_role && !*existing_explicit {
                        existing.role = incoming.role;
                        *existing_explicit = true;
                    }
                    if existing.name.is_empty() && !incoming.name.is_empty() {
                        existing.name = incoming.name.clone();
                    }
                    if existing.chatwork_id.is_empty() && !incoming.chatwork_id.is_empty() {
                        existing.chatwork_id = incoming.chatwork_id.clone();
                    }
                    if existing.organization_name.is_empty()
                        && !incoming.organization_name.is_empty()
                    {
                        existing.organization_name = incoming.organization_name.clone();
                    }
                    if existing.department.is_empty() && !incoming.department.is_empty() {
                        existing.department = incoming.department.clone();
                    }
                    if !incoming.avatar_image_url.is_empty()
                        && (existing.avatar_image_url.is_empty()
                            || (is_default_user_avatar_url(&existing.avatar_image_url)
                                && !is_default_user_avatar_url(&incoming.avatar_image_url)))
                    {
                        existing.avatar_image_url = incoming.avatar_image_url.clone();
                    }
                })
                .or_insert((incoming, explicit_role));
        };

    for container in &containers {
        if let Some(obj) = container.as_object() {
            // 1. Explicit split role buckets (`admin`, `member`, `readonly`, `*_ids`).
            for &(bucket_key, role) in ROLE_BUCKET_KEYS {
                if let Some(val) = obj.get(bucket_key) {
                    ingest_role_bucket(val, role, &mut upsert_member);
                }
            }
            // 2. Member role maps / lists (`member_dat`, `members`, `member_list`, `room_members`, `m`).
            for mkey in ["member_dat", "members", "member_list", "room_members", "m"] {
                if let Some(val) = obj.get(mkey) {
                    // In `room_dat[rid]`, `m` can be a scalar mention count rather than a member map.
                    if mkey == "m" && !val.is_object() && !val.is_array() {
                        continue;
                    }
                    ingest_member_collection(val, &room_key, &mut upsert_member);
                }
            }
        }
    }

    if result.is_array() {
        ingest_member_collection(result, &room_key, &mut upsert_member);
    }

    let mut members: Vec<RoomMember> = by_id.into_values().map(|(m, _)| m).collect();
    sort_room_members(&mut members);
    members
}

fn sort_room_members(members: &mut [RoomMember]) {
    let role_rank = |r: RoomRole| match r {
        RoomRole::Admin => 0u8,
        RoomRole::Member => 1u8,
        RoomRole::Readonly => 2u8,
    };
    members.sort_by(|a, b| {
        role_rank(a.role)
            .cmp(&role_rank(b.role))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            .then_with(|| a.account_id.cmp(&b.account_id))
    });
}

fn obj_has_invite_link_fields(obj: &Map<String, Value>) -> bool {
    const INVITE_KEYS: &[&str] = &[
        "code",
        "link_code",
        "invite_code",
        "link",
        "url",
        "invite_url",
        "invite_link_url",
        "ln_url",
        "public",
        "public_description",
        "enabled",
        "invite_link_enabled",
        "ln_on",
        "join_need_accept",
        "need_acceptance",
        "require_approval",
        "approval",
    ];
    INVITE_KEYS.iter().any(|k| obj.contains_key(*k))
}

fn parse_invite_link_from_obj(
    obj: &Map<String, Value>,
    base_url: &str,
    from_dedicated_subobj: bool,
) -> Option<(InviteLinkInfo, bool)> {
    let has_fields = obj_has_invite_link_fields(obj);
    if !has_fields && !from_dedicated_subobj {
        return None;
    }

    let mut code = pick_str(obj, &["link_code", "code", "invite_code"]);
    let mut raw_url = pick_str(obj, &["url", "invite_url", "invite_link_url", "ln_url"]);

    // Chatwork Web's `room_dat[rid].link` can be a bool/int flag (`0`/`1`), a bare slug, or a URL.
    let mut link_flag: Option<bool> = None;
    if let Some(link_val) = obj.get("link") {
        match link_val {
            Value::String(s) => {
                let t = s.trim();
                match t.to_ascii_lowercase().as_str() {
                    "" | "0" | "false" => link_flag = Some(false),
                    "1" | "true" => link_flag = Some(true),
                    _ if t.starts_with("http://")
                        || t.starts_with("https://")
                        || t.starts_with('/') =>
                    {
                        if raw_url.is_empty() {
                            raw_url = t.to_string();
                        }
                    }
                    _ => {
                        if code.is_empty() {
                            code = t.to_string();
                        }
                    }
                }
            }
            _ => {
                link_flag = value_to_bool(link_val);
            }
        }
    }

    let mut url = sanitize_chatwork_url(base_url, &raw_url);
    if url.is_empty() && !code.is_empty() {
        url = format!("{}/g/{}", base_url.trim_end_matches('/'), code);
    }

    let enabled = pick_bool(obj, &["public", "enabled", "invite_link_enabled", "ln_on"])
        .or(link_flag)
        .unwrap_or(!url.is_empty() || !code.is_empty());
    let need_acceptance = pick_bool(
        obj,
        &[
            "join_need_accept",
            "need_acceptance",
            "require_approval",
            "approval",
        ],
    )
    .unwrap_or(false);
    let description = {
        let pub_desc = pick_str(obj, &["public_description"]);
        if !pub_desc.is_empty() {
            pub_desc
        } else if from_dedicated_subobj {
            pick_str(obj, &["description", "desc", "d"])
        } else if has_fields && obj.get("room_id").is_none() && obj.get("n").is_none() {
            pick_str(obj, &["description", "desc", "d"])
        } else {
            String::new()
        }
    };

    Some((
        InviteLinkInfo {
            enabled,
            url,
            code,
            need_acceptance,
            description,
        },
        has_fields || from_dedicated_subobj,
    ))
}

fn parse_invite_link_for_room(
    raw: &Value,
    room_id: Option<u64>,
    base_url: &str,
) -> (InviteLinkInfo, bool) {
    let result = raw.get("result").unwrap_or(raw);

    // 1. Dedicated invite-link sub-objects at top-level `result`.
    for key in ["invite_link", "link", "room_invite_link", "invite_link_dat"] {
        if let Some(obj) = result.get(key).and_then(Value::as_object) {
            if let Some(parsed) = parse_invite_link_from_obj(obj, base_url, true) {
                return parsed;
            }
        }
    }

    // 2. Direct fields on `result`.
    if let Some(obj) = result.as_object() {
        if let Some(parsed) = parse_invite_link_from_obj(obj, base_url, false) {
            return parsed;
        }
    }

    // 3. Nested room objects (`result.room`, `result.room_info`, `result.room_dat[room_id]`).
    let mut room_candidates: Vec<&Value> = Vec::new();
    for key in ["room", "room_info"] {
        if let Some(v) = result.get(key) {
            room_candidates.push(v);
        }
    }
    for rd_key in ["room_dat", "rooms"] {
        if let Some(rd) = result.get(rd_key).and_then(Value::as_object) {
            if let Some(rid) = room_id {
                if let Some(rv) = rd.get(&rid.to_string()) {
                    room_candidates.push(rv);
                }
            } else if rd.len() == 1 {
                if let Some(rv) = rd.values().next() {
                    room_candidates.push(rv);
                }
            }
        }
    }

    for candidate in room_candidates {
        for key in ["invite_link", "link", "room_invite_link"] {
            if let Some(obj) = candidate.get(key).and_then(Value::as_object) {
                if let Some(parsed) = parse_invite_link_from_obj(obj, base_url, true) {
                    return parsed;
                }
            }
        }
        if let Some(obj) = candidate.as_object() {
            if let Some(parsed) = parse_invite_link_from_obj(obj, base_url, false) {
                return parsed;
            }
        }
    }

    (InviteLinkInfo::default(), false)
}

/// Parse invite link details from `get_room_info.php` or `update_invitation_link_setting.php`.
#[allow(dead_code)]
pub fn parse_invite_link(raw: &Value, base_url: &str) -> InviteLinkInfo {
    parse_invite_link_for_room(raw, None, base_url).0
}

/// Parse contacts list from `get_contact_list.php` / `load_contact.php`.
pub fn parse_contacts_response(raw: &Value, base_url: &str) -> Vec<Contact> {
    let result = raw.get("result").unwrap_or(raw);
    let mut map: HashMap<u64, Contact> = HashMap::new();

    for key in ["contact_dat", "contacts", "contact_list", "account_dat"] {
        if let Some(val) = result.get(key) {
            parse_accounts_into(val, base_url, true, &mut map);
        }
    }
    if map.is_empty() && (result.is_array() || result.is_object()) {
        parse_accounts_into(result, base_url, true, &mut map);
    }

    let mut contacts: Vec<Contact> = map.into_values().collect();
    contacts.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.account_id.cmp(&b.account_id))
    });
    contacts
}

/// Parse user search hits from `search_contact.php`.
pub fn parse_user_search_results(raw: &Value, base_url: &str) -> Vec<Account> {
    let result = raw.get("result").unwrap_or(raw);
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    let source = result
        .get("users")
        .or_else(|| result.get("contact_list"))
        .or_else(|| result.get("account_list"))
        .or_else(|| result.get("account_dat"))
        .or_else(|| result.get("items"))
        .unwrap_or(result);

    match source {
        Value::Array(arr) => {
            for item in arr {
                if let Some(acc) = parse_account(item, None, base_url, false) {
                    if seen.insert(acc.account_id) {
                        out.push(acc);
                    }
                }
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                if let Some(acc) = parse_account(v, k.parse::<u64>().ok(), base_url, false) {
                    if seen.insert(acc.account_id) {
                        out.push(acc);
                    }
                }
            }
        }
        _ => {}
    }

    out
}

/// Parse incoming (`request_dat`) and outgoing (`myrequest_dat`) contact requests from `get_contact_list.php`.
pub fn parse_contact_requests(raw: &Value, base_url: &str) -> Vec<ContactRequest> {
    let result = raw.get("result").unwrap_or(raw);
    let mut seen: HashSet<(bool, u64)> = HashSet::new();
    let mut out = Vec::new();

    let mut parse_list = |val: &Value, default_incoming: bool| {
        let mut ingest = |fallback_id: Option<u64>, item: &Value| {
            let Some(obj) = item.as_object() else {
                return;
            };
            let account_id =
                pick_u64(obj, &["account_id", "aid", "from_account_id", "user_id", "a"])
                    .or(fallback_id)
                    .unwrap_or(0);
            let request_id = pick_u64(obj, &["request_id", "req_id", "id"])
                .or(fallback_id)
                .or((account_id > 0).then_some(account_id))
                .unwrap_or(0);
            let is_incoming =
                pick_bool(obj, &["is_incoming", "incoming"]).unwrap_or(default_incoming);
            if request_id == 0 || !seen.insert((is_incoming, request_id)) {
                return;
            }
            let raw_avatar = pick_str(
                obj,
                &["avatar_image_url", "av", "avatar", "avatar_url", "icon_path"],
            );
            out.push(ContactRequest {
                request_id,
                account_id,
                name: pick_str(obj, &["name", "nm", "nickname", "display_name"]),
                chatwork_id: pick_str(obj, &["chatwork_id", "cwid", "cw_id"]),
                organization_name: pick_str(obj, &["organization_name", "onm", "org_name"]),
                department: pick_str(obj, &["department", "dp", "dept"]),
                avatar_image_url: resolve_chatwork_asset_url(base_url, &raw_avatar),
                message: pick_str(obj, &["message", "msg", "body"]),
                is_incoming,
            });
        };

        match val {
            Value::Array(arr) => {
                for item in arr {
                    ingest(None, item);
                }
            }
            Value::Object(map) => {
                for (k, v) in map {
                    ingest(k.parse::<u64>().ok(), v);
                }
            }
            _ => {}
        }
    };

    let mut found_specific = false;
    for key in [
        "request_dat",
        "incoming_requests",
        "incoming",
        "received",
        "requests",
    ] {
        if let Some(val) = result.get(key) {
            parse_list(val, true);
            found_specific = true;
        }
    }
    for key in ["myrequest_dat", "outgoing_requests", "outgoing", "sent"] {
        if let Some(val) = result.get(key) {
            parse_list(val, false);
            found_specific = true;
        }
    }
    if !found_specific && result.is_array() {
        parse_list(result, true);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_room_members_enriches_compact_role_map_and_sorts_by_role() {
        let mut contacts = HashMap::new();
        contacts.insert(
            10,
            Account {
                account_id: 10,
                name: "Zoe".into(),
                avatar_image_url: "https://appdata.chatwork.com/avatar/10.png".into(),
                ..Default::default()
            },
        );
        contacts.insert(
            20,
            Account {
                account_id: 20,
                name: "An".into(),
                organization_name: "THK".into(),
                ..Default::default()
            },
        );

        let payload = json!({
            "status": { "success": true },
            "result": {
                "member_dat": {
                    "30": "readonly",
                    "10": "member",
                    "20": "admin"
                },
                "account_dat": {
                    "30": { "aid": 30, "nm": "Guest User", "av": "avatar/30.png" }
                }
            }
        });

        let members = parse_room_members(&payload, 5001, Some(&contacts), "https://www.chatwork.com");
        assert_eq!(members.len(), 3);
        assert_eq!(members[0].account_id, 20);
        assert_eq!(members[0].role, RoomRole::Admin);
        assert_eq!(members[0].name, "An");
        assert_eq!(members[1].account_id, 10);
        assert_eq!(members[1].role, RoomRole::Member);
        assert_eq!(members[1].name, "Zoe");
        assert_eq!(members[2].account_id, 30);
        assert_eq!(members[2].role, RoomRole::Readonly);
        assert_eq!(members[2].name, "Guest User");
        assert_eq!(
            members[2].avatar_image_url,
            "https://appdata.chatwork.com/avatar/30.png"
        );
    }

    #[test]
    fn parse_invite_link_derives_url_from_code_and_blocks_untrusted_hosts() {
        let with_code = json!({
            "result": {
                "public": true,
                "code": "thk-team-invite",
                "need_acceptance": 1,
                "description": "Engineering room"
            }
        });
        let parsed = parse_invite_link(&with_code, "https://www.chatwork.com");
        assert!(parsed.enabled);
        assert_eq!(parsed.url, "https://www.chatwork.com/g/thk-team-invite");
        assert!(parsed.need_acceptance);
        assert_eq!(parsed.description, "Engineering room");

        let spoofed = json!({
            "result": {
                "url": "https://evil.example/g/phish",
                "code": "safe123"
            }
        });
        let safe = parse_invite_link(&spoofed, "https://www.chatwork.com");
        assert_eq!(safe.url, "https://www.chatwork.com/g/safe123");
    }

    #[test]
    fn parse_contact_requests_and_user_search_handles_mixed_ids() {
        let req_payload = json!({
            "result": {
                "incoming_requests": [
                    {
                        "request_id": "9001",
                        "aid": 444,
                        "nm": "Minh",
                        "cwid": "minh_thk",
                        "onm": "THK",
                        "av": "avatar/444.png",
                        "msg": "Hi from THK!"
                    }
                ]
            }
        });
        let reqs = parse_contact_requests(&req_payload, "https://www.chatwork.com");
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].request_id, 9001);
        assert_eq!(reqs[0].account_id, 444);
        assert!(reqs[0].is_incoming);
        assert_eq!(reqs[0].message, "Hi from THK!");

        let search_payload = json!({
            "result": {
                "users": [
                    { "account_id": "555", "name": "Linh", "chatwork_id": "linh_dev" },
                    { "account_id": 555, "name": "Linh duplicate" }
                ]
            }
        });
        let users = parse_user_search_results(&search_payload, "https://www.chatwork.com");
        assert_eq!(users.len(), 1);
        assert_eq!(users[0].account_id, 555);
        assert_eq!(users[0].name, "Linh");
    }

    #[test]
    fn split_member_roles_partitions_deterministically() {
        let mut map = HashMap::new();
        map.insert(3, RoomRole::Readonly);
        map.insert(1, RoomRole::Admin);
        map.insert(2, RoomRole::Member);
        map.insert(4, RoomRole::Admin);

        let (admins, members, readonly, json_map) = split_member_roles(&map);
        assert_eq!(admins, vec![1, 4]);
        assert_eq!(members, vec![2]);
        assert_eq!(readonly, vec![3]);
        assert_eq!(json_map.get("1"), Some(&json!("admin")));
        assert_eq!(json_map.get("2"), Some(&json!("member")));
        assert_eq!(json_map.get("3"), Some(&json!("readonly")));
    }

    #[test]
    fn parse_account_info_response_handles_account_dat_users_and_direct_map() {
        let payload = json!({
            "status": { "success": true },
            "result": {
                "account_dat": {
                    "3003": {
                        "aid": "3003",
                        "nm": "Nguyen Van C",
                        "cwid": "nguyenvanc",
                        "onm": "THK HN",
                        "dp": "Mobile",
                        "av": "3003.rsz.png"
                    },
                    "1001": {
                        "account_id": 1001,
                        "name": "Binh",
                        "avatar_image_url": "avatar/1001.png"
                    }
                }
            }
        });
        let accounts = parse_account_info_response(&payload, "https://www.chatwork.com");
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].account_id, 1001);
        assert_eq!(accounts[0].name, "Binh");
        assert_eq!(accounts[1].account_id, 3003);
        assert_eq!(accounts[1].name, "Nguyen Van C");
        assert_eq!(accounts[1].chatwork_id, "nguyenvanc");
        assert_eq!(accounts[1].organization_name, "THK HN");
        assert_eq!(accounts[1].department, "Mobile");
        assert!(accounts[1].avatar_image_url.contains("3003.rsz.png"));

        // Direct `{ "<aid>": { ... } }` inside `result`
        let direct = json!({
            "result": {
                "4004": { "nm": "Tran D", "av": "ico_default_blue.png" }
            }
        });
        let direct_accounts = parse_account_info_response(&direct, "https://www.chatwork.com");
        assert_eq!(direct_accounts.len(), 1);
        assert_eq!(direct_accounts[0].account_id, 4004);
        assert_eq!(direct_accounts[0].name, "Tran D");
    }

    #[test]
    fn merge_room_members_with_fallbacks_preserves_roles_and_hydrates_missing_profiles() {
        let mut fallback_roles = HashMap::new();
        fallback_roles.insert(10, RoomRole::Admin);
        fallback_roles.insert(20, RoomRole::Member);
        fallback_roles.insert(30, RoomRole::Readonly);

        let mut known = HashMap::new();
        known.insert(
            10,
            Account {
                account_id: 10,
                name: "Admin A".into(),
                avatar_image_url: "https://appdata.chatwork.com/avatar/10.png".into(),
                ..Default::default()
            },
        );

        let mut members = merge_room_members_with_fallbacks(
            Vec::new(),
            Some(&known),
            &[10, 20, 30],
            Some(&fallback_roles),
        );
        assert_eq!(members.len(), 3);
        assert_eq!(members[0].account_id, 10);
        assert_eq!(members[0].role, RoomRole::Admin);
        assert_eq!(members[0].name, "Admin A");

        // Members 20 and 30 lack names/avatars and must be flagged for `load_account_info`.
        let missing = find_members_needing_hydration(&members);
        assert_eq!(missing, vec![20, 30]);

        let mut hydrated = HashMap::new();
        hydrated.insert(
            20,
            Account {
                account_id: 20,
                name: "Member B".into(),
                chatwork_id: "member_b".into(),
                avatar_image_url: "https://appdata.chatwork.com/avatar/20.png".into(),
                ..Default::default()
            },
        );
        hydrated.insert(
            30,
            Account {
                account_id: 30,
                name: "Viewer C".into(),
                avatar_image_url: "https://appdata.chatwork.com/avatar/30.png".into(),
                ..Default::default()
            },
        );
        hydrate_room_members_from_accounts(&mut members, &hydrated);
        assert!(find_members_needing_hydration(&members).is_empty());
        assert_eq!(
            members.iter().find(|m| m.account_id == 20).unwrap().name,
            "Member B"
        );
    }

    #[tokio::test]
    async fn load_account_info_empty_or_zero_ids_short_circuits_without_network() {
        let bundle = crate::session::SessionBundle::new(
            "https://www.chatwork.com",
            1001,
            "tok_12345678",
            "en",
            Vec::new(),
        );
        let client = ChatworkClient::from_session(&bundle).unwrap();
        let res = client.load_account_info(&[0, 0]).await.unwrap();
        assert!(res.is_empty());
        assert_eq!(client.get_account_profile(0).await.unwrap(), None);
    }

    #[test]
    fn parse_room_members_handles_split_admin_member_readonly_arrays() {
        let mut contacts = HashMap::new();
        contacts.insert(
            999,
            Account {
                account_id: 999,
                name: "Me (Viewer)".into(),
                avatar_image_url: "https://appdata.chatwork.com/avatar/999.png".into(),
                ..Default::default()
            },
        );

        // Top-level `admin` / `member` / `readonly` arrays (typical `get_room_info.php` response).
        let top_level = json!({
            "status": { "success": true },
            "result": {
                "admin": [101, "102"],
                "member": [201],
                "readonly": [999, { "account_id": 301, "name": "External Auditor", "av": "301.rsz.png" }],
                "account_dat": {
                    "101": { "aid": 101, "nm": "Room Owner" }
                }
            }
        });
        let members = parse_room_members(&top_level, 8001, Some(&contacts), "https://www.chatwork.com");
        assert_eq!(members.len(), 5);
        assert_eq!(members.iter().find(|m| m.account_id == 101).unwrap().role, RoomRole::Admin);
        assert_eq!(members.iter().find(|m| m.account_id == 101).unwrap().name, "Room Owner");
        assert_eq!(members.iter().find(|m| m.account_id == 102).unwrap().role, RoomRole::Admin);
        assert_eq!(members.iter().find(|m| m.account_id == 201).unwrap().role, RoomRole::Member);
        let me = members.iter().find(|m| m.account_id == 999).unwrap();
        assert_eq!(me.role, RoomRole::Readonly);
        assert_eq!(me.name, "Me (Viewer)");
        let ext = members.iter().find(|m| m.account_id == 301).unwrap();
        assert_eq!(ext.role, RoomRole::Readonly);
        assert_eq!(ext.name, "External Auditor");
        assert!(ext.avatar_image_url.contains("301.rsz.png"));

        // Nested inside `room_dat[room_id]` with numeric `m` (mention_num) + split arrays.
        let nested_room = json!({
            "result": {
                "room_dat": {
                    "8002": {
                        "m": 4,
                        "admin": [10],
                        "member": [20],
                        "readonly": [999]
                    }
                }
            }
        });
        let nested_members = parse_room_members(&nested_room, 8002, Some(&contacts), "https://www.chatwork.com");
        assert_eq!(nested_members.len(), 3);
        assert_eq!(nested_members.iter().find(|m| m.account_id == 999).unwrap().role, RoomRole::Readonly);

        // Nested inside `members: { admin: [...], member: [...], readonly: [...] }` + untyped `member_list`.
        let nested_members_obj = json!({
            "result": {
                "member_list": [10, 20, 999],
                "members": {
                    "admin": [10],
                    "member": [20],
                    "readonly": [999]
                }
            }
        });
        let resolved = parse_room_members(&nested_members_obj, 8003, Some(&contacts), "https://www.chatwork.com");
        assert_eq!(resolved.iter().find(|m| m.account_id == 10).unwrap().role, RoomRole::Admin);
        assert_eq!(resolved.iter().find(|m| m.account_id == 999).unwrap().role, RoomRole::Readonly);

        // Server `Readonly` role overrides stale fallback `Member` role in `merge_room_members_with_fallbacks`.
        let mut stale_fallback = HashMap::new();
        stale_fallback.insert(999, RoomRole::Member);
        let merged = merge_room_members_with_fallbacks(
            nested_members,
            Some(&contacts),
            &[10, 20, 999],
            Some(&stale_fallback),
        );
        assert_eq!(merged.iter().find(|m| m.account_id == 999).unwrap().role, RoomRole::Readonly);
    }

    #[test]
    fn parse_account_info_response_handles_contact_dat_accounts_and_flat_with_meta_keys() {
        let contact_dat = json!({
            "result": {
                "contact_dat": {
                    "5001": { "nm": "Contact User", "cwid": "contact_u", "av": "5001.rsz.png" }
                }
            }
        });
        let parsed = parse_account_info_response(&contact_dat, "https://www.chatwork.com");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].account_id, 5001);
        assert_eq!(parsed[0].name, "Contact User");
        assert!(parsed[0].is_contact);

        let accounts_arr = json!({
            "result": {
                "accounts": [
                    { "account_id": 6001, "name": "Array User", "avatar_image_url": "avatar/6001.png" }
                ]
            }
        });
        let parsed_arr = parse_account_info_response(&accounts_arr, "https://www.chatwork.com");
        assert_eq!(parsed_arr.len(), 1);
        assert_eq!(parsed_arr[0].account_id, 6001);
        assert_eq!(parsed_arr[0].name, "Array User");

        // Flat map with an unrelated scalar `id` metadata key must still parse all `<aid>` entries.
        let flat_with_meta = json!({
            "result": {
                "id": 999999,
                "7001": { "nm": "Flat Alice", "av": "7001.rsz.png" },
                "7002": { "nm": "Flat Bob", "av": "7002.rsz.png" }
            }
        });
        let parsed_flat = parse_account_info_response(&flat_with_meta, "https://www.chatwork.com");
        assert_eq!(parsed_flat.len(), 2);
        assert_eq!(parsed_flat[0].account_id, 7001);
        assert_eq!(parsed_flat[1].account_id, 7002);

        // Empty status-only object must NOT synthesize a bogus account.
        let empty_stub = json!({ "result": { "id": 1 } });
        assert!(parse_account_info_response(&empty_stub, "https://www.chatwork.com").is_empty());

        // Full `get_account_info.php?get_private_data=1` member profile payload
        let full_profile = json!({
            "status": { "success": true },
            "result": {
                "account_dat": {
                    "100001": {
                        "aid": 100001,
                        "gid": 8800,
                        "name": "Alice Nguyen",
                        "cwid": "alice_thk",
                        "onm": "THK Holdings",
                        "dp": "Core Platform",
                        "title": "Senior Rust Engineer",
                        "url": "https://example.com/alice",
                        "intro": "Building THK-Chat native client",
                        "mail": "alice@example.com",
                        "av": "avatar/100001.rsz.png",
                        "rid": 400005555
                    }
                }
            }
        });
        let profs = parse_account_info_response(&full_profile, "https://www.chatwork.com");
        assert_eq!(profs.len(), 1);
        let p = &profs[0];
        assert_eq!(p.account_id, 100001);
        assert_eq!(p.organization_id, 8800);
        assert_eq!(p.name, "Alice Nguyen");
        assert_eq!(p.chatwork_id, "alice_thk");
        assert_eq!(p.organization_name, "THK Holdings");
        assert_eq!(p.department, "Core Platform");
        assert_eq!(p.title, "Senior Rust Engineer");
        assert_eq!(p.url, "https://example.com/alice");
        assert_eq!(p.introduction, "Building THK-Chat native client");
        assert_eq!(p.mail, "alice@example.com");
        assert_eq!(p.room_id, Some(400005555));
        assert_eq!(
            p.avatar_image_url,
            "https://appdata.chatwork.com/avatar/100001.rsz.png"
        );
    }

    #[test]
    fn invite_link_fallback_returns_graceful_default_and_parses_room_info_shapes() {
        // Fallback error classification: gateway / 400 / 404 / 405 / Parse degrade gracefully,
        // while SessionExpired / RateLimited / Network / 500 remain fatal.
        assert!(is_invite_probe_fallback_err(&ApiError::GatewayError {
            code: "404".into(),
            message: "unknown command".into(),
        }));
        assert!(is_invite_probe_fallback_err(&ApiError::HttpStatus {
            status: 404,
            body: String::new(),
        }));
        assert!(is_invite_probe_fallback_err(&ApiError::Parse(
            "empty body".into()
        )));
        assert!(!is_invite_probe_fallback_err(&ApiError::SessionExpired(
            "expired".into()
        )));
        assert!(!is_invite_probe_fallback_err(&ApiError::RateLimited {
            retry_after_secs: 5
        }));
        assert!(!is_invite_probe_fallback_err(&ApiError::Network(
            "timeout".into()
        )));
        assert!(!is_invite_probe_fallback_err(&ApiError::HttpStatus {
            status: 500,
            body: String::new(),
        }));

        // When all probes fail with fallback errors, `get_invite_link` returns disabled default.
        let fallback_default = resolve_invite_link_fallback_result(None, None).unwrap();
        assert_eq!(fallback_default, InviteLinkInfo::default());
        assert!(!fallback_default.enabled);
        assert!(fallback_default.url.is_empty());

        // Fatal errors still propagate.
        let fatal = resolve_invite_link_fallback_result(
            None,
            Some(ApiError::SessionExpired("login required".into())),
        );
        assert!(matches!(fatal, Err(ApiError::SessionExpired(_))));

        // Nested `room_dat[room_id]` from `load_room_info.php` / `get_room_info.php`.
        let room_info = json!({
            "status": { "success": true },
            "result": {
                "room_dat": {
                    "5001": {
                        "n": "Engineering",
                        "ln_on": 1,
                        "ln_url": "https://www.chatwork.com/g/eng-room-2026",
                        "need_acceptance": 1
                    }
                }
            }
        });
        let (parsed, has_fields) =
            parse_invite_link_for_room(&room_info, Some(5001), "https://www.chatwork.com");
        assert!(has_fields);
        assert!(parsed.enabled);
        assert_eq!(parsed.url, "https://www.chatwork.com/g/eng-room-2026");
        assert!(parsed.need_acceptance);

        // Room info without invite fields must NOT misread room `d` description as invite info.
        let room_without_invite = json!({
            "result": {
                "room_dat": {
                    "5002": {
                        "n": "General",
                        "d": "Room description only"
                    }
                }
            }
        });
        let (absent, has_absent_fields) = parse_invite_link_for_room(
            &room_without_invite,
            Some(5002),
            "https://www.chatwork.com",
        );
        assert!(!has_absent_fields);
        assert_eq!(absent, InviteLinkInfo::default());
    }

    #[test]
    fn live_chatwork_web_room_invite_contact_and_dm_builders_and_parsers_match_index_js() {
        // Account info & room info queries
        assert_eq!(build_account_info_pdata(&[10, 20]), json!({ "aid": [10, 20] }));
        assert_eq!(
            build_room_info_query(5001),
            [("rid", "5001".into()), ("load_file_version", "2".into())]
        );

        // Multipart FormData for `add_room.php`
        let mut members = HashMap::new();
        members.insert(1001, RoomRole::Admin);
        members.insert(2002, RoomRole::Member);
        members.insert(3003, RoomRole::Readonly);
        let add_fields = build_create_group_room_fields("Project X", "Specs", None, &members);
        assert!(add_fields.contains(&("name".into(), "Project X".into())));
        assert!(add_fields.contains(&("add_room_version".into(), "2".into())));
        assert!(add_fields.contains(&("icon_type".into(), "preset".into())));
        assert!(add_fields.contains(&("preset".into(), "group".into())));
        assert!(add_fields.contains(&("role[1001]".into(), "admin".into())));
        assert!(add_fields.contains(&("role[2002]".into(), "member".into())));
        assert!(add_fields.contains(&("role[3003]".into(), "readonly".into())));

        // Multipart FormData for `update_room.php` & role-map `pdata`
        let upd_req = UpdateRoomSettingsRequest {
            name: Some("Renamed".into()),
            description: Some("New desc".into()),
            icon_preset: Some("project".into()),
        };
        let upd_fields = build_update_room_settings_fields(5001, &upd_req);
        assert!(upd_fields.contains(&("room_id".into(), "5001".into())));
        assert!(upd_fields.contains(&("name".into(), "Renamed".into())));
        assert!(upd_fields.contains(&("icon_type".into(), "preset".into())));
        assert!(upd_fields.contains(&("preset".into(), "project".into())));

        let (_, _, _, role_map) = split_member_roles(&members);
        assert_eq!(
            build_update_room_members_pdata(&role_map),
            json!({ "role": { "1001": "admin", "2002": "member", "3003": "readonly" } })
        );

        // Invite link `update_invitation_link_setting.php` fields + live `get_room_info.php` parsing
        let inv_fields = build_invitation_link_setting_fields(
            5001,
            true,
            true,
            Some("Join team"),
            Some("thk-2026"),
        );
        assert!(inv_fields.contains(&("rid".into(), "5001".into())));
        assert!(inv_fields.contains(&("link_code".into(), "thk-2026".into())));
        assert!(inv_fields.contains(&("public".into(), "1".into())));
        assert!(inv_fields.contains(&("public_description".into(), "Join team".into())));
        assert!(inv_fields.contains(&("join_need_accept".into(), "1".into())));
        assert!(inv_fields.contains(&("header_delete".into(), "0".into())));

        let live_room_info = json!({
            "result": {
                "room_dat": {
                    "5001": {
                        "n": "Team",
                        "d": "Room description",
                        "link": 1,
                        "link_code": "thk-2026",
                        "public": 1,
                        "public_description": "Join team",
                        "join_need_accept": 1
                    }
                }
            }
        });
        let (inv, has_inv) =
            parse_invite_link_for_room(&live_room_info, Some(5001), "https://www.chatwork.com");
        assert!(has_inv);
        assert!(inv.enabled);
        assert_eq!(inv.code, "thk-2026");
        assert_eq!(inv.url, "https://www.chatwork.com/g/thk-2026");
        assert!(inv.need_acceptance);
        assert_eq!(inv.description, "Join team");

        // `get_contact_list.php` `request_dat` + `myrequest_dat`
        let contact_list = json!({
            "result": {
                "request_dat": {
                    "444": { "nm": "Incoming Alice", "msg": "Hello" }
                },
                "myrequest_dat": {
                    "555": { "aid": 555, "nm": "Outgoing Bob", "msg": "Let's connect" }
                }
            }
        });
        let reqs = parse_contact_requests(&contact_list, "https://www.chatwork.com");
        assert_eq!(reqs.len(), 2);
        let inc = reqs.iter().find(|r| r.account_id == 444).unwrap();
        assert!(inc.is_incoming);
        assert_eq!(inc.request_id, 444);
        let out = reqs.iter().find(|r| r.account_id == 555).unwrap();
        assert!(!out.is_incoming);
        assert_eq!(out.request_id, 555);

        // `request_start_direct_chat.php` query + room_id parsing
        assert_eq!(
            build_start_direct_chat_query(777),
            [("aid", "777".into()), ("stick", "0".into())]
        );
        assert_eq!(
            parse_started_direct_chat_room_id(&json!({ "result": { "room_id": 99001 } })),
            Some(99001)
        );
        assert_eq!(
            parse_started_direct_chat_room_id(&json!({ "result": { "room_dat": { "99002": {} } } })),
            Some(99002)
        );
    }
}
