//! Chatwork Task CRUD & status management endpoints (room-scoped and global My Tasks).
//!
//! Synchronized 1:1 with live Chatwork Web `index.js` (`CLIENT_VER = "1.80a"`):
//! - `get_room_tasks`: `POST /gateway/load_task.php?room_id={rid}&status=open|done` (`pdata: {}`) + `load_chat.php?task=1` fallback
//! - `get_my_tasks`: `POST /gateway/load_my_task.php?type=my|assign&status=open|done` (`pdata: {}`) + fallbacks
//! - `create_task`: `POST /gateway/add_task.php?room_id={rid}` (`pdata: {"task", "assign", "limit_type", "task_limit"?}`)
//! - `update_task`: `POST /gateway/edit_task.php?room_id={rid}&task_id={tid}` (`x-cw-task-edit-multi-enabled: true`) + `update_task.php` + recreate fallback
//! - `update_task_status`: `POST /gateway/check_task.php?task_id={tid}&to={1|0}` (`pdata: {}`) + `done_task.php` fallback
//! - `delete_task`: `POST /gateway/delete_task.php` (`pdata: {"task_id": [tid]}`)

use crate::api::models::{
    parse_task, parse_tasks, pick_i64, pick_str, pick_u64, value_to_u64, Task,
    TaskGroupAssignment, TaskLimitType, TaskStatus,
};
use crate::api::{ApiError, ChatworkClient};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use tracing::{debug, warn};

