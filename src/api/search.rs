//! Chatwork message search endpoint (global across all rooms or room-scoped).
//!
//! Synchronized 1:1 with live Chatwork Web `index.js` (`CLIENT_VER = "1.80a"`):
//! - `ChatworkClient::search_messages`: Probe #0 `POST /gateway/search_message.php` with
//!   `pdata: {"room_id": rid_or_0, "opt": {"q": query, ...optional aid}}` + `search_chat.php`/`search.php` fallbacks
//! - `SearchResponse` and schema-tolerant `parse_search_results`

use crate::api::models::{pick_bool, pick_i64, pick_str, pick_u64, SearchResult};
use crate::api::{ApiError, ChatworkClient};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashSet;

/// Paginated search response returned by `ChatworkClient::search_messages`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
    pub total_count: usize,
    pub has_more: bool,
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

impl ChatworkClient {
    /// Search messages globally (`room_id = None`) or within a single room (`room_id = Some(rid)`).
    ///
    /// Optionally filters results by sender `account_id` and supports 1-based pagination (`page`).
    pub async fn search_messages(
        &self,
        query: &str,
        room_id: Option<u64>,
        account_id: Option<u64>,
        page: u32,
    ) -> Result<SearchResponse, ApiError> {
        let keyword = query.trim();
        if keyword.is_empty() {
            return Err(ApiError::InvalidInput("search query cannot be empty".into()));
        }

        let effective_page = page.max(1);
        let pdata_primary = build_search_message_pdata(keyword, room_id, account_id, effective_page);

        let json = match self
            .post_gateway_with_headers(
                "search_message.php",
                &[],
                pdata_primary,
                &[("x-cw-task-edit-multi-enabled", "true")],
            )
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                let mut pdata = Map::new();
                pdata.insert("keyword".into(), json!(keyword));
                pdata.insert("q".into(), json!(keyword));
                pdata.insert("page".into(), json!(effective_page));
                pdata.insert("room_id".into(), json!(room_id.unwrap_or(0)));
                if let Some(aid) = account_id.filter(|&id| id > 0) {
                    pdata.insert("account_id".into(), json!(aid));
                    pdata.insert("aid".into(), json!(aid));
                }

                let mut extra_query = vec![
                    ("keyword", keyword.to_string()),
                    ("page", effective_page.to_string()),
                    ("room_id", room_id.unwrap_or(0).to_string()),
                ];
                if let Some(aid) = account_id.filter(|&id| id > 0) {
                    extra_query.push(("account_id", aid.to_string()));
                }

                let payload = Value::Object(pdata);
                match self
                    .post_gateway("search_chat.php", &extra_query, payload.clone())
                    .await
                {
                    Ok(v) => v,
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        self.post_gateway("search.php", &extra_query, payload)
                            .await?
                    }
                    Err(err2) => return Err(err2),
                }
            }
            Err(err) => return Err(err),
        };

        let mut resp = parse_search_results(&json, room_id);

        // Apply client-side filter safety net in case server returned broader matches.
        if let Some(rid) = room_id.filter(|&id| id > 0) {
            resp.results.retain(|hit| hit.room_id == rid);
        }
        if let Some(aid) = account_id.filter(|&id| id > 0) {
            resp.results.retain(|hit| hit.account_id == aid);
        }
        if resp.total_count < resp.results.len() {
            resp.total_count = resp.results.len();
        }
        Ok(resp)
    }
}

fn build_search_message_pdata(
    keyword: &str,
    room_id: Option<u64>,
    account_id: Option<u64>,
    page: u32,
) -> Value {
    let mut opt = Map::new();
    opt.insert("q".into(), json!(keyword));
    if let Some(aid) = account_id.filter(|&id| id > 0) {
        opt.insert("aid".into(), json!(aid));
    }
    if page > 1 {
        opt.insert("page".into(), json!(page));
    }
    json!({
        "room_id": room_id.unwrap_or(0),
        "opt": Value::Object(opt),
    })
}

