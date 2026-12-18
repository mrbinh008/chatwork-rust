//! Chatwork custom category (room folder) CRUD & listing endpoints.
//!
//! Synchronized 1:1 with live Chatwork Web `index.js` (`CLIENT_VER = "1.80a"`):
//! - `get_categories`: Probe #0 `POST /gateway/get_category.php` (`pdata: {}`, parsing `cat_dat`) + fallbacks
//! - `add_category`: Probe #0 `POST /gateway/add_category.php` (`pdata: {"name", "r": room_ids}`) + fallbacks
//! - `update_category`: Probe #0 `POST /gateway/edit_category.php?cat_id={id}` (`pdata: {"name", "r": room_ids}`) + fallbacks
//! - `delete_category`: Probe #0 `POST /gateway/delete_category.php?cat_id={id}` (`pdata: {}`) + fallbacks

use crate::api::models::{parse_categories, parse_category, pick_str, value_to_string, Category};
use crate::api::{ApiError, ChatworkClient};
use serde_json::{json, Value};
use std::collections::HashSet;
use tracing::{debug, info, warn};

const CATEGORY_CONTAINER_KEYS: &[&str] = &[
    "cat_dat",
    "category_dat",
    "category_list",
    "custom_category_dat",
    "custom_category_list",
    "custom_category",
    "custom_categories",
    "room_category_dat",
    "room_category_list",
    "categories",
    "filter_dat",
    "room_filter_dat",
];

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

fn is_category_probe_fallback_err(err: &ApiError) -> bool {
    is_gateway_fallback_err(err) || matches!(err, ApiError::Parse(_))
}

fn should_accept_categories_probe_result(parsed: &[Category]) -> bool {
    !parsed.is_empty()
}

impl ChatworkClient {
    /// Fetch the user's Chatwork custom categories (room folders) directly from gateway endpoints.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`: `POST /gateway/get_category.php` (`pdata: {}`,
    /// parsing `cat_dat`), with fallbacks across alternate category endpoints. Returns early ONLY
    /// when at least one category is parsed so an empty `filter_dat: {}` stub never short-circuits
    /// remaining probes.
    pub async fn get_categories(&self) -> Result<Vec<Category>, ApiError> {
        let mut last_err: Option<ApiError> = None;
        let mut attempt_errors: Vec<String> = Vec::new();
        let mut saw_empty_success = false;

        for attempt in 0..9u8 {
            let (label, res) = match attempt {
                0 => (
                    "get_category.php",
                    self.post_gateway("get_category.php", &[], json!({})).await,
                ),
                1 => (
                    "load_category.php",
                    self.post_gateway("load_category.php", &[], json!({})).await,
                ),
                2 => (
                    "load_room_category.php",
                    self.post_gateway("load_room_category.php", &[], json!({}))
                        .await,
                ),
                3 => (
                    "get_room_category.php",
                    self.post_gateway("get_room_category.php", &[], json!({}))
                        .await,
                ),
                4 => (
                    "load_custom_category.php",
                    self.post_gateway("load_custom_category.php", &[], json!({}))
                        .await,
                ),
                5 => (
                    "get_custom_category.php",
                    self.post_gateway("get_custom_category.php", &[], json!({}))
                        .await,
                ),
                6 => (
                    "formdata:get_category.php",
                    self.post_gateway_formdata("get_category.php", &[], json!({}), true)
                        .await,
                ),
                7 => (
                    "formdata:load_category.php",
                    self.post_gateway_formdata("load_category.php", &[], json!({}), true)
                        .await,
                ),
                _ => (
                    "GET get_category.php",
                    self.get_gateway("get_category.php", &[]).await,
                ),
            };

            match res {
                Ok(val) => {
                    let (parsed, has_container) = parse_categories_response(&val);
                    let result = val.get("result").unwrap_or(&val);
                    let result_keys: Vec<&str> = result
                        .as_object()
                        .map(|o| o.keys().map(String::as_str).collect())
                        .unwrap_or_default();
                    info!(
                        "get_categories via '{}': parsed={} has_container={} result_keys={:?}",
                        label,
                        parsed.len(),
                        has_container,
                        result_keys
                    );
                    if should_accept_categories_probe_result(&parsed) {
                        return Ok(parsed);
                    }
                    saw_empty_success = true;
                }
                Err(err) if is_category_probe_fallback_err(&err) => {
                    debug!("get_categories via '{}' rejected: {}", label, err);
                    attempt_errors.push(format!("{label}: {err}"));
                    if last_err.is_none() {
                        last_err = Some(err);
                    }
                }
                Err(err) => return Err(err),
            }
        }

        if saw_empty_success {
            info!(
                "get_categories returned empty across all probes (rejected_attempts={})",
                attempt_errors.len()
            );
            Ok(Vec::new())
        } else {
            warn!(
                "get_categories failed across all endpoints: {}",
                attempt_errors.join(" | ")
            );
            Err(last_err.unwrap_or_else(|| ApiError::Parse("failed to load categories".into())))
        }
    }