const MAX_FALLBACK_TASK_ROOMS: usize = 15;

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
    /// Load all tasks belonging to `room_id`.
    ///
    /// Probe #0: `POST /gateway/load_task.php?room_id={rid}&status=open` & `status=done` (`pdata: {}`).
    /// Falls through to `/gateway/load_chat.php?task=1` if `load_task.php` rejects the request OR
    /// returns `Ok` with 0 parsed tasks, merging any discovered tasks.
    pub async fn get_room_tasks(&self, room_id: u64) -> Result<Vec<Task>, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }

        let open_query = build_room_tasks_query(room_id, TaskStatus::Open);
        let done_query = build_room_tasks_query(room_id, TaskStatus::Done);
        let mut by_id: HashMap<u64, Task> = HashMap::new();
        let mut load_task_succeeded = false;

        match self.post_gateway("load_task.php", &open_query, json!({})).await {
            Ok(open_json) => {
                load_task_succeeded = true;
                for task in parse_my_tasks_response_with_status_hint(
                    &open_json,
                    Some(room_id),
                    Some(TaskStatus::Open),
                ) {
                    merge_task_into(&mut by_id, task);
                }
                match self.post_gateway("load_task.php", &done_query, json!({})).await {
                    Ok(done_json) => {
                        for task in parse_my_tasks_response_with_status_hint(
                            &done_json,
                            Some(room_id),
                            Some(TaskStatus::Done),
                        ) {
                            merge_task_into(&mut by_id, task);
                        }
                    }
                    Err(err @ ApiError::SessionExpired(_)) => return Err(err),
                    Err(err) => {
                        debug!("load_task.php(room_id={}, status=done) ignored: {}", room_id, err);
                    }
                }
                if !by_id.is_empty() {
                    let mut tasks: Vec<Task> = by_id.into_values().collect();
                    sort_tasks(&mut tasks);
                    return Ok(tasks);
                }
                debug!(
                    "load_task.php(room_id={}) returned 0 tasks; probing load_chat.php?task=1 fallback",
                    room_id
                );
            }
            Err(err) if is_gateway_fallback_err(&err) => {
                debug!("load_task.php(room_id={}) rejected ({}); falling back to load_chat.php?task=1", room_id, err);
            }
            Err(err) => return Err(err),
        }

        let query = vec![
            ("room_id", room_id.to_string()),
            ("last_chat_id", "0".to_string()),
            ("first_chat_id", "0".to_string()),
            ("jump_to_chat_id", "0".to_string()),
            ("unread_num", "0".to_string()),
            ("bookmark", "0".to_string()),
            ("task", "1".to_string()),
            ("file", "0".to_string()),
            ("desc", "0".to_string()),
        ];

        let pdata = json!({
            "load_file_version": "2",
            "room_id": room_id,
            "last_chat_id": 0,
            "first_chat_id": 0,
            "limit_num": 1,
            "task": 1,
            "file": 0,
            "desc": 0,
        });

        let fallback_res = match self
            .post_gateway("load_chat.php", &query, pdata.clone())
            .await
        {
            Ok(v) => Ok(v),
            Err(err) if is_gateway_fallback_err(&err) => {
                self.post_gateway_formdata("load_chat.php", &[], pdata, true)
                    .await
            }
            Err(err) => Err(err),
        };

        match fallback_res {
            Ok(json) => {
                for task in parse_my_tasks_response(&json, Some(room_id)) {
                    by_id.entry(task.task_id).or_insert(task);
                }
            }
            Err(err @ ApiError::SessionExpired(_)) => return Err(err),
            Err(_) if load_task_succeeded => {}
            Err(err) => return Err(err),
        }

        let mut tasks: Vec<Task> = by_id.into_values().collect();
        sort_tasks(&mut tasks);
        Ok(tasks)
    }

    /// Load global tasks assigned to (`type=my`) and assigned by (`type=assign`) the current user.
    ///
    /// Pass `status = None` for all tasks (open + done), or `Some(TaskStatus::Open / Done)` to filter.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/load_my_task.php?type=my&status=open`, `type=my&status=done`,
    /// `type=assign&status=open`, `type=assign&status=done` (`pdata: {}`), merging `task_dat`.
    /// Falls back cleanly to alternate task endpoints or `init_load` + room tasks if rejected.
    pub async fn get_my_tasks(&self, status: Option<TaskStatus>) -> Result<Vec<Task>, ApiError> {
        let mut by_id: HashMap<u64, Task> = HashMap::new();
        let mut endpoint_errors: Vec<String> = Vec::new();
        let mut dedicated_succeeded = false;

        let primary_status = status.unwrap_or(TaskStatus::Open);
        let working_endpoint = self
            .probe_my_tasks_endpoint(primary_status, "my", &mut by_id, &mut endpoint_errors)
            .await?;

        if let Some(ep) = working_endpoint {
            dedicated_succeeded = true;

            // Match Chatwork Web `index.js`: `type=my` (assigned to me) + `type=assign` (assigned by me).
            let extra_passes: Vec<(TaskStatus, &str)> = if status.is_none() {
                vec![
                    (TaskStatus::Done, "my"),
                    (TaskStatus::Open, "assign"),
                    (TaskStatus::Done, "assign"),
                ]
            } else {
                vec![(primary_status, "assign")]
            };

            for (st, task_type) in extra_passes {
                match self.call_my_tasks_endpoint(ep, st, task_type).await {
                    Ok(raw) => {
                        for task in parse_my_tasks_response_with_status_hint(&raw, None, Some(st)) {
                            merge_task_into(&mut by_id, task);
                        }
                    }
                    Err(err @ ApiError::SessionExpired(_)) => return Err(err),
                    Err(err) => {
                        debug!(
                            "Secondary My Tasks fetch ({:?}, status={}, type={}) ignored: {}",
                            ep,
                            st.as_api_str(),
                            task_type,
                            err
                        );
                    }
                }
            }
        }

        // If all dedicated global task endpoints failed with GatewayError/404, fall back to
        // `init_load` + room-level `get_room_tasks` on rooms reporting tasks so the
        // My Tasks screen still displays real live tasks.
        if !dedicated_succeeded {
            warn!(
                "All dedicated My Tasks endpoints returned gateway errors ({}); falling back to init_load + room tasks",
                endpoint_errors.join(" | ")
            );
            let init_data = self.init_load().await?;
            for task in init_data.tasks {
                by_id.entry(task.task_id).or_insert(task);
            }

            let mut candidate_rooms: Vec<(u64, u32, u32, i64)> = init_data
                .rooms
                .iter()
                .filter(|r| !r.is_archived && (r.mytask_num > 0 || r.task_num > 0))
                .map(|r| (r.room_id, r.mytask_num, r.task_num, r.last_update_time))
                .collect();
            candidate_rooms.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| b.2.cmp(&a.2))
                    .then_with(|| b.3.cmp(&a.3))
            });
            candidate_rooms.truncate(MAX_FALLBACK_TASK_ROOMS);

            for (rid, _, _, _) in candidate_rooms {
                match self.get_room_tasks(rid).await {
                    Ok(room_tasks) => {
                        for task in room_tasks {
                            by_id.entry(task.task_id).or_insert(task);
                        }
                    }
                    Err(err @ ApiError::SessionExpired(_)) => return Err(err),
                    Err(err) => {
                        debug!("Fallback get_room_tasks({}) failed: {}", rid, err);
                    }
                }
            }
        }

        let mut tasks: Vec<Task> = by_id.into_values().collect();
        if let Some(st) = status {
            tasks.retain(|t| t.status == st);
        }
        sort_tasks(&mut tasks);
        Ok(tasks)
    }

    async fn probe_my_tasks_endpoint(
        &self,
        status: TaskStatus,
        task_type: &str,
        out: &mut HashMap<u64, Task>,
        errors: &mut Vec<String>,
    ) -> Result<Option<MyTaskEndpoint>, ApiError> {
        let candidates = [
            MyTaskEndpoint::LoadMyTaskPhp,
            MyTaskEndpoint::GetMyTaskPhp,
            MyTaskEndpoint::LoadTaskPhp,
            MyTaskEndpoint::GetTaskPhp,
            MyTaskEndpoint::LoadMyTaskFormData,
        ];

        for ep in candidates {
            match self.call_my_tasks_endpoint(ep, status, task_type).await {
                Ok(raw) => {
                    for task in parse_my_tasks_response_with_status_hint(&raw, None, Some(status)) {
                        out.entry(task.task_id).or_insert(task);
                    }
                    return Ok(Some(ep));
                }
                Err(err) if is_gateway_fallback_err(&err) => {
                    errors.push(format!("{ep:?}: {err}"));
                }
                Err(err) => return Err(err),
            }
        }

        Ok(None)
    }

    async fn call_my_tasks_endpoint(
        &self,
        endpoint: MyTaskEndpoint,
        status: TaskStatus,
        task_type: &str,
    ) -> Result<Value, ApiError> {
        let query = build_my_tasks_query(task_type, status);

        match endpoint {
            MyTaskEndpoint::LoadMyTaskPhp => {
                self.post_gateway("load_my_task.php", &query, json!({}))
                    .await
            }
            MyTaskEndpoint::GetMyTaskPhp => {
                self.post_gateway("get_my_task.php", &query, json!({}))
                    .await
            }
            MyTaskEndpoint::LoadTaskPhp => {
                self.post_gateway("load_task.php", &query, json!({})).await
            }
            MyTaskEndpoint::GetTaskPhp => {
                self.post_gateway("get_task.php", &query, json!({})).await
            }
            MyTaskEndpoint::LoadMyTaskFormData => {
                self.post_gateway_formdata("load_my_task.php", &query, json!({}), false)
                    .await
            }
        }
    }

    /// Create one or more tasks in `room_id` (Chatwork creates one task per assignee).
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/add_task.php?room_id={rid}` with
    /// `pdata: {"task": body, "assign": assignees, "limit_type": "none"|"date"|"time", "task_limit"?: unix}`.
    pub async fn create_task(
        &self,
        room_id: u64,
        body: &str,
        assignee_ids: &[u64],
        limit_time: Option<i64>,
        limit_type: TaskLimitType,
    ) -> Result<Vec<Task>, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        let body_trimmed = body.trim();
        if body_trimmed.is_empty() {
            return Err(ApiError::InvalidInput("task body cannot be empty".into()));
        }

        let mut seen = HashSet::new();
        let dedup_assignees: Vec<u64> = assignee_ids
            .iter()
            .copied()
            .filter(|&id| id > 0 && seen.insert(id))
            .collect();
        if dedup_assignees.is_empty() {
            return Err(ApiError::InvalidInput(
                "at least one valid assignee account_id is required".into(),
            ));
        }

        let effective_limit = limit_time.filter(|&t| t > 0).unwrap_or(0);
        let effective_limit_type = if effective_limit == 0 {
            TaskLimitType::None
        } else if limit_type == TaskLimitType::None {
            TaskLimitType::Date
        } else {
            limit_type
        };

        let query = vec![("room_id", room_id.to_string())];
        let pdata_primary = build_create_task_pdata(
            body_trimmed,
            &dedup_assignees,
            (effective_limit > 0).then_some(effective_limit),
            effective_limit_type,
        );

        let json = match self
            .post_gateway("add_task.php", &query, pdata_primary.clone())
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                let to_ids = dedup_assignees
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                let legacy_pdata = json!({
                    "room_id": room_id,
                    "body": body_trimmed,
                    "task": body_trimmed,
                    "to_ids": to_ids,
                    "assign": dedup_assignees,
                    "limit": effective_limit,
                    "limit_time": effective_limit,
                    "limit_type": effective_limit_type.as_api_str(),
                });
                match self
                    .post_gateway("add_task.php", &query, legacy_pdata)
                    .await
                {
                    Ok(v) => v,
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        self.post_gateway_formdata("add_task.php", &query, pdata_primary, true)
                            .await?
                    }
                    Err(err2) => return Err(err2),
                }
            }
            Err(err) => return Err(err),
        };

        let created = parse_created_tasks(
            &json,
            room_id,
            self.my_id(),
            body_trimmed,
            &dedup_assignees,
            effective_limit,
            effective_limit_type,
        );
        Ok(created)
    }

    /// Edit an existing task's body, assignees, and/or deadline in `room_id`.
    ///
    /// Probe ladder:
    /// - Probe #0: `POST /gateway/edit_task.php?room_id={rid}&task_id={tid}` with
    ///   `pdata: {"task": body, "assign": dedup_assignees, "limit_type": ..., "task_limit"?: ts}`
    ///   and header `x-cw-task-edit-multi-enabled: true`.
    /// - Probe #1 (on `GatewayError`/404): `POST /gateway/update_task.php?room_id={rid}&task_id={tid}`
    ///   with the same `pdata` and header.
    /// - Probe #2 (on `GatewayError`/404): create replacement task(s) via `create_task` and
    ///   best-effort delete the previous `task_id`.
    pub async fn update_task(
        &self,
        room_id: u64,
        task_id: u64,
        body: &str,
        assignee_ids: &[u64],
        limit_time: Option<i64>,
        limit_type: TaskLimitType,
    ) -> Result<Vec<Task>, ApiError> {
        if room_id == 0 || task_id == 0 {
            return Err(ApiError::InvalidInput(
                "room_id and task_id must be non-zero".into(),
            ));
        }
        let body_trimmed = body.trim();
        if body_trimmed.is_empty() {
            return Err(ApiError::InvalidInput("task body cannot be empty".into()));
        }

        let mut seen = HashSet::new();
        let dedup_assignees: Vec<u64> = assignee_ids
            .iter()
            .copied()
            .filter(|&id| id > 0 && seen.insert(id))
            .collect();
        if dedup_assignees.is_empty() {
            return Err(ApiError::InvalidInput(
                "at least one valid assignee account_id is required".into(),
            ));
        }

        let effective_limit = limit_time.filter(|&t| t > 0).unwrap_or(0);
        let effective_limit_type = if effective_limit == 0 {
            TaskLimitType::None
        } else if limit_type == TaskLimitType::None {
            TaskLimitType::Date
        } else {
            limit_type
        };

        let query = build_edit_task_query(room_id, task_id);
        let pdata = build_edit_task_pdata(
            body_trimmed,
            &dedup_assignees,
            (effective_limit > 0).then_some(effective_limit),
            effective_limit_type,
        );
        const EDIT_HEADERS: &[(&str, &str)] = &[("x-cw-task-edit-multi-enabled", "true")];

        // Probe #0: `edit_task.php`
        let response_json = match self
            .post_gateway_with_headers("edit_task.php", &query, pdata.clone(), EDIT_HEADERS)
            .await
        {
            Ok(v) => Some(v),
            Err(err) if is_gateway_fallback_err(&err) => {
                debug!(
                    "edit_task.php(room_id={}, task_id={}) rejected ({}); trying update_task.php",
                    room_id, task_id, err
                );
                // Probe #1: `update_task.php`
                match self
                    .post_gateway_with_headers(
                        "update_task.php",
                        &query,
                        pdata.clone(),
                        EDIT_HEADERS,
                    )
                    .await
                {
                    Ok(v) => Some(v),
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        debug!(
                            "update_task.php(room_id={}, task_id={}) rejected ({}); falling back to create_task + delete_task",
                            room_id, task_id, err2
                        );
                        None
                    }
                    Err(err2) => return Err(err2),
                }
            }
            Err(err) => return Err(err),
        };

        if let Some(json) = response_json {
            return Ok(parse_updated_tasks(
                &json,
                room_id,
                task_id,
                self.my_id(),
                body_trimmed,
                &dedup_assignees,
                effective_limit,
                effective_limit_type,
            ));
        }

        // Probe #2: recreate + best-effort delete old task
        let created = self
            .create_task(
                room_id,
                body_trimmed,
                &dedup_assignees,
                (effective_limit > 0).then_some(effective_limit),
                effective_limit_type,
            )
            .await?;
        let _ = self.delete_task(room_id, task_id).await;
        Ok(created)
    }

    /// Mark a task as `TaskStatus::Done` or reopen it as `TaskStatus::Open`.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/check_task.php?task_id={tid}&to={1|0}` (`pdata: {}`),
    /// falling back to `done_task.php` and `change_task_status.php` on `GatewayError`.
    pub async fn update_task_status(
        &self,
        room_id: u64,
        task_id: u64,
        status: TaskStatus,
    ) -> Result<Task, ApiError> {
        if room_id == 0 || task_id == 0 {
            return Err(ApiError::InvalidInput(
                "room_id and task_id must be non-zero".into(),
            ));
        }

        let check_query = build_check_task_query(task_id, status);
        let json = match self
            .post_gateway("check_task.php", &check_query, json!({}))
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                let done_flag = if status == TaskStatus::Done { 1 } else { 0 };
                let fallback_query = vec![
                    ("room_id", room_id.to_string()),
                    ("task_id", task_id.to_string()),
                    ("done", done_flag.to_string()),
                ];
                let fallback_pdata = json!({
                    "room_id": room_id,
                    "task_id": task_id,
                    "tid": task_id,
                    "status": status.as_api_str(),
                    "done": done_flag,
                });
                match self
                    .post_gateway("done_task.php", &fallback_query, fallback_pdata.clone())
                    .await
                {
                    Ok(v) => v,
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        self.post_gateway(
                            "change_task_status.php",
                            &fallback_query,
                            fallback_pdata,
                        )
                        .await?
                    }
                    Err(err2) => return Err(err2),
                }
            }
            Err(err) => return Err(err),
        };

        let parsed = parse_my_tasks_response(&json, Some(room_id));
        if let Some(mut found) = parsed.into_iter().find(|t| t.task_id == task_id) {
            found.status = status;
            return Ok(found);
        }

        let result = json.get("result").unwrap_or(&json);
        if let Some(mut task) = parse_task(result, Some(task_id), Some(room_id)) {
            task.status = status;
            return Ok(task);
        }

        let done_time = if status == TaskStatus::Done {
            current_unix_secs()
        } else {
            0
        };
        Ok(Task {
            task_id,
            room_id,
            status,
            done_time,
            ..Default::default()
        })
    }

    /// Permanently delete a task in `room_id`.
    ///
    /// Probe #0 matches live Chatwork Web `index.js`:
    /// `POST /gateway/delete_task.php` with `pdata: {"task_id": [tid]}` (JSON array).
    #[allow(dead_code)]
    pub async fn delete_task(&self, room_id: u64, task_id: u64) -> Result<(), ApiError> {
        if room_id == 0 || task_id == 0 {
            return Err(ApiError::InvalidInput(
                "room_id and task_id must be non-zero".into(),
            ));
        }

        let primary_pdata = build_delete_task_pdata(task_id);
        match self
            .post_gateway("delete_task.php", &[], primary_pdata.clone())
            .await
        {
            Ok(_) => Ok(()),
            Err(err) if is_gateway_fallback_err(&err) => {
                let query = vec![
                    ("room_id", room_id.to_string()),
                    ("task_id", task_id.to_string()),
                ];
                let legacy_pdata = json!({
                    "room_id": room_id,
                    "task_id": task_id,
                    "tid": task_id,
                });
                match self
                    .post_gateway("delete_task.php", &query, legacy_pdata)
                    .await
                {
                    Ok(_) => Ok(()),
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        self.post_gateway_formdata("delete_task.php", &[], primary_pdata, true)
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

fn build_room_tasks_query(room_id: u64, status: TaskStatus) -> Vec<(&'static str, String)> {
    vec![
        ("room_id", room_id.to_string()),
        ("status", status.as_api_str().to_string()),
    ]
}

fn build_my_tasks_query(task_type: &str, status: TaskStatus) -> Vec<(&'static str, String)> {
    vec![
        ("type", task_type.to_string()),
        ("status", status.as_api_str().to_string()),
    ]
}

fn build_create_task_pdata(
    body: &str,
    assignees: &[u64],
    limit_time: Option<i64>,
    limit_type: TaskLimitType,
) -> Value {
    let mut map = Map::new();
    map.insert("task".into(), json!(body));
    map.insert("assign".into(), json!(assignees));
    map.insert("limit_type".into(), json!(limit_type.as_api_str()));
    if let Some(ts) = limit_time.filter(|&t| t > 0) {
        map.insert("task_limit".into(), json!(ts));
    }
    Value::Object(map)
}

fn build_edit_task_query(room_id: u64, task_id: u64) -> Vec<(&'static str, String)> {
    vec![
        ("room_id", room_id.to_string()),
        ("task_id", task_id.to_string()),
    ]
}

fn build_edit_task_pdata(
    body: &str,
    assignees: &[u64],
    limit_time: Option<i64>,
    limit_type: TaskLimitType,
) -> Value {
    build_create_task_pdata(body, assignees, limit_time, limit_type)
}

fn merge_task_into(by_id: &mut HashMap<u64, Task>, incoming: Task) {
    by_id
        .entry(incoming.task_id)
        .and_modify(|existing| {
            if existing.group_key.is_empty() && !incoming.group_key.is_empty() {
                existing.group_key = incoming.group_key.clone();
            }
            if incoming.group_assignments.len() > existing.group_assignments.len() {
                existing.group_assignments = incoming.group_assignments.clone();
            }
            if existing.body.is_empty() && !incoming.body.is_empty() {
                existing.body = incoming.body.clone();
            }
            if existing.status == TaskStatus::Open && incoming.status == TaskStatus::Done {
                existing.status = TaskStatus::Done;
                if incoming.done_time > existing.done_time {
                    existing.done_time = incoming.done_time;
                }
            }
        })
        .or_insert(incoming);
}

/// Parse `result.groups` (`[{ "group_key": "...", "assignments": [{ "id": 123, "aid": 456, "st": "open"|"done" }] }]`)
/// into a `group_key -> Vec<TaskGroupAssignment>` map without creating standalone tasks.
pub fn parse_task_groups(raw: &Value) -> HashMap<String, Vec<TaskGroupAssignment>> {
    let result = raw.get("result").unwrap_or(raw);
    let mut map: HashMap<String, Vec<TaskGroupAssignment>> = HashMap::new();

    let Some(groups_val) = result.get("groups").or_else(|| raw.get("groups")) else {
        return map;
    };

    let mut parse_assignment_list = |group_key: &str, assignments_val: &Value| {
        let gk = group_key.trim();
        if gk.is_empty() {
            return;
        }
        let Some(arr) = assignments_val.as_array() else {
            return;
        };
        let entry = map.entry(gk.to_string()).or_default();
        for item in arr {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let task_id = pick_u64(obj, &["id", "task_id", "tid"]).unwrap_or(0);
            let account_id =
                pick_u64(obj, &["aid", "account_id", "to_aid", "assignee_id"]).unwrap_or(0);
            if task_id == 0 && account_id == 0 {
                continue;
            }
            let status = obj
                .get("st")
                .or_else(|| obj.get("status"))
                .or_else(|| obj.get("done"))
                .map(TaskStatus::from_value)
                .unwrap_or(TaskStatus::Open);
            if !entry
                .iter()
                .any(|a| a.task_id == task_id && a.account_id == account_id)
            {
                entry.push(TaskGroupAssignment {
                    task_id,
                    account_id,
                    status,
                });
            }
        }
    };

    match groups_val {
        Value::Array(arr) => {
            for group in arr {
                let Some(obj) = group.as_object() else {
                    continue;
                };
                let gk = pick_str(obj, &["group_key", "groupKey", "gk", "key"]);
                if let Some(assignments) = obj.get("assignments") {
                    parse_assignment_list(&gk, assignments);
                }
            }
        }
        Value::Object(obj) => {
            for (gk, val) in obj {
                if val.is_array() {
                    parse_assignment_list(gk, val);
                } else if let Some(sub) = val.as_object() {
                    let key_name = pick_str(sub, &["group_key", "groupKey", "gk"]);
                    let effective_gk = if key_name.is_empty() { gk.as_str() } else { key_name.as_str() };
                    if let Some(assignments) = sub.get("assignments") {
                        parse_assignment_list(effective_gk, assignments);
                    }
                }
            }
        }
        _ => {}
    }

    map.retain(|_, v| !v.is_empty());
    map
}

fn attach_group_assignments(
    tasks: &mut [Task],
    groups_map: &HashMap<String, Vec<TaskGroupAssignment>>,
) {
    let mut sibling_map: HashMap<String, Vec<TaskGroupAssignment>> = HashMap::new();
    for t in tasks.iter() {
        let gk = t.group_key.trim();
        if gk.is_empty() {
            continue;
        }
        let entry = sibling_map.entry(gk.to_string()).or_default();
        if !entry
            .iter()
            .any(|a| a.task_id == t.task_id && a.account_id == t.account_id)
        {
            entry.push(TaskGroupAssignment {
                task_id: t.task_id,
                account_id: t.account_id,
                status: t.status,
            });
        }
    }

    for task in tasks.iter_mut() {
        let gk = task.group_key.trim();
        if gk.is_empty() {
            continue;
        }
        if let Some(assignments) = groups_map.get(gk) {
            task.group_assignments = assignments.clone();
        } else if let Some(siblings) = sibling_map.get(gk).filter(|v| v.len() >= 2) {
            task.group_assignments = siblings.clone();
        }
    }
}

fn build_check_task_query(task_id: u64, status: TaskStatus) -> Vec<(&'static str, String)> {
    let to_val = if status == TaskStatus::Done { "1" } else { "0" };
    vec![
        ("task_id", task_id.to_string()),
        ("to", to_val.to_string()),
    ]
}

fn build_delete_task_pdata(task_id: u64) -> Value {
    json!({ "task_id": [task_id] })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MyTaskEndpoint {
    LoadMyTaskPhp,
    GetMyTaskPhp,
    LoadTaskPhp,
    GetTaskPhp,
    LoadMyTaskFormData,
}

/// Schema-tolerant parser for ALL real Chatwork task payload shapes across
/// `load_my_task.php`, `get_my_task.php`, `load_task.php`, `get_task.php`, and `load_chat.php?task=1`:
/// - `result.task_dat`, `result.my_task_dat`, `result.task_list`, `result.my_task_list`,
///   `result.tasks`, `result.my_tasks`, `result.assigned_task_dat`, `result.created_task_dat`
/// - `result.room_dat.<room_id>.task_dat` / `.tasks` / `.task_list`
/// - Flat arrays, flat `{ task_id -> task }` maps, nested `{ room_id -> { task_id -> task } }` maps,
///   and nested `{ room_id -> [ task, ... ] }` maps.
pub fn parse_my_tasks_response(raw: &Value, fallback_room_id: Option<u64>) -> Vec<Task> {
    parse_my_tasks_response_with_status_hint(raw, fallback_room_id, None)
}

/// Same as `parse_my_tasks_response`, with an optional `status_hint` (e.g. `Some(TaskStatus::Done)`
/// when parsing a `load_task.php?status=done` or `load_my_task.php?status=done` payload whose
/// records omit explicit `status`/`st`/`done` keys).
pub fn parse_my_tasks_response_with_status_hint(
    raw: &Value,
    fallback_room_id: Option<u64>,
    status_hint: Option<TaskStatus>,
) -> Vec<Task> {
    let result = raw.get("result").unwrap_or(raw);
    let mut by_id: HashMap<u64, Task> = HashMap::new();

    let mut ingest_container = |val: &Value, room_hint: Option<u64>| {
        collect_tasks_recursive(val, room_hint, status_hint, &mut by_id);
    };

    let mut found_named_key = false;
    for key in [
        "my_task_dat",
        "task_dat",
        "my_task_list",
        "task_list",
        "my_tasks",
        "tasks",
        "assigned_task_dat",
        "created_task_dat",
        "assigned_tasks",
        "created_tasks",
    ] {
        if let Some(val) = result.get(key) {
            ingest_container(val, fallback_room_id);
            found_named_key = true;
        }
    }

    if let Some(room_dat) = result
        .get("room_dat")
        .or_else(|| result.get("rooms"))
        .and_then(Value::as_object)
    {
        for (rid_str, rval) in room_dat {
            let rid = rid_str.parse::<u64>().ok().or(fallback_room_id);
            for key in ["task_dat", "my_task_dat", "task_list", "tasks"] {
                if let Some(tv) = rval.get(key) {
                    ingest_container(tv, rid);
                    found_named_key = true;
                }
            }
        }
    }

    if !found_named_key {
        ingest_container(result, fallback_room_id);
    }

    // Fallback to `models::parse_tasks` in case a shape wasn't matched above.
    if by_id.is_empty() {
        for mut t in parse_tasks(raw, fallback_room_id) {
            if t.status == TaskStatus::Open
                && (t.done_time > 0 || status_hint == Some(TaskStatus::Done))
            {
                t.status = TaskStatus::Done;
            }
            by_id.entry(t.task_id).or_insert(t);
        }
    }

    let groups_map = parse_task_groups(raw);
    let mut tasks: Vec<Task> = by_id.into_values().collect();
    attach_group_assignments(&mut tasks, &groups_map);
    sort_tasks(&mut tasks);
    tasks
}

fn collect_tasks_recursive(
    val: &Value,
    room_hint: Option<u64>,
    status_hint: Option<TaskStatus>,
    out: &mut HashMap<u64, Task>,
) {
    match val {
        Value::Array(arr) => {
            for item in arr {
                if let Some(task) = parse_task_tolerant(item, None, room_hint, status_hint) {
                    out.entry(task.task_id).or_insert(task);
                }
            }
        }
        Value::Object(map) => {
            // Check if this object itself is a single task record.
            if let Some(task) = parse_task_tolerant(val, None, room_hint, status_hint) {
                out.entry(task.task_id).or_insert(task);
                return;
            }
            for (k, v) in map {
                // Never treat Chatwork's `groups` / `assignments` summary metadata as task records.
                if matches!(k.as_str(), "groups" | "assignments") {
                    continue;
                }
                let key_num = k.parse::<u64>().ok();
                if let Some(task) = parse_task_tolerant(v, key_num, room_hint, status_hint) {
                    out.entry(task.task_id).or_insert(task);
                } else if v.is_object() || v.is_array() {
                    // Nested `{ "<room_id>": { "<task_id>": { ... } } }` or `{ "<room_id>": [ ... ] }`.
                    let nested_room = key_num.or(room_hint);
                    collect_tasks_recursive(v, nested_room, status_hint, out);
                }
            }
        }
        _ => {}
    }
}

fn parse_done_datetime(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("0000-00-00") {
        return None;
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S") {
        let ts = naive.and_utc().timestamp();
        return (ts > 0).then_some(ts);
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        let ts = dt.timestamp();
        return (ts > 0).then_some(ts);
    }
    None
}

fn parse_task_tolerant(
    raw: &Value,
    fallback_task_id: Option<u64>,
    fallback_room_id: Option<u64>,
    status_hint: Option<TaskStatus>,
) -> Option<Task> {
    let obj = raw.as_object()?;
    let task_id = pick_u64(obj, &["task_id", "tid", "id"]).or(fallback_task_id)?;
    if task_id == 0 {
        return None;
    }

    let body = pick_str(obj, &["tn", "body", "b", "msg", "content", "task", "text"]);
    let has_task_marker = !body.is_empty()
        || obj.contains_key("tn")
        || obj.contains_key("bid")
        || obj.contains_key("aid")
        || obj.contains_key("account_id")
        || obj.contains_key("to_aid")
        || obj.contains_key("st")
        || obj.contains_key("status")
        || obj.contains_key("done")
        || obj.contains_key("dt")
        || obj.contains_key("done_time")
        || obj.contains_key("done_datetime")
        || obj.contains_key("lt")
        || obj.contains_key("limit_time")
        || obj.contains_key("limit");
    if !has_task_marker {
        return None;
    }

    let room_id = pick_u64(obj, &["room_id", "rid"])
        .or(fallback_room_id)
        .unwrap_or(0);
    let account_id =
        pick_u64(obj, &["account_id", "aid", "to_aid", "assign_aid", "assignee_id"]).unwrap_or(0);
    let assigned_by_account_id = pick_u64(
        obj,
        &[
            "bid",
            "assigned_by_account_id",
            "aaid",
            "from_aid",
            "by_aid",
            "owner_aid",
            "assigner_id",
        ],
    )
    .unwrap_or(0);
    let message_id = {
        let m = pick_str(obj, &["cid", "message_id", "mid", "chat_id"]);
        if m.is_empty() || m == "0" {
            None
        } else {
            Some(m)
        }
    };
    let limit_time = pick_i64(obj, &["limit_time", "lt", "limit", "due_time"]).unwrap_or(0);
    let limit_type = obj
        .get("limit_type")
        .or_else(|| obj.get("ltt"))
        .map(TaskLimitType::from_value)
        .unwrap_or_else(|| {
            if limit_time > 0 {
                TaskLimitType::Time
            } else {
                TaskLimitType::None
            }
        });
    let mut done_time = pick_i64(obj, &["done_time", "dt"]).unwrap_or(0);
    if done_time == 0 {
        let done_dt_str = pick_str(obj, &["done_datetime"]);
        if let Some(ts) = parse_done_datetime(&done_dt_str) {
            done_time = ts;
        }
    }
    let status = obj
        .get("status")
        .or_else(|| obj.get("st"))
        .or_else(|| obj.get("done"))
        .map(TaskStatus::from_value)
        .unwrap_or_else(|| {
            if done_time > 0 || status_hint == Some(TaskStatus::Done) {
                TaskStatus::Done
            } else {
                TaskStatus::Open
            }
        });

    let group_key = pick_str(obj, &["group_key", "groupKey", "gk"]);

    Some(Task {
        task_id,
        room_id,
        account_id,
        assigned_by_account_id,
        message_id,
        body,
        limit_time,
        limit_type,
        status,
        done_time,
        group_key,
        group_assignments: Vec::new(),
    })
}

/// Sort tasks in UI-friendly order:
/// 1. Open tasks before Done tasks.
/// 2. Open tasks with a deadline before open tasks without a deadline (earliest deadline first).
/// 3. Done tasks ordered by most recently completed (`done_time` desc).
pub fn sort_tasks(tasks: &mut [Task]) {
    tasks.sort_by(|a, b| {
        let status_rank = |s: TaskStatus| match s {
            TaskStatus::Open => 0u8,
            TaskStatus::Done => 1u8,
        };
        status_rank(a.status)
            .cmp(&status_rank(b.status))
            .then_with(|| match a.status {
                TaskStatus::Open => {
                    let a_has = a.limit_time > 0;
                    let b_has = b.limit_time > 0;
                    b_has
                        .cmp(&a_has)
                        .then_with(|| a.limit_time.cmp(&b.limit_time))
                        .then_with(|| a.task_id.cmp(&b.task_id))
                }
                TaskStatus::Done => b
                    .done_time
                    .cmp(&a.done_time)
                    .then_with(|| b.task_id.cmp(&a.task_id)),
            })
    });
}

/// Parse created task objects or fallback IDs returned by `/gateway/add_task.php`.
pub fn parse_created_tasks(
    raw: &Value,
    room_id: u64,
    assigned_by_account_id: u64,
    body: &str,
    assignees: &[u64],
    limit_time: i64,
    limit_type: TaskLimitType,
) -> Vec<Task> {
    let parsed = parse_my_tasks_response(raw, Some(room_id));
    if !parsed.is_empty() {
        return parsed;
    }

    let result = raw.get("result").unwrap_or(raw);
    let mut ids: Vec<u64> = Vec::new();
    if let Some(arr) = result
        .get("task_ids")
        .or_else(|| result.get("ids"))
        .and_then(Value::as_array)
    {
        for item in arr {
            if let Some(id) = value_to_u64(item).filter(|&id| id > 0) {
                ids.push(id);
            }
        }
    } else if let Some(obj) = result.as_object() {
        if let Some(id) = pick_u64(obj, &["task_id", "tid", "id"]).filter(|&id| id > 0) {
            ids.push(id);
        }
    }

    if ids.is_empty() {
        return Vec::new();
    }

    ids.into_iter()
        .enumerate()
        .map(|(idx, task_id)| Task {
            task_id,
            room_id,
            account_id: assignees
                .get(idx)
                .copied()
                .or_else(|| assignees.first().copied())
                .unwrap_or(0),
            assigned_by_account_id,
            message_id: None,
            body: body.to_string(),
            limit_time,
            limit_type,
            status: TaskStatus::Open,
            done_time: 0,
            group_key: String::new(),
            group_assignments: Vec::new(),
        })
        .collect()
}

/// Parse updated task objects returned by `/gateway/edit_task.php` or `/gateway/update_task.php`,
/// synthesizing the edited `Task` list when the server replies with `{"status":{"success":true}}`
/// without echoing `task_dat`.
fn parse_updated_tasks(
    raw: &Value,
    room_id: u64,
    task_id: u64,
    assigned_by_account_id: u64,
    body: &str,
    assignees: &[u64],
    limit_time: i64,
    limit_type: TaskLimitType,
) -> Vec<Task> {
    let parsed = parse_created_tasks(
        raw,
        room_id,
        assigned_by_account_id,
        body,
        assignees,
        limit_time,
        limit_type,
    );
    if !parsed.is_empty() {
        return parsed;
    }

    vec![Task {
        task_id,
        room_id,
        account_id: assignees.first().copied().unwrap_or(0),
        assigned_by_account_id,
        message_id: None,
        body: body.to_string(),
        limit_time,
        limit_type,
        status: TaskStatus::Open,
        done_time: 0,
        group_key: String::new(),
        group_assignments: Vec::new(),
    }]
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
    fn sort_tasks_orders_open_deadlines_before_nodate_and_done() {
        let mut tasks = vec![
            Task {
                task_id: 1,
                status: TaskStatus::Done,
                done_time: 100,
                ..Default::default()
            },
            Task {
                task_id: 2,
                status: TaskStatus::Open,
                limit_time: 0,
                ..Default::default()
            },
            Task {
                task_id: 3,
                status: TaskStatus::Open,
                limit_time: 2000,
                ..Default::default()
            },
            Task {
                task_id: 4,
                status: TaskStatus::Open,
                limit_time: 1000,
                ..Default::default()
            },
            Task {
                task_id: 5,
                status: TaskStatus::Done,
                done_time: 500,
                ..Default::default()
            },
        ];

        sort_tasks(&mut tasks);
        let ids: Vec<u64> = tasks.iter().map(|t| t.task_id).collect();
        assert_eq!(ids, vec![4, 3, 2, 5, 1]);
    }

    #[test]
    fn parse_created_tasks_supports_task_ids_and_full_task_dat() {
        let ids_only = json!({
            "status": { "success": true },
            "result": {
                "task_ids": ["7001", 7002]
            }
        });
        let created = parse_created_tasks(
            &ids_only,
            5001,
            1001,
            "Review PR #42",
            &[2002, 3003],
            1700005000,
            TaskLimitType::Time,
        );
        assert_eq!(created.len(), 2);
        assert_eq!(created[0].task_id, 7001);
        assert_eq!(created[0].account_id, 2002);
        assert_eq!(created[1].task_id, 7002);
        assert_eq!(created[1].account_id, 3003);
        assert_eq!(created[0].limit_type, TaskLimitType::Time);

        let full_dat = json!({
            "result": {
                "task_dat": {
                    "8001": {
                        "tid": 8001,
                        "rid": 5001,
                        "aid": 2002,
                        "aaid": 1001,
                        "body": "Deploy release",
                        "lt": 1700009000,
                        "ltt": "date",
                        "st": "open"
                    }
                }
            }
        });
        let parsed = parse_created_tasks(
            &full_dat,
            5001,
            1001,
            "Deploy release",
            &[2002],
            1700009000,
            TaskLimitType::Date,
        );
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].task_id, 8001);
        assert_eq!(parsed[0].body, "Deploy release");
        assert_eq!(parsed[0].limit_type, TaskLimitType::Date);
    }

    #[test]
    fn parse_my_tasks_response_handles_my_task_dat_room_nested_and_compact_schemas() {
        let payload = json!({
            "status": { "success": true },
            "result": {
                "my_task_dat": {
                    "5001": {
                        "9101": {
                            "aid": "1001",
                            "aaid": "2002",
                            "b": "Verify notification click",
                            "lt": "1700010000",
                            "ltt": "time",
                            "done": 0,
                            "mid": "18450000001"
                        },
                        "9102": {
                            "aid": 1001,
                            "from_aid": 3003,
                            "body": "Old finished task",
                            "done": 1,
                            "dt": 1700005000
                        }
                    },
                    "5002": [
                        {
                            "tid": "9201",
                            "to_aid": 1001,
                            "by_aid": 2002,
                            "msg": "Check bookmarks endpoint",
                            "limit": 1700008000,
                            "st": "open"
                        }
                    ]
                },
                "room_dat": {
                    "5003": {
                        "task_dat": {
                            "9301": {
                                "aid": 2002,
                                "aaid": 1001,
                                "body": "Task I assigned to teammate",
                                "st": "open"
                            }
                        }
                    }
                }
            }
        });

        let tasks = parse_my_tasks_response(&payload, None);
        assert_eq!(tasks.len(), 4);

        // Open tasks sorted by earliest deadline first (9201 < 9101 < 9301 no-date), then Done (9102).
        let ids: Vec<u64> = tasks.iter().map(|t| t.task_id).collect();
        assert_eq!(ids, vec![9201, 9101, 9301, 9102]);

        let t9201 = tasks.iter().find(|t| t.task_id == 9201).unwrap();
        assert_eq!(t9201.room_id, 5002);
        assert_eq!(t9201.account_id, 1001);
        assert_eq!(t9201.assigned_by_account_id, 2002);
        assert_eq!(t9201.body, "Check bookmarks endpoint");
        assert_eq!(t9201.status, TaskStatus::Open);

        let t9101 = tasks.iter().find(|t| t.task_id == 9101).unwrap();
        assert_eq!(t9101.room_id, 5001);
        assert_eq!(t9101.message_id.as_deref(), Some("18450000001"));
        assert_eq!(t9101.limit_type, TaskLimitType::Time);

        let t9301 = tasks.iter().find(|t| t.task_id == 9301).unwrap();
        assert_eq!(t9301.room_id, 5003);
        assert_eq!(t9301.assigned_by_account_id, 1001);

        let t9102 = tasks.iter().find(|t| t.task_id == 9102).unwrap();
        assert_eq!(t9102.status, TaskStatus::Done);
        assert_eq!(t9102.done_time, 1700005000);
    }

    #[test]
    fn live_task_request_builders_match_chatwork_web_index_js() {
        assert_eq!(
            build_room_tasks_query(5001, TaskStatus::Open),
            vec![("room_id", "5001".into()), ("status", "open".into())]
        );
        assert_eq!(
            build_my_tasks_query("assign", TaskStatus::Done),
            vec![("type", "assign".into()), ("status", "done".into())]
        );

        let no_limit = build_create_task_pdata("Ship v2", &[101, 202], None, TaskLimitType::None);
        assert_eq!(
            no_limit,
            json!({
                "task": "Ship v2",
                "assign": [101, 202],
                "limit_type": "none",
            })
        );
        let with_limit =
            build_create_task_pdata("Ship v2", &[101], Some(1700010000), TaskLimitType::Date);
        assert_eq!(
            with_limit,
            json!({
                "task": "Ship v2",
                "assign": [101],
                "limit_type": "date",
                "task_limit": 1700010000,
            })
        );

        assert_eq!(
            build_check_task_query(888, TaskStatus::Done),
            vec![("task_id", "888".into()), ("to", "1".into())]
        );
        assert_eq!(
            build_check_task_query(888, TaskStatus::Open),
            vec![("task_id", "888".into()), ("to", "0".into())]
        );
        assert_eq!(build_delete_task_pdata(888), json!({ "task_id": [888] }));
    }

    #[test]
    fn parse_my_tasks_response_with_status_hint_classifies_done_time_and_hint_accurately() {
        // Live `load_task.php?status=done` payload omitting explicit `status`/`st`/`done` keys.
        let done_payload = json!({
            "status": { "success": true },
            "result": {
                "task_dat": {
                    "7101": {
                        "aid": 1001,
                        "aaid": 2002,
                        "b": "Completed with done_time only",
                        "dt": 1700009999
                    },
                    "7102": {
                        "aid": 1001,
                        "aaid": 2002,
                        "b": "Completed inferred from status=done endpoint hint"
                    },
                    "7103": {
                        "aid": 1001,
                        "aaid": 2002,
                        "b": "Explicitly open task overrides done hint",
                        "st": "open"
                    }
                }
            }
        });

        // Without hint: `dt > 0` (7101) is Done, 7102 & 7103 are Open.
        let no_hint = parse_my_tasks_response(&done_payload, Some(5001));
        assert_eq!(
            no_hint.iter().find(|t| t.task_id == 7101).unwrap().status,
            TaskStatus::Done
        );
        assert_eq!(
            no_hint.iter().find(|t| t.task_id == 7102).unwrap().status,
            TaskStatus::Open
        );
        assert_eq!(
            no_hint.iter().find(|t| t.task_id == 7103).unwrap().status,
            TaskStatus::Open
        );

        // With `Some(TaskStatus::Done)` hint: both 7101 and 7102 are Done, while explicit 7103 stays Open.
        let with_done_hint = parse_my_tasks_response_with_status_hint(
            &done_payload,
            Some(5001),
            Some(TaskStatus::Done),
        );
        assert_eq!(
            with_done_hint
                .iter()
                .find(|t| t.task_id == 7101)
                .unwrap()
                .status,
            TaskStatus::Done
        );
        assert_eq!(
            with_done_hint
                .iter()
                .find(|t| t.task_id == 7102)
                .unwrap()
                .status,
            TaskStatus::Done
        );
        assert_eq!(
            with_done_hint
                .iter()
                .find(|t| t.task_id == 7103)
                .unwrap()
                .status,
            TaskStatus::Open
        );

        // With `Some(TaskStatus::Open)` hint: `dt > 0` (7101) still classifies as Done, while 7102 stays Open.
        let with_open_hint = parse_my_tasks_response_with_status_hint(
            &done_payload,
            Some(5001),
            Some(TaskStatus::Open),
        );
        assert_eq!(
            with_open_hint
                .iter()
                .find(|t| t.task_id == 7101)
                .unwrap()
                .status,
            TaskStatus::Done
        );
        assert_eq!(
            with_open_hint
                .iter()
                .find(|t| t.task_id == 7102)
                .unwrap()
                .status,
            TaskStatus::Open
        );
    }

    #[test]
    fn parse_my_tasks_response_handles_live_tn_bid_cid_done_datetime_and_ignores_groups() {
        let live_payload = json!({
            "status": { "success": true },
            "result": {
                "task_dat": {
                    "512345678": {
                        "id": "512345678",
                        "rid": "433620062",
                        "tn": "Review PR #144 [To:22334455]",
                        "bid": "100001",
                        "aid": 22334455,
                        "lt": 1797490000,
                        "limit_type": "date",
                        "st": "open",
                        "cid": "2185308580100833280",
                        "tm": 1797400000,
                        "group_key": "uuid-open",
                        "done_datetime": "0000-00-00 00:00:00"
                    },
                    "512345679": {
                        "id": 512345679,
                        "rid": 433620062,
                        "tn": "Release v2.26.22 portable zip",
                        "bid": 100001,
                        "aid": "33445566",
                        "lt": "0",
                        "limit_type": "none",
                        "cid": "",
                        "done_datetime": "2026-12-17 14:30:00"
                    }
                },
                "groups": [
                    {
                        "group_key": "uuid-open",
                        "assignments": [
                            { "id": "999999999", "aid": 22334455, "status": "open" }
                        ]
                    }
                ]
            }
        });

        let tasks = parse_my_tasks_response(&live_payload, Some(433620062));
        assert_eq!(tasks.len(), 2, "must ignore `result.groups` summary entries");

        let open_task = tasks.iter().find(|t| t.task_id == 512345678).unwrap();
        assert_eq!(open_task.room_id, 433620062);
        assert_eq!(open_task.body, "Review PR #144 [To:22334455]");
        assert_eq!(open_task.assigned_by_account_id, 100001);
        assert_eq!(open_task.account_id, 22334455);
        assert_eq!(
            open_task.message_id.as_deref(),
            Some("2185308580100833280")
        );
        assert_eq!(open_task.limit_time, 1797490000);
        assert_eq!(open_task.limit_type, TaskLimitType::Date);
        assert_eq!(open_task.status, TaskStatus::Open);
        assert_eq!(open_task.done_time, 0);

        let done_task = tasks.iter().find(|t| t.task_id == 512345679).unwrap();
        assert_eq!(done_task.body, "Release v2.26.22 portable zip");
        assert_eq!(done_task.assigned_by_account_id, 100001);
        assert_eq!(done_task.account_id, 33445566);
        assert_eq!(done_task.message_id, None);
        assert_eq!(done_task.status, TaskStatus::Done);
        assert!(done_task.done_time > 0);

        // Even when `task_dat` is absent, `result.groups` must never synthesize blank tasks.
        let groups_only = json!({
            "result": {
                "groups": [
                    {
                        "group_key": "uuid-only",
                        "assignments": [
                            { "id": 888888, "aid": 22334455, "status": "open" }
                        ]
                    }
                ]
            }
        });
        assert!(parse_my_tasks_response(&groups_only, Some(433620062)).is_empty());
    }

    #[test]
    fn parse_my_tasks_response_attaches_result_groups_multi_assignee_assignments() {
        let payload = json!({
            "status": { "success": true },
            "result": {
                "task_dat": {
                    "6001": {
                        "id": 6001,
                        "rid": 433620062,
                        "tn": "Finalize Q4 Architecture",
                        "bid": 1001,
                        "aid": 2002,
                        "lt": 1797490000,
                        "limit_type": "date",
                        "st": "open",
                        "group_key": "grp-arch-42"
                    },
                    "6002": {
                        "id": 6002,
                        "rid": 433620062,
                        "tn": "Finalize Q4 Architecture",
                        "bid": 1001,
                        "aid": 3003,
                        "lt": 1797490000,
                        "limit_type": "date",
                        "st": "done",
                        "done_datetime": "2026-12-17 15:00:00",
                        "group_key": "grp-arch-42"
                    },
                    "6003": {
                        "id": 6003,
                        "rid": 433620062,
                        "tn": "Solo Task",
                        "bid": 1001,
                        "aid": 2002,
                        "st": "open"
                    }
                },
                "groups": [
                    {
                        "group_key": "grp-arch-42",
                        "assignments": [
                            { "id": 6001, "aid": 2002, "st": "open" },
                            { "id": "6002", "aid": "3003", "st": "done" },
                            { "id": 6009, "aid": 4004, "st": "open" }
                        ]
                    }
                ]
            }
        });

        let tasks = parse_my_tasks_response_with_status_hint(
            &payload,
            Some(433620062),
            Some(TaskStatus::Open),
        );
        assert_eq!(tasks.len(), 3, "groups must attach metadata without creating blank tasks");

        let expected_group = vec![
            TaskGroupAssignment {
                task_id: 6001,
                account_id: 2002,
                status: TaskStatus::Open,
            },
            TaskGroupAssignment {
                task_id: 6002,
                account_id: 3003,
                status: TaskStatus::Done,
            },
            TaskGroupAssignment {
                task_id: 6009,
                account_id: 4004,
                status: TaskStatus::Open,
            },
        ];

        let t6001 = tasks.iter().find(|t| t.task_id == 6001).unwrap();
        assert_eq!(t6001.group_key, "grp-arch-42");
        assert_eq!(t6001.group_assignments, expected_group);

        let t6002 = tasks.iter().find(|t| t.task_id == 6002).unwrap();
        assert_eq!(t6002.group_key, "grp-arch-42");
        assert_eq!(t6002.group_assignments, expected_group);

        let t6003 = tasks.iter().find(|t| t.task_id == 6003).unwrap();
        assert!(t6003.group_key.is_empty());
        assert!(t6003.group_assignments.is_empty());
    }

    #[tokio::test]
    async fn update_task_payload_builder_and_validation() {
        assert_eq!(
            build_edit_task_query(5001, 777),
            vec![("room_id", "5001".into()), ("task_id", "777".into())]
        );
        assert_eq!(
            build_edit_task_pdata("Updated body", &[101, 202], Some(1797490000), TaskLimitType::Time),
            json!({
                "task": "Updated body",
                "assign": [101, 202],
                "limit_type": "time",
                "task_limit": 1797490000,
            })
        );
        assert_eq!(
            build_edit_task_pdata("No deadline", &[101], None, TaskLimitType::None),
            json!({
                "task": "No deadline",
                "assign": [101],
                "limit_type": "none",
            })
        );

        let synthesized = parse_updated_tasks(
            &json!({ "status": { "success": true } }),
            5001,
            777,
            1001,
            "Updated body",
            &[2002, 3003],
            1797490000,
            TaskLimitType::Date,
        );
        assert_eq!(synthesized.len(), 1);
        assert_eq!(synthesized[0].task_id, 777);
        assert_eq!(synthesized[0].room_id, 5001);
        assert_eq!(synthesized[0].account_id, 2002);
        assert_eq!(synthesized[0].body, "Updated body");
        assert_eq!(synthesized[0].limit_type, TaskLimitType::Date);

        // Input validation guards
        let bundle = crate::session::SessionBundle::new(
            "https://www.chatwork.com",
            1001,
            "tok_12345678",
            "en",
            Vec::new(),
        );
        let client = ChatworkClient::from_session(&bundle).unwrap();
        assert!(matches!(
            client
                .update_task(0, 777, "body", &[101], None, TaskLimitType::None)
                .await,
            Err(ApiError::InvalidInput(_))
        ));
        assert!(matches!(
            client
                .update_task(5001, 0, "body", &[101], None, TaskLimitType::None)
                .await,
            Err(ApiError::InvalidInput(_))
        ));
        assert!(matches!(
            client
                .update_task(5001, 777, "   ", &[101], None, TaskLimitType::None)
                .await,
            Err(ApiError::InvalidInput(_))
        ));
        assert!(matches!(
            client
                .update_task(5001, 777, "body", &[0], None, TaskLimitType::None)
                .await,
            Err(ApiError::InvalidInput(_))
        ));
    }
}