/// Parse search results from `/gateway/search_message.php` / `/gateway/search_chat.php`.
pub fn parse_search_results(raw: &Value, fallback_room_id: Option<u64>) -> SearchResponse {
    let result = raw.get("result").unwrap_or(raw);
    let mut results = Vec::new();
    let mut seen: HashSet<(u64, String)> = HashSet::new();

    let mut ingest_entry = |item: &Value, room_hint: Option<u64>, msg_hint: Option<&str>| {
        let Some(obj) = item.as_object() else {
            return;
        };
        let room_id = pick_u64(obj, &["room_id", "rid"]).or(room_hint).unwrap_or(0);
        let message_id = {
            let found = pick_str(obj, &["message_id", "chat_id", "mid", "id"]);
            if !found.is_empty() {
                found
            } else if let Some(hint) = msg_hint {
                hint.to_string()
            } else {
                String::new()
            }
        };
        if room_id == 0 || message_id.is_empty() || !seen.insert((room_id, message_id.clone())) {
            return;
        }
        let account_id = pick_u64(obj, &["account_id", "aid", "sender_id", "from_id"]).unwrap_or(0);
        let body = pick_str(obj, &["body", "msg", "message", "text"]);
        let send_time = pick_i64(obj, &["send_time", "tm", "timestamp", "time"]).unwrap_or(0);
        let highlight = {
            let h = pick_str(obj, &["highlight", "snippet", "matched_text"]);
            if h.is_empty() { None } else { Some(h) }
        };

        results.push(SearchResult {
            room_id,
            message_id,
            account_id,
            body,
            send_time,
            highlight,
        });
    };

    // 1. Direct list/map keys (`msg_dat` is live Chatwork Web `search_message.php`'s primary key!)
    for key in [
        "msg_dat",
        "search_results",
        "search_result",
        "chat_list",
        "message_list",
        "messages",
        "items",
        "hits",
        "list",
    ] {
        if let Some(list) = result.get(key) {
            match list {
                Value::Array(arr) => {
                    for item in arr {
                        ingest_entry(item, fallback_room_id, None);
                    }
                }
                Value::Object(map) => {
                    for (k, item) in map {
                        ingest_entry(item, fallback_room_id, Some(k.as_str()));
                    }
                }
                _ => {}
            }
        }
    }

    // 2. Room-grouped results (`room_dat: { "<rid>": { "chat_list": [...] } }`)
    if let Some(room_dat) = result
        .get("room_dat")
        .or_else(|| result.get("rooms"))
        .and_then(Value::as_object)
    {
        for (rid_str, rval) in room_dat {
            let rid = rid_str.parse::<u64>().ok().or(fallback_room_id);
            if let Some(chat_list) = rval
                .get("chat_list")
                .or_else(|| rval.get("messages"))
                .or_else(|| rval.get("hits"))
            {
                match chat_list {
                    Value::Array(arr) => {
                        for item in arr {
                            ingest_entry(item, rid, None);
                        }
                    }
                    Value::Object(map) => {
                        for (k, item) in map {
                            ingest_entry(item, rid, Some(k.as_str()));
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // 3. Top-level array directly in `result`
    if let Some(arr) = result.as_array() {
        for item in arr {
            ingest_entry(item, fallback_room_id, None);
        }
    }

    // Sort newest first, breaking ties by numeric message ID descending.
    results.sort_by(|a, b| {
        b.send_time.cmp(&a.send_time).then_with(|| {
            let aid = a.message_id.parse::<u64>().unwrap_or(0);
            let bid = b.message_id.parse::<u64>().unwrap_or(0);
            bid.cmp(&aid)
        })
    });

    let max_results = result
        .as_object()
        .and_then(|o| pick_u64(o, &["max_results"]))
        .map(|n| n as usize);

    let total_count = result
        .as_object()
        .and_then(|o| pick_u64(o, &["total_count", "total", "hit_num", "count"]))
        .map(|n| n as usize)
        .unwrap_or(results.len())
        .max(results.len());

    let has_more = result
        .as_object()
        .and_then(|o| pick_bool(o, &["has_more", "has_next", "more"]))
        .unwrap_or_else(|| {
            if total_count > results.len() {
                true
            } else if let Some(limit) = max_results.filter(|&n| n > 0) {
                results.len() >= limit
            } else {
                false
            }
        });

    SearchResponse {
        results,
        total_count,
        has_more,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_search_results_handles_flat_and_room_grouped_payloads() {
        let flat = json!({
            "status": { "success": true },
            "result": {
                "total_count": 25,
                "has_more": true,
                "chat_list": [
                    {
                        "room_id": "5001",
                        "message_id": "1001",
                        "aid": 2002,
                        "msg": "Please review release notes",
                        "tm": 1700001000,
                        "highlight": "Please review <em>release</em> notes"
                    },
                    {
                        "rid": 5002,
                        "mid": "2002",
                        "account_id": "3003",
                        "body": "Release checklist ready",
                        "send_time": 1700002000
                    }
                ]
            }
        });

        let parsed = parse_search_results(&flat, None);
        assert_eq!(parsed.total_count, 25);
        assert!(parsed.has_more);
        assert_eq!(parsed.results.len(), 2);
        // Sorted newest first
        assert_eq!(parsed.results[0].room_id, 5002);
        assert_eq!(parsed.results[0].message_id, "2002");
        assert_eq!(parsed.results[1].room_id, 5001);
        assert_eq!(
            parsed.results[1].highlight.as_deref(),
            Some("Please review <em>release</em> notes")
        );

        let grouped = json!({
            "result": {
                "room_dat": {
                    "8888": {
                        "chat_list": [
                            { "id": "555", "aid": 111, "msg": "Found in group", "tm": 1700003000 }
                        ]
                    }
                }
            }
        });
        let grouped_res = parse_search_results(&grouped, None);
        assert_eq!(grouped_res.results.len(), 1);
        assert_eq!(grouped_res.results[0].room_id, 8888);
        assert_eq!(grouped_res.results[0].message_id, "555");
    }

    #[test]
    fn build_search_message_pdata_matches_live_chatwork_web() {
        assert_eq!(
            build_search_message_pdata("release notes", None, None, 1),
            json!({
                "room_id": 0,
                "opt": { "q": "release notes" }
            })
        );
        assert_eq!(
            build_search_message_pdata("bugfix", Some(5001), Some(2002), 2),
            json!({
                "room_id": 5001,
                "opt": { "q": "bugfix", "aid": 2002, "page": 2 }
            })
        );
    }

    #[test]
    fn parse_search_results_handles_live_msg_dat_and_max_results_cap() {
        // Live Chatwork Web `search_message.php` response: `result.max_results` + `result.msg_dat` map
        let live_under_cap = json!({
            "status": { "success": true },
            "result": {
                "max_results": 200,
                "msg_dat": {
                    "2185000000000000101": {
                        "aid": "100001",
                        "id": "2185000000000000101",
                        "msg": "Deploy checklist ok",
                        "rid": "400000100",
                        "tm": 1797500100,
                        "utm": 0,
                        "type": "normal"
                    },
                    "2185000000000000202": {
                        "aid": "100002",
                        "id": "2185000000000000202",
                        "msg": "Release verified ok",
                        "rid": "400000200",
                        "tm": 1797500200,
                        "utm": 1797500250,
                        "type": "normal"
                    }
                }
            }
        });
        let parsed = parse_search_results(&live_under_cap, None);
        assert_eq!(parsed.results.len(), 2);
        assert_eq!(parsed.total_count, 2);
        assert!(
            !parsed.has_more,
            "2 results under max_results=200 must not claim has_more"
        );
        assert_eq!(parsed.results[0].message_id, "2185000000000000202");
        assert_eq!(parsed.results[0].room_id, 400000200);
        assert_eq!(parsed.results[0].account_id, 100002);
        assert_eq!(parsed.results[1].message_id, "2185000000000000101");
        assert_eq!(parsed.results[1].room_id, 400000100);

        // When results reach `max_results`, `has_more` is cleanly inferred as true.
        let live_at_cap = json!({
            "status": { "success": true },
            "result": {
                "max_results": 2,
                "msg_dat": {
                    "101": { "aid": "100001", "id": "101", "msg": "first", "rid": "5001", "tm": 100 },
                    "102": { "aid": "100002", "id": "102", "msg": "second", "rid": "5001", "tm": 200 }
                }
            }
        });
        let capped = parse_search_results(&live_at_cap, None);
        assert_eq!(capped.results.len(), 2);
        assert_eq!(capped.total_count, 2);
        assert!(capped.has_more);
    }
}