    /// Create a new Chatwork custom category containing `room_ids`.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/add_category.php` with `pdata: {"name": name, "r": room_ids}`.
    pub async fn add_category(
        &self,
        name: &str,
        room_ids: &[u64],
    ) -> Result<Category, ApiError> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(ApiError::InvalidInput("category name cannot be empty".into()));
        }

        let clean_rooms = dedup_room_ids(room_ids);
        let pdata_primary = build_category_pdata(trimmed, &clean_rooms);

        let json = match self
            .post_gateway("add_category.php", &[], pdata_primary.clone())
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                let legacy_pdata = json!({
                    "name": trimmed,
                    "list": clean_rooms,
                    "room_ids": clean_rooms,
                });
                match self
                    .post_gateway("add_category.php", &[], legacy_pdata)
                    .await
                {
                    Ok(v) => v,
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        self.post_gateway_formdata("add_category.php", &[], pdata_primary, true)
                            .await?
                    }
                    Err(err2) => return Err(err2),
                }
            }
            Err(err) => return Err(err),
        };

        parse_category_mutation_response(&json, None, trimmed, &clean_rooms)
    }

    /// Update an existing custom category's display name and room membership list.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/edit_category.php?cat_id={id}` with `pdata: {"name": name, "r": room_ids}`.
    pub async fn update_category(
        &self,
        category_id: &str,
        name: &str,
        room_ids: &[u64],
    ) -> Result<Category, ApiError> {
        let id_trimmed = category_id.trim();
        if id_trimmed.is_empty() {
            return Err(ApiError::InvalidInput("category_id cannot be empty".into()));
        }
        let name_trimmed = name.trim();
        if name_trimmed.is_empty() {
            return Err(ApiError::InvalidInput("category name cannot be empty".into()));
        }

        let clean_rooms = dedup_room_ids(room_ids);
        let query_primary = build_category_id_query(id_trimmed);
        let pdata_primary = build_category_pdata(name_trimmed, &clean_rooms);

        let json = match self
            .post_gateway("edit_category.php", &query_primary, pdata_primary.clone())
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                let legacy_query = [("category_id", id_trimmed.to_string())];
                let legacy_pdata = json!({
                    "category_id": id_trimmed,
                    "id": id_trimmed,
                    "name": name_trimmed,
                    "list": clean_rooms,
                    "room_ids": clean_rooms,
                });
                match self
                    .post_gateway("update_category.php", &legacy_query, legacy_pdata)
                    .await
                {
                    Ok(v) => v,
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        self.post_gateway_formdata(
                            "edit_category.php",
                            &query_primary,
                            pdata_primary,
                            true,
                        )
                        .await?
                    }
                    Err(err2) => return Err(err2),
                }
            }
            Err(err) => return Err(err),
        };

        parse_category_mutation_response(&json, Some(id_trimmed), name_trimmed, &clean_rooms)
    }

    /// Delete a Chatwork custom category by `category_id`.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/delete_category.php?cat_id={id}` (`pdata: {}`).
    pub async fn delete_category(&self, category_id: &str) -> Result<(), ApiError> {
        let id_trimmed = category_id.trim();
        if id_trimmed.is_empty() {
            return Err(ApiError::InvalidInput("category_id cannot be empty".into()));
        }

        let query_primary = build_category_id_query(id_trimmed);
        match self
            .post_gateway("delete_category.php", &query_primary, json!({}))
            .await
        {
            Ok(_) => Ok(()),
            Err(err) if is_gateway_fallback_err(&err) => {
                let legacy_query = [("category_id", id_trimmed.to_string())];
                let legacy_pdata = json!({
                    "category_id": id_trimmed,
                    "id": id_trimmed,
                });
                match self
                    .post_gateway("delete_category.php", &legacy_query, legacy_pdata)
                    .await
                {
                    Ok(_) => Ok(()),
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        self.post_gateway_formdata(
                            "delete_category.php",
                            &query_primary,
                            json!({}),
                            true,
                        )
                        .await?;
                        Ok(())
                    }
                    Err(err2) => Err(err2),
                }
            }
            Err(err) => Err(err),
        }
    }
}

fn build_category_id_query(category_id: &str) -> [(&'static str, String); 1] {
    [("cat_id", category_id.to_string())]
}

fn build_category_pdata(name: &str, room_ids: &[u64]) -> Value {
    json!({
        "name": name,
        "r": room_ids,
    })
}

fn dedup_room_ids(room_ids: &[u64]) -> Vec<u64> {
    let mut seen = HashSet::new();
    room_ids
        .iter()
        .copied()
        .filter(|&rid| rid > 0 && seen.insert(rid))
        .collect()
}

fn decode_json_string_value(val: &Value) -> Option<Value> {
    let Value::String(s) = val else {
        return None;
    };
    let trimmed = s.trim();
    if trimmed.is_empty()
        || (!trimmed.starts_with('{') && !trimmed.starts_with('[') && !trimmed.starts_with('"'))
    {
        return None;
    }
    serde_json::from_str::<Value>(trimmed).ok()
}

fn is_dynamic_category_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    lower.contains("category") || lower.contains("cat_dat")
}

fn parse_categories_flexible(val: &Value, depth: usize) -> Vec<Category> {
    if depth > 3 {
        return Vec::new();
    }
    if let Some(decoded) = decode_json_string_value(val) {
        let mut ignored_container = false;
        let nested = scan_categories_in_value(&decoded, &mut ignored_container, depth + 1);
        if !nested.is_empty() {
            return nested;
        }
    }
    parse_categories(val)
}

fn scan_categories_in_value(
    val: &Value,
    has_container: &mut bool,
    depth: usize,
) -> Vec<Category> {
    if depth > 3 {
        return Vec::new();
    }

    if let Some(decoded) = decode_json_string_value(val) {
        return scan_categories_in_value(&decoded, has_container, depth + 1);
    }

    match val {
        Value::Array(_) => {
            *has_container = true;
            parse_categories(val)
        }
        Value::Object(map) => {
            // 1. Known static category container keys.
            for &key in CATEGORY_CONTAINER_KEYS {
                if let Some(cat_val) = map.get(key) {
                    *has_container = true;
                    let parsed = parse_categories_flexible(cat_val, depth + 1);
                    if !parsed.is_empty() {
                        return parsed;
                    }
                    if cat_val.is_object() {
                        let deep = scan_categories_in_value(cat_val, has_container, depth + 1);
                        if !deep.is_empty() {
                            return deep;
                        }
                    }
                }
            }

            // 2. Dynamic `*category*` / `*cat_dat*` keys.
            for (k, cat_val) in map {
                if CATEGORY_CONTAINER_KEYS.contains(&k.as_str()) || !is_dynamic_category_key(k) {
                    continue;
                }
                *has_container = true;
                let parsed = parse_categories_flexible(cat_val, depth + 1);
                if !parsed.is_empty() {
                    return parsed;
                }
                if cat_val.is_object() {
                    let deep = scan_categories_in_value(cat_val, has_container, depth + 1);
                    if !deep.is_empty() {
                        return deep;
                    }
                }
            }

            // 3. Nested wrapper containers (`my_dat`, `setting_dat`, `settings`, `user_setting`, `data`).
            for wrapper in ["my_dat", "setting_dat", "settings", "user_setting", "data"] {
                if let Some(sub) = map.get(wrapper) {
                    let deep = scan_categories_in_value(sub, has_container, depth + 1);
                    if !deep.is_empty() {
                        return deep;
                    }
                }
            }

            // 4. Flat `{ "<id>": { "name": ..., "list": [...] } }` directly inside `val`.
            let direct = parse_categories(val);
            if !direct.is_empty() {
                *has_container = true;
                return direct;
            }

            Vec::new()
        }
        _ => Vec::new(),
    }
}

/// Extract custom categories from a `load_category.php` / `get_category.php` response.
///
/// Decodes `Value::String` JSON payloads, scans both known container keys and dynamic
/// `*category*` / `*cat_dat*` keys, and returns `(categories, has_container)`.
pub fn parse_categories_response(raw: &Value) -> (Vec<Category>, bool) {
    let owned_decoded = decode_json_string_value(raw);
    let root = owned_decoded.as_ref().unwrap_or(raw);
    let result = root.get("result").unwrap_or(root);
    let mut has_container = false;

    let parsed = scan_categories_in_value(result, &mut has_container, 0);
    if !parsed.is_empty() {
        return (parsed, true);
    }

    // Also inspect top-level category keys outside `result` if present.
    if !std::ptr::eq(root, result) {
        if let Some(map) = root.as_object() {
            for (k, cat_val) in map {
                if k == "result" || k == "status" {
                    continue;
                }
                if CATEGORY_CONTAINER_KEYS.contains(&k.as_str()) || is_dynamic_category_key(k) {
                    has_container = true;
                    let top_parsed = parse_categories_flexible(cat_val, 0);
                    if !top_parsed.is_empty() {
                        return (top_parsed, true);
                    }
                }
            }
        }
    }

    (Vec::new(), has_container)
}

/// Parse the response of `add_category.php` or `update_category.php`.
///
/// Chatwork may return:
/// - A scalar ID in `result` (e.g. `{ "result": 12345 }` or `{ "result": "12345" }`),
/// - An object with `category_id` / `id` (and optionally `name`, `list`),
/// - Or a `category_dat` / `categories` map/array containing the mutated record.
pub fn parse_category_mutation_response(
    raw: &Value,
    fallback_id: Option<&str>,
    fallback_name: &str,
    fallback_rooms: &[u64],
) -> Result<Category, ApiError> {
    let result = raw.get("result").unwrap_or(raw);

    // 1. Nested `cat_dat` / `category_dat` / `categories`
    for key in ["cat_dat", "category_dat", "categories", "custom_category_dat"] {
        if let Some(cat_val) = result.get(key) {
            let list = parse_categories_flexible(cat_val, 0);
            if let Some(target_id) = fallback_id {
                if let Some(mut found) = list.into_iter().find(|c| c.id == target_id) {
                    if found.name.is_empty() {
                        found.name = fallback_name.to_string();
                    }
                    if found.room_ids.is_empty() && !fallback_rooms.is_empty() {
                        found.room_ids = fallback_rooms.to_vec();
                    }
                    return Ok(found);
                }
            } else if let Some(mut first) = list.into_iter().next() {
                if first.name.is_empty() {
                    first.name = fallback_name.to_string();
                }
                if first.room_ids.is_empty() && !fallback_rooms.is_empty() {
                    first.room_ids = fallback_rooms.to_vec();
                }
                return Ok(first);
            }
        }
    }

    // 2. Direct object `{ id / category_id, name, list }`
    if let Some(obj) = result.as_object() {
        let explicit_id = pick_str(obj, &["category_id", "id", "cid", "identity"]);
        let resolved_id = if !explicit_id.is_empty() {
            Some(explicit_id)
        } else {
            fallback_id.map(str::to_string)
        };

        if let Some(id) = resolved_id.filter(|s| !s.is_empty()) {
            let mut cat = parse_category(result, Some(&id), 0).unwrap_or(Category {
                id: id.clone(),
                name: fallback_name.to_string(),
                room_ids: fallback_rooms.to_vec(),
                sort_order: 0,
            });
            cat.id = id;
            if cat.name.is_empty() {
                cat.name = fallback_name.to_string();
            }
            // If server didn't echo `list`/`room_ids`, retain the submitted membership.
            if obj.get("list").is_none()
                && obj.get("room_ids").is_none()
                && obj.get("rooms").is_none()
            {
                cat.room_ids = fallback_rooms.to_vec();
            }
            return Ok(cat);
        }
    }

    // 3. Scalar ID directly in `result` (matches `api.add` in `src/room-folders.js`)
    let scalar_id = value_to_string(result);
    if !scalar_id.trim().is_empty() {
        return Ok(Category {
            id: scalar_id.trim().to_string(),
            name: fallback_name.to_string(),
            room_ids: fallback_rooms.to_vec(),
            sort_order: 0,
        });
    }

    if let Some(id) = fallback_id.filter(|s| !s.trim().is_empty()) {
        return Ok(Category {
            id: id.to_string(),
            name: fallback_name.to_string(),
            room_ids: fallback_rooms.to_vec(),
            sort_order: 0,
        });
    }

    Err(ApiError::Parse(
        "category response did not contain a valid category id".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_category_mutation_handles_scalar_object_and_nested_shapes() {
        // Scalar ID returned by `add_category.php`
        let scalar = json!({ "status": { "success": true }, "result": 4201 });
        let c1 = parse_category_mutation_response(&scalar, None, "Backend", &[101, 102]).unwrap();
        assert_eq!(c1.id, "4201");
        assert_eq!(c1.name, "Backend");
        assert_eq!(c1.room_ids, vec![101, 102]);

        // Direct object with `category_id`
        let obj = json!({
            "status": { "success": true },
            "result": { "category_id": "cat-9", "name": "Frontend", "list": ["201", 202] }
        });
        let c2 = parse_category_mutation_response(&obj, Some("cat-9"), "Fallback", &[]).unwrap();
        assert_eq!(c2.id, "cat-9");
        assert_eq!(c2.name, "Frontend");
        assert_eq!(c2.room_ids, vec![201, 202]);

        // Nested `category_dat`
        let nested = json!({
            "result": {
                "category_dat": {
                    "77": { "name": "Ops", "list": [301] }
                }
            }
        });
        let c3 = parse_category_mutation_response(&nested, Some("77"), "Ops", &[301]).unwrap();
        assert_eq!(c3.id, "77");
        assert_eq!(c3.room_ids, vec![301]);
    }

    #[test]
    fn dedup_room_ids_drops_zeros_and_preserves_order() {
        assert_eq!(dedup_room_ids(&[0, 50, 10, 50, 20, 0, 10]), vec![50, 10, 20]);
    }

    #[test]
    fn parse_categories_response_handles_containers_flat_maps_and_empty_stubs() {
        // Standard `result.category_dat`
        let standard = json!({
            "status": { "success": true },
            "result": {
                "category_dat": {
                    "2": { "name": "Projects", "list": [101, 102] },
                    "10": { "name": "Clients", "list": ["201"] }
                }
            }
        });
        let (cats, has_container) = parse_categories_response(&standard);
        assert!(has_container);
        assert_eq!(cats.len(), 2);
        assert_eq!(cats[0].id, "2");
        assert_eq!(cats[0].name, "Projects");
        assert_eq!(cats[0].room_ids, vec![101, 102]);
        assert_eq!(cats[1].id, "10");
        assert_eq!(cats[1].room_ids, vec![201]);

        // Nested under `filter_dat.category_dat`
        let nested = json!({
            "result": {
                "filter_dat": {
                    "category_dat": [
                        { "category_id": "cat-a", "name": "Engineering", "room_ids": [301, 302] }
                    ]
                }
            }
        });
        let (cats_nested, has_nested) = parse_categories_response(&nested);
        assert!(has_nested);
        assert_eq!(cats_nested.len(), 1);
        assert_eq!(cats_nested[0].id, "cat-a");
        assert_eq!(cats_nested[0].name, "Engineering");

        // Flat map directly under `result`
        let flat = json!({
            "result": {
                "55": { "name": "Ops", "list": [401] }
            }
        });
        let (cats_flat, has_flat) = parse_categories_response(&flat);
        assert!(has_flat);
        assert_eq!(cats_flat.len(), 1);
        assert_eq!(cats_flat[0].id, "55");

        // Explicitly empty container vs unrecognized empty stub
        let explicit_empty = json!({ "result": { "category_dat": {} } });
        let (cats_empty, has_empty) = parse_categories_response(&explicit_empty);
        assert!(cats_empty.is_empty());
        assert!(has_empty);

        let unknown_stub = json!({ "result": {} });
        let (cats_stub, has_stub) = parse_categories_response(&unknown_stub);
        assert!(cats_stub.is_empty());
        assert!(!has_stub);
    }

    #[test]
    fn parse_categories_response_handles_stringified_dynamic_keys_and_non_final_empty_stubs() {
        // JSON-stringified `category_dat` payload
        let stringified_field = json!({
            "status": { "success": true },
            "result": {
                "category_dat": "{\"11\":{\"name\":\"Backend\",\"list\":[1001,1002]},\"22\":{\"name\":\"QA\",\"list\":[\"2001\"]}}"
            }
        });
        let (cats_s1, has_s1) = parse_categories_response(&stringified_field);
        assert!(has_s1);
        assert_eq!(cats_s1.len(), 2);
        assert_eq!(cats_s1[0].id, "11");
        assert_eq!(cats_s1[0].name, "Backend");
        assert_eq!(cats_s1[0].room_ids, vec![1001, 1002]);
        assert_eq!(cats_s1[1].id, "22");
        assert_eq!(cats_s1[1].room_ids, vec![2001]);
        assert!(should_accept_categories_probe_result(&cats_s1));

        // JSON-stringified entire `result`
        let stringified_result = json!({
            "result": "{\"categories\":[{\"id\":\"cat-str\",\"name\":\"Design\",\"room_ids\":[3001]}]}"
        });
        let (cats_s2, _) = parse_categories_response(&stringified_result);
        assert_eq!(cats_s2.len(), 1);
        assert_eq!(cats_s2[0].id, "cat-str");
        assert_eq!(cats_s2[0].name, "Design");

        // Dynamic `*category*` and `*cat_dat*` keys nested under `setting_dat` / `result`
        let dynamic_nested = json!({
            "result": {
                "setting_dat": {
                    "user_custom_category_map": {
                        "77": { "name": "Clients", "list": [5001, 5002] }
                    }
                }
            }
        });
        let (cats_dyn, has_dyn) = parse_categories_response(&dynamic_nested);
        assert!(has_dyn);
        assert_eq!(cats_dyn.len(), 1);
        assert_eq!(cats_dyn[0].id, "77");
        assert_eq!(cats_dyn[0].room_ids, vec![5001, 5002]);

        let dynamic_cat_dat = json!({
            "result": {
                "room_cat_dat": [
                    { "category_id": "88", "name": "Support", "rooms": [6001] }
                ]
            }
        });
        let (cats_cd, has_cd) = parse_categories_response(&dynamic_cat_dat);
        assert!(has_cd);
        assert_eq!(cats_cd.len(), 1);
        assert_eq!(cats_cd[0].id, "88");
        assert_eq!(cats_cd[0].room_ids, vec![6001]);

        // Empty `filter_dat: {}` container must NOT short-circuit remaining `get_categories` probes!
        let empty_filter = json!({
            "status": { "success": true },
            "result": { "filter_dat": {} }
        });
        let (cats_empty_filter, has_empty_filter) = parse_categories_response(&empty_filter);
        assert!(has_empty_filter);
        assert!(cats_empty_filter.is_empty());
        assert!(!should_accept_categories_probe_result(&cats_empty_filter));

        // Exact live Chatwork Web `get_category.php` `cat_dat` & mutation payload builders
        let live_cat_dat = json!({
            "status": { "success": true },
            "result": {
                "cat_dat": {
                    "42": { "name": "Projects", "list": [101, 202] }
                }
            }
        });
        let (cats_live, has_live) = parse_categories_response(&live_cat_dat);
        assert!(has_live);
        assert_eq!(cats_live.len(), 1);
        assert_eq!(cats_live[0].id, "42");
        assert_eq!(cats_live[0].name, "Projects");
        assert_eq!(cats_live[0].room_ids, vec![101, 202]);

        assert_eq!(
            build_category_pdata("Projects", &[101, 202]),
            json!({ "name": "Projects", "r": [101, 202] })
        );
        assert_eq!(build_category_id_query("42"), [("cat_id", "42".into())]);
    }
}
