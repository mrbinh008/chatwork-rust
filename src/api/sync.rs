//! Realtime Sync Engine for Chatwork Internal Web Protocol.
//!
//! Runs an async Tokio background engine managed by `RealtimeSyncHandle`:
//! - Polls `/gateway/get_update.php` with exact live Chatwork Web `index.js` query parameters
//!   (`account_id={my_id}`, `last_id={last_id}`, `ver=1.80a`, `new=1`) and `pdata: {}`.
//! - If a Chatwork tenant rejects `get_update.php` with `GatewayError`, seamlessly switches
//!   to a resilient `load_chat` (active room) + periodic `init_load` (global unread/room delta)
//!   transport so realtime updates keep flowing without getting stuck in a "Reconnecting" loop.
//! - Optionally maintains a parallel WebSocket push listener (`tokio-tungstenite`) when
//!   `WsConfig` provides a trusted Chatwork/KDDI WebSocket URL.
//! - Uses exponential backoff (`1s -> 2s -> 4s -> 8s -> 16s -> 30s`) on genuine network/rate
//!   errors and resets immediately on recovery.
//! - Emits structured `SyncEvent` variants and deduplicates replayed events.

use crate::api::models::{
    parse_update_events, parse_update_info_signals, pick_i64, pick_str, pick_u64, Category,
    Contact, InitLoadData, Message, PusherConfig, Reaction, Room, Task, UpdateEvent,
    UpdateRoomSignal, WsConfig,
};
use crate::api::{ApiError, ChatworkClient, PROTOCOL_VERSION};
use crate::app::USER_AGENT;
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch, Mutex, Notify};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::{HeaderName, HeaderValue};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tracing::{debug, info, warn};

/// Exponential backoff bounds (1s ..= 30s).
pub const MIN_BACKOFF_SECS: u64 = 1;
pub const MAX_BACKOFF_SECS: u64 = 30;
/// Default interval between `/gateway/get_update.php` polls when HTTP-polling.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(3);
/// Active-room delta poll interval when running in `RoomDeltaFallback` mode.
pub const FALLBACK_ROOM_POLL_INTERVAL: Duration = Duration::from_millis(2500);
/// Global `init_load` reconciliation interval when running in `RoomDeltaFallback` mode.
pub const FALLBACK_INIT_RECONCILE_INTERVAL: Duration = Duration::from_secs(4);
/// Reconciliation poll interval when an active WebSocket/Pusher push stream is connected.
pub const WS_RECONCILE_POLL_INTERVAL: Duration = Duration::from_secs(15);
/// Minimum interval between consecutive Pusher-triggered `get_update.php` fetches (matches `CW.watch()`).
const PUSHER_FETCH_THROTTLE: Duration = Duration::from_millis(500);
/// Minimum interval between lightweight `init_load` metadata/unread reconciliations triggered by `get_update.php`.
const GET_UPDATE_INIT_RECONCILE_THROTTLE: Duration = Duration::from_secs(2);
/// Periodic Pusher Protocol 7 ping interval to keep the realtime push socket warm.
const PUSHER_PING_INTERVAL: Duration = Duration::from_secs(60);

const MAX_DEDUP_KEYS: usize = 4_096;
const MAX_BACKGROUND_ROOM_FETCHES_PER_TICK: usize = 5;

/// Realtime synchronization events emitted to the UI / application loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncEvent {
    NewMessages {
        room_id: u64,
        messages: Vec<Message>,
    },
    EditedMessage {
        room_id: u64,
        message: Message,
    },
    DeletedMessage {
        room_id: u64,
        message_id: String,
    },
    ReactionUpdated {
        room_id: u64,
        message_id: String,
        reactions: Vec<Reaction>,
    },
    RoomUpdated {
        room: Room,
    },
    RoomRemoved {
        room_id: u64,
    },
    TaskUpdated {
        room_id: u64,
        tasks: Vec<Task>,
    },
    TaskRemoved {
        room_id: u64,
        task_id: u64,
    },
    UnreadChanged {
        room_id: u64,
        unread_num: u32,
        mention_num: u32,
        mytask_num: u32,
    },
    CategoriesUpdated {
        categories: Vec<Category>,
    },
    ContactUpdated {
        contact: Contact,
    },
    SessionExpired {
        reason: String,
    },
    Connected,
    Disconnected {
        reason: String,
        retry_in_secs: u64,
        attempt: u32,
    },
}

/// Configuration for starting `RealtimeSyncHandle`.
#[derive(Debug, Clone)]
pub struct SyncConfig {
    pub initial_last_id: String,
    pub initial_last_update_time: i64,
    pub initial_update_info: Value,
    pub pusher_config: Option<PusherConfig>,
    pub ws_config: Option<WsConfig>,
    pub poll_interval: Duration,
    pub active_room_id: Option<u64>,
    /// Initial room snapshot from `init_load` used to detect background room activity
    /// immediately on the first reconciliation poll without waiting for a second seed pass.
    pub initial_rooms: Vec<Room>,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            initial_last_id: String::new(),
            initial_last_update_time: 0,
            initial_update_info: Value::Null,
            pusher_config: None,
            ws_config: None,
            poll_interval: DEFAULT_POLL_INTERVAL,
            active_room_id: None,
            initial_rooms: Vec::new(),
        }
    }
}

impl SyncConfig {
    /// Build a `SyncConfig` directly from the snapshot returned by `ChatworkClient::init_load`.
    pub fn from_init_load(data: &InitLoadData) -> Self {
        let ws_config = data
            .ws_config
            .url
            .as_deref()
            .filter(|u| is_trusted_ws_url(u))
            .map(|_| data.ws_config.clone());
        let pusher_config = data
            .pusher
            .clone()
            .filter(|p| build_pusher_ws_url(p).is_some());
        Self {
            initial_last_id: data.initial_last_id.clone(),
            initial_last_update_time: data.ws_config.last_update_time,
            initial_update_info: data.raw_update_info.clone(),
            pusher_config,
            ws_config,
            poll_interval: DEFAULT_POLL_INTERVAL,
            active_room_id: None,
            initial_rooms: data.rooms.clone(),
        }
    }
}

/// Deterministic exponential backoff calculator clamped to `[min_delay, max_delay]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExponentialBackoff {
    min_delay: Duration,
    max_delay: Duration,
    attempt: u32,
}

impl Default for ExponentialBackoff {
    fn default() -> Self {
        Self::new(
            Duration::from_secs(MIN_BACKOFF_SECS),
            Duration::from_secs(MAX_BACKOFF_SECS),
        )
    }
}

impl ExponentialBackoff {
    pub fn new(min_delay: Duration, max_delay: Duration) -> Self {
        let min = min_delay.max(Duration::from_millis(100));
        let max = max_delay.max(min);
        Self {
            min_delay: min,
            max_delay: max,
            attempt: 0,
        }
    }

    /// Compute the backoff duration for a zero-based failure `attempt` (`0 -> 1s`, `1 -> 2s`, ..., `5+ -> 30s`).
    pub fn delay_for_attempt(&self, attempt: u32) -> Duration {
        let shift = attempt.min(16);
        let factor = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
        self.min_delay
            .checked_mul(factor)
            .unwrap_or(self.max_delay)
            .min(self.max_delay)
    }

    /// Advance the failure counter and return the next backoff duration.
    pub fn next_delay(&mut self) -> Duration {
        let delay = self.delay_for_attempt(self.attempt);
        self.attempt = self.attempt.saturating_add(1);
        delay
    }

    /// Reset backoff state after a successful connection / poll.
    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    /// Number of consecutive failures recorded since the last reset.
    pub fn attempts(&self) -> u32 {
        self.attempt
    }
}

/// Bounded ring-set deduplicator preventing replayed poll windows or dual WS+HTTP
/// delivery from emitting duplicate message notifications.
#[derive(Debug, Default)]
pub struct EventDeduplicator {
    max_entries: usize,
    seen_new: HashSet<(u64, String)>,
    new_order: VecDeque<(u64, String)>,
    seen_edits: HashSet<(u64, String, i64, u64)>,
    edit_order: VecDeque<(u64, String, i64, u64)>,
    seen_deletes: HashSet<(u64, String)>,
    delete_order: VecDeque<(u64, String)>,
}

impl EventDeduplicator {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(64),
            ..Default::default()
        }
    }

    pub fn record_new_message(&mut self, room_id: u64, message_id: &str) -> bool {
        let key = (room_id, message_id.to_string());
        if !self.seen_new.insert(key.clone()) {
            return false;
        }
        self.new_order.push_back(key);
        while self.new_order.len() > self.max_entries {
            if let Some(old) = self.new_order.pop_front() {
                self.seen_new.remove(&old);
            }
        }
        true
    }

    pub fn record_edited_message(&mut self, msg: &Message) -> bool {
        let key = (
            msg.room_id,
            msg.message_id.clone(),
            msg.update_time,
            fnv1a64(msg.body.as_bytes()),
        );
        if !self.seen_edits.insert(key.clone()) {
            return false;
        }
        self.edit_order.push_back(key);
        while self.edit_order.len() > self.max_entries {
            if let Some(old) = self.edit_order.pop_front() {
                self.seen_edits.remove(&old);
            }
        }
        true
    }

    pub fn record_deleted_message(&mut self, room_id: u64, message_id: &str) -> bool {
        let key = (room_id, message_id.to_string());
        if !self.seen_deletes.insert(key.clone()) {
            return false;
        }
        self.delete_order.push_back(key);
        while self.delete_order.len() > self.max_entries {
            if let Some(old) = self.delete_order.pop_front() {
                self.seen_deletes.remove(&old);
            }
        }
        true
    }
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Cursor values extracted from `init_load` / `get_update` responses for Chatwork polling.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateCursor {
    pub last_id: String,
    pub version: u64,
    pub last_update_time: i64,
}

impl UpdateCursor {
    /// Extract `last_id`, `version`, and `last_update_time` from a gateway response or `update_info`.
    ///
    /// Prioritizes top-level `result.last_id` (Chatwork's opaque `<6d>_<37d>` cursor) so nested
    /// numeric fields such as `update_info.num` never overwrite a valid `last_id`.
    pub fn merge_from_value(&mut self, raw: &Value) {
        let result = raw.get("result").unwrap_or(raw);
        let candidates = [
            Some(result),
            result.get("update_info"),
            result.get("data"),
        ];

        let next_last_id = candidates
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
            .map(|o| pick_str(o, &["last_id"]))
            .find(|s| !s.is_empty() && s != "0")
            .or_else(|| {
                candidates
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_object)
                    .map(|o| pick_str(o, &["last_update_id", "update_id", "num"]))
                    .find(|s| !s.is_empty() && s != "0")
            });
        if let Some(lid) = next_last_id {
            self.last_id = lid;
        }

        for candidate in candidates.into_iter().flatten() {
            let Some(obj) = candidate.as_object() else {
                continue;
            };
            if let Some(ver) = pick_u64(obj, &["version", "ver", "v"]) {
                if ver > self.version {
                    self.version = ver;
                }
            }
            if let Some(ts) = pick_i64(obj, &["last_update_time", "update_time", "lt", "server_time"]) {
                if ts > self.last_update_time {
                    self.last_update_time = ts;
                }
            }
        }
    }

    pub fn effective_last_id(&self) -> String {
        if !self.last_id.is_empty() {
            self.last_id.clone()
        } else if self.last_update_time > 0 {
            self.last_update_time.to_string()
        } else {
            "0".to_string()
        }
    }
}

/// Decoded batch produced from a `get_update.php` response or WebSocket push frame.
#[derive(Debug, Clone, Default)]
pub struct ParsedUpdateBatch {
    pub next_last_update_time: Option<i64>,
    pub next_update_info: Option<Value>,
    pub events: Vec<SyncEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SyncPollTransport {
    /// Primary Chatwork `/gateway/get_update.php` with `account_id`, `last_id`, `ver=1.80a`, `new=1`, `pdata: {}`.
    GetUpdatePhp,
    /// Resilient fallback using `load_chat` (active room) + periodic `init_load` (global unread/room diffs).
    RoomDeltaFallback,
}

/// Build the exact query parameters used by live Chatwork Web `index.js` for `/gateway/get_update.php`.
pub fn build_get_update_query(my_id: u64, cursor: &UpdateCursor) -> Vec<(&'static str, String)> {
    vec![
        ("account_id", my_id.to_string()),
        ("last_id", cursor.effective_last_id()),
        ("ver", PROTOCOL_VERSION.to_string()),
        ("new", "1".to_string()),
    ]
}

enum SyncCommand {
    SetActiveRoom(Option<u64>),
    ForcePollNow,
    Stop,
}

/// Lifecycle handle for the background Realtime Sync engine.
///
/// Dropping this handle automatically signals the background HTTP polling & WebSocket tasks
/// to shut down cleanly.
pub struct RealtimeSyncHandle {
    shutdown_tx: watch::Sender<bool>,
    command_tx: mpsc::UnboundedSender<SyncCommand>,
    task_handle: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for RealtimeSyncHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RealtimeSyncHandle")
            .field("running", &self.is_running())
            .finish()
    }
}

impl RealtimeSyncHandle {
    /// Spawn the realtime sync engine and return `(handle, receiver)` for consuming `SyncEvent`s.
    #[allow(dead_code)]
    pub fn start(
        client: ChatworkClient,
        config: SyncConfig,
    ) -> (Self, mpsc::UnboundedReceiver<SyncEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let handle = Self::start_with_sender(client, config, tx);
        (handle, rx)
    }

    /// Spawn the realtime sync engine pushing `SyncEvent`s into an existing `UnboundedSender`.
    pub fn start_with_sender(
        client: ChatworkClient,
        config: SyncConfig,
        event_tx: mpsc::UnboundedSender<SyncEvent>,
    ) -> Self {
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (command_tx, command_rx) = mpsc::unbounded_channel();

        let task_handle = tokio::spawn(run_sync_supervisor(
            client,
            config,
            event_tx,
            shutdown_rx,
            command_rx,
        ));

        Self {
            shutdown_tx,
            command_tx,
            task_handle: Some(task_handle),
        }
    }

    /// Inform the sync engine which room is currently focused so sync prioritizes it.
    pub fn set_active_room(&self, room_id: Option<u64>) {
        let _ = self.command_tx.send(SyncCommand::SetActiveRoom(room_id));
    }

    /// Trigger an immediate out-of-band sync poll (e.g. when network comes back or user clicks Refresh).
    pub fn trigger_sync_now(&self) {
        let _ = self.command_tx.send(SyncCommand::ForcePollNow);
    }

    /// Returns `true` if the background sync supervisor task has not finished yet.
    pub fn is_running(&self) -> bool {
        self.task_handle
            .as_ref()
            .map(|h| !h.is_finished())
            .unwrap_or(false)
    }

    /// Gracefully stop the sync engine and abort its supervisor task.
    pub fn stop(&mut self) {
        let _ = self.shutdown_tx.send(true);
        let _ = self.command_tx.send(SyncCommand::Stop);
        if let Some(handle) = self.task_handle.take() {
            handle.abort();
        }
    }
}

impl Drop for RealtimeSyncHandle {
    fn drop(&mut self) {
        let _ = self.shutdown_tx.send(true);
        let _ = self.command_tx.send(SyncCommand::Stop);
    }
}

fn is_get_update_unsupported_err(err: &ApiError) -> bool {
    matches!(
        err,
        ApiError::GatewayError { .. }
            | ApiError::HttpStatus {
                status: 400 | 404 | 405,
                ..
            }
    )
}

async fn run_sync_supervisor(
    client: ChatworkClient,
    config: SyncConfig,
    event_tx: mpsc::UnboundedSender<SyncEvent>,
    mut shutdown_rx: watch::Receiver<bool>,
    mut command_rx: mpsc::UnboundedReceiver<SyncCommand>,
) {
    let dedup = Arc::new(Mutex::new(EventDeduplicator::new(MAX_DEDUP_KEYS)));
    let ws_connected = Arc::new(AtomicBool::new(false));
    let push_wake = Arc::new(Notify::new());

    // Prefer Chatwork's live Pusher Protocol 7 push channel when `init_load.php` provides `pusher`;
    // otherwise fall back to any trusted Chatwork WS endpoint in `ws_config`.
    let ws_handle = if let Some(pusher_cfg) = config
        .pusher_config
        .clone()
        .filter(|p| build_pusher_ws_url(p).is_some())
    {
        let p_client = client.clone();
        let p_tx = event_tx.clone();
        let p_shutdown = shutdown_rx.clone();
        let p_flag = ws_connected.clone();
        let p_wake = push_wake.clone();
        Some(tokio::spawn(async move {
            run_pusher_listener(p_client, pusher_cfg, p_tx, p_shutdown, p_flag, p_wake).await;
        }))
    } else if let Some(ws_cfg) = config
        .ws_config
        .clone()
        .filter(|w| w.url.as_deref().map(is_trusted_ws_url).unwrap_or(false))
    {
        let ws_client = client.clone();
        let ws_tx = event_tx.clone();
        let ws_shutdown = shutdown_rx.clone();
        let ws_dedup = dedup.clone();
        let ws_flag = ws_connected.clone();
        Some(tokio::spawn(async move {
            run_ws_listener(ws_client, ws_cfg, ws_tx, ws_shutdown, ws_dedup, ws_flag).await;
        }))
    } else {
        None
    };

    let mut cursor = UpdateCursor {
        last_id: String::new(),
        version: 0,
        last_update_time: config.initial_last_update_time,
    };
    cursor.merge_from_value(&config.initial_update_info);
    let seeded_last_id = config.initial_last_id.trim();
    if !seeded_last_id.is_empty() && seeded_last_id != "0" {
        cursor.last_id = seeded_last_id.to_string();
    }

    let mut active_room_id = config.active_room_id;
    let mut transport = SyncPollTransport::GetUpdatePhp;
    let mut backoff = ExponentialBackoff::default();
    let mut is_connected = false;
    let base_poll = config.poll_interval.max(Duration::from_secs(1));

    // State used for tracking room cursors and `SyncPollTransport::RoomDeltaFallback`.
    let mut last_msg_by_room: HashMap<u64, String> = HashMap::new();
    let mut room_snapshot: HashMap<u64, Room> = HashMap::new();
    for room in &config.initial_rooms {
        if !room.last_message_id.is_empty() {
            last_msg_by_room.insert(room.room_id, room.last_message_id.clone());
        }
        room_snapshot.insert(room.room_id, room.clone());
    }
    let mut last_init_reconcile: Option<Instant> = if room_snapshot.is_empty() {
        None
    } else {
        Some(Instant::now())
    };
    let mut last_get_update_reconcile: Option<Instant> = None;
    let mut pending_meta_reconcile = false;
    let mut pending_categories_reconcile = false;
    let mut pending_contacts_reconcile = false;

    loop {
        if *shutdown_rx.borrow() || event_tx.is_closed() {
            break;
        }

        // Drain any pending control commands before polling.
        while let Ok(cmd) = command_rx.try_recv() {
            match cmd {
                SyncCommand::SetActiveRoom(rid) => active_room_id = rid,
                SyncCommand::ForcePollNow => {
                    last_init_reconcile = None;
                }
                SyncCommand::Stop => {
                    if let Some(h) = &ws_handle {
                        h.abort();
                    }
                    return;
                }
            }
        }

        let poll_started = Instant::now();
        let poll_outcome: Result<Vec<SyncEvent>, ApiError> = match transport {
            SyncPollTransport::GetUpdatePhp => {
                const GET_UPDATE_HEADERS: &[(&str, &str)] = &[
                    ("X-Requested-With", "XMLHttpRequest"),
                    ("x-cw-task-edit-multi-enabled", "true"),
                ];
                let query = build_get_update_query(client.my_id(), &cursor);
                let raw_res = client
                    .post_gateway_with_headers(
                        "get_update.php",
                        &query,
                        json!({}),
                        GET_UPDATE_HEADERS,
                    )
                    .await;

                match raw_res {
                    Ok(raw) => {
                        cursor.merge_from_value(&raw);
                        let batch = {
                            let mut guard = dedup.lock().await;
                            parse_get_update_response(
                                &raw,
                                client.my_id(),
                                client.base_url(),
                                &mut guard,
                            )
                        };
                        if let Some(ts) = batch.next_last_update_time {
                            if ts > cursor.last_update_time {
                                cursor.last_update_time = ts;
                            }
                        }

                        // Parse live Chatwork Web `result.update_info.room` compact signal map
                        // (`i`, `lt`, `a`, `rd`, `s`, `p`/`d`/`m`/`t`, `cd`, `ce`, `reaction`, `received_mention`, `tc`/`te`/`td`).
                        let signals = parse_update_info_signals(&raw);

                        let mut rooms_with_inline_msgs: HashSet<u64> = HashSet::new();
                        let mut fetch_targets: HashMap<u64, RoomSignalFetchTarget> = HashMap::new();
                        let mut immediate_deletes_and_removals: Vec<SyncEvent> = Vec::new();
                        let mut task_refresh_rooms: Vec<u64> = Vec::new();
                        let mut task_refresh_seen: HashSet<u64> = HashSet::new();

                        if signals.categories_changed {
                            pending_meta_reconcile = true;
                            pending_categories_reconcile = true;
                        }
                        if signals.contacts_changed {
                            pending_meta_reconcile = true;
                            pending_contacts_reconcile = true;
                        }

                        // 1. Collect inline events from legacy `room_dat` payloads (if any).
                        for ev in &batch.events {
                            match ev {
                                SyncEvent::NewMessages { room_id, messages } => {
                                    rooms_with_inline_msgs.insert(*room_id);
                                    if let Some(newest) = messages
                                        .iter()
                                        .max_by_key(|m| (m.send_time, m.numeric_id()))
                                    {
                                        last_msg_by_room
                                            .insert(*room_id, newest.message_id.clone());
                                    }
                                }
                                SyncEvent::UnreadChanged {
                                    room_id,
                                    unread_num,
                                    mention_num,
                                    mytask_num,
                                } => {
                                    let prev = room_snapshot.get(room_id).cloned();
                                    let prev_unread =
                                        prev.as_ref().map(|r| r.unread_num).unwrap_or(0);
                                    let prev_mention =
                                        prev.as_ref().map(|r| r.mention_num).unwrap_or(0);
                                    let unread_delta = unread_num.saturating_sub(prev_unread);
                                    let mention_delta = mention_num.saturating_sub(prev_mention);
                                    if unread_delta > 0 || mention_delta > 0 {
                                        let entry = fetch_targets.entry(*room_id).or_insert_with(|| {
                                            RoomSignalFetchTarget::new(*room_id, prev)
                                        });
                                        entry.unread_delta = entry.unread_delta.max(unread_delta);
                                        entry.mention_delta =
                                            entry.mention_delta.max(mention_delta);
                                        entry.latest_update_time =
                                            entry.latest_update_time.max(cursor.last_update_time);
                                        entry.signal_info_or_new = true;
                                    }
                                    if let Some(entry) = room_snapshot.get_mut(room_id) {
                                        entry.unread_num = *unread_num;
                                        entry.mention_num = *mention_num;
                                        entry.mytask_num = *mytask_num;
                                    }
                                }
                                SyncEvent::RoomUpdated { room } => {
                                    if let Some(prev) = room_snapshot.get(&room.room_id).cloned() {
                                        let unread_delta =
                                            room.unread_num.saturating_sub(prev.unread_num);
                                        let mention_delta =
                                            room.mention_num.saturating_sub(prev.mention_num);
                                        let msg_count_grew = room.message_num > prev.message_num;
                                        let last_id_grew = !room.last_message_id.is_empty()
                                            && room.last_message_id != prev.last_message_id;
                                        let active_updated = Some(room.room_id) == active_room_id
                                            && room.last_update_time > prev.last_update_time;
                                        if unread_delta > 0
                                            || mention_delta > 0
                                            || msg_count_grew
                                            || last_id_grew
                                            || active_updated
                                        {
                                            let entry = fetch_targets
                                                .entry(room.room_id)
                                                .or_insert_with(|| {
                                                    RoomSignalFetchTarget::new(
                                                        room.room_id,
                                                        Some(prev),
                                                    )
                                                });
                                            entry.unread_delta =
                                                entry.unread_delta.max(unread_delta);
                                            entry.mention_delta =
                                                entry.mention_delta.max(mention_delta);
                                            entry.latest_update_time = entry
                                                .latest_update_time
                                                .max(room.last_update_time)
                                                .max(cursor.last_update_time);
                                            entry.signal_info_or_new = true;
                                        }
                                    }
                                    room_snapshot.insert(room.room_id, room.clone());
                                }
                                SyncEvent::RoomRemoved { room_id } => {
                                    room_snapshot.remove(room_id);
                                    last_msg_by_room.remove(room_id);
                                }
                                _ => {}
                            }
                        }

                        // 2. Process live compact `result.update_info.room` signals.
                        for sig in &signals.room_signals {
                            if sig.removed {
                                room_snapshot.remove(&sig.room_id);
                                last_msg_by_room.remove(&sig.room_id);
                                fetch_targets.remove(&sig.room_id);
                                immediate_deletes_and_removals
                                    .push(SyncEvent::RoomRemoved { room_id: sig.room_id });
                                continue;
                            }

                            if !sig.deleted_msg_ids.is_empty() {
                                let mut guard = dedup.lock().await;
                                for mid in &sig.deleted_msg_ids {
                                    if guard.record_deleted_message(sig.room_id, mid) {
                                        immediate_deletes_and_removals.push(
                                            SyncEvent::DeletedMessage {
                                                room_id: sig.room_id,
                                                message_id: mid.clone(),
                                            },
                                        );
                                    }
                                }
                            }

                            if sig.tasks_changed && task_refresh_seen.insert(sig.room_id) {
                                task_refresh_rooms.push(sig.room_id);
                            }

                            if sig.added || sig.meta_or_pin_changed || sig.info_changed {
                                pending_meta_reconcile = true;
                            }

                            let signal_info_or_new = sig.info_changed
                                || sig.added
                                || sig.last_update_time > 0
                                || !sig.mention_msg_ids.is_empty();
                            let needs_msg_fetch = signal_info_or_new
                                || !sig.edited_msg_ids.is_empty()
                                || !sig.reaction_msg_ids.is_empty();

                            if needs_msg_fetch && !rooms_with_inline_msgs.contains(&sig.room_id) {
                                let prev = room_snapshot.get(&sig.room_id).cloned();
                                let entry = fetch_targets.entry(sig.room_id).or_insert_with(|| {
                                    RoomSignalFetchTarget::new(sig.room_id, prev)
                                });
                                entry.merge_room_signal(sig);
                            }
                        }

                        // 3. Prioritize active room FIRST, then mentions, then info/new/edits/reactions.
                        let mut prioritized_targets: Vec<RoomSignalFetchTarget> = fetch_targets
                            .into_values()
                            .filter(|t| !rooms_with_inline_msgs.contains(&t.room_id))
                            .collect();
                        prioritized_targets.sort_by(|a, b| {
                            (Some(b.room_id) == active_room_id)
                                .cmp(&(Some(a.room_id) == active_room_id))
                                .then_with(|| {
                                    (!b.mention_msg_ids.is_empty() || b.mention_delta > 0).cmp(&(
                                        !a.mention_msg_ids.is_empty() || a.mention_delta > 0
                                    ))
                                })
                                .then_with(|| b.signal_info_or_new.cmp(&a.signal_info_or_new))
                                .then_with(|| b.latest_update_time.cmp(&a.latest_update_time))
                                .then_with(|| a.room_id.cmp(&b.room_id))
                        });
                        prioritized_targets.truncate(MAX_BACKGROUND_ROOM_FETCHES_PER_TICK);
                        task_refresh_rooms.truncate(MAX_BACKGROUND_ROOM_FETCHES_PER_TICK);

                        // 4. Concurrently fetch signaled rooms' messages (`load_chat`) & tasks (`get_room_tasks`).
                        let (msg_fetch_res, task_events_res) = tokio::join!(
                            fetch_signaled_rooms_concurrent(
                                &client,
                                &prioritized_targets,
                                active_room_id,
                                &dedup,
                                &mut last_msg_by_room,
                                &mut room_snapshot,
                            ),
                            fetch_signaled_room_tasks_concurrent(&client, &task_refresh_rooms),
                        );

                        match (msg_fetch_res, task_events_res) {
                            (Err(err @ ApiError::SessionExpired(_)), _)
                            | (_, Err(err @ ApiError::SessionExpired(_))) => Err(err),
                            (msg_res, task_res) => {
                                let mut final_events: Vec<SyncEvent> = Vec::new();
                                // Emit `NewMessages` / `EditedMessage` / `ReactionUpdated` FIRST so
                                // UI renders active messages & fires rich desktop notifications
                                // BEFORE `UnreadChanged` / `RoomUpdated` reconcile badges!
                                if let Ok(fetched_events) = msg_res {
                                    final_events.extend(fetched_events);
                                }
                                final_events.extend(immediate_deletes_and_removals);
                                if let Ok(task_events) = task_res {
                                    final_events.extend(task_events);
                                }
                                final_events.extend(batch.events);

                                // 5. Throttled lightweight `init_load` reconciliation (max once per 2s)
                                // so sidebar unread/read clears (from other devices), pins, new rooms,
                                // categories, and contacts stay 100% synchronized with Chatwork server.
                                let reconcile_due = pending_meta_reconcile
                                    && last_get_update_reconcile
                                        .map(|t| t.elapsed() >= GET_UPDATE_INIT_RECONCILE_THROTTLE)
                                        .unwrap_or(true);
                                let mut reconcile_fatal: Option<ApiError> = None;
                                if reconcile_due {
                                    match client.init_load().await {
                                        Ok(init_data) => {
                                            last_get_update_reconcile = Some(Instant::now());
                                            pending_meta_reconcile = false;
                                            let diff_events = diff_init_load_rooms(
                                                &mut room_snapshot,
                                                &init_data.rooms,
                                            );
                                            final_events.extend(diff_events);
                                            if pending_categories_reconcile {
                                                pending_categories_reconcile = false;
                                                final_events.push(SyncEvent::CategoriesUpdated {
                                                    categories: init_data.categories,
                                                });
                                            }
                                            if pending_contacts_reconcile {
                                                pending_contacts_reconcile = false;
                                                for contact in init_data.contacts.into_values() {
                                                    final_events
                                                        .push(SyncEvent::ContactUpdated { contact });
                                                }
                                            }
                                        }
                                        Err(err @ ApiError::SessionExpired(_)) => {
                                            reconcile_fatal = Some(err);
                                        }
                                        Err(err) => {
                                            debug!(
                                                "Deferred get_update init_load reconcile failed (will retry): {}",
                                                err
                                            );
                                        }
                                    }
                                }

                                if let Some(err) = reconcile_fatal {
                                    Err(err)
                                } else {
                                    Ok(final_events)
                                }
                            }
                        }
                    }
                    Err(err) if is_get_update_unsupported_err(&err) => {
                        let next_transport = SyncPollTransport::RoomDeltaFallback;
                        info!(
                            "Realtime sync transport {:?} rejected by Chatwork ({}); switching to {:?}",
                            transport, err, next_transport
                        );
                        transport = next_transport;
                        // Retry immediately on the fallback transport without entering backoff.
                        continue;
                    }
                    Err(err) => Err(err),
                }
            }
            SyncPollTransport::RoomDeltaFallback => {
                poll_via_room_delta_fallback(
                    &client,
                    active_room_id,
                    &dedup,
                    &mut last_msg_by_room,
                    &mut room_snapshot,
                    &mut last_init_reconcile,
                )
                .await
            }
        };

        let sleep_duration = match poll_outcome {
            Ok(events) => {
                backoff.reset();
                if !is_connected {
                    is_connected = true;
                    let _ = event_tx.send(SyncEvent::Connected);
                }

                for ev in events {
                    if event_tx.send(ev).is_err() {
                        if let Some(h) = &ws_handle {
                            h.abort();
                        }
                        return;
                    }
                }

                let base_wait = if ws_connected.load(Ordering::Relaxed) {
                    WS_RECONCILE_POLL_INTERVAL
                } else if transport == SyncPollTransport::RoomDeltaFallback {
                    FALLBACK_ROOM_POLL_INTERVAL
                } else {
                    base_poll
                };
                if pending_meta_reconcile && transport == SyncPollTransport::GetUpdatePhp {
                    base_wait.min(GET_UPDATE_INIT_RECONCILE_THROTTLE)
                } else {
                    base_wait
                }
            }
            Err(ApiError::SessionExpired(reason)) => {
                warn!("Realtime sync stopping: session expired ({})", reason);
                let _ = event_tx.send(SyncEvent::SessionExpired { reason });
                break;
            }
            Err(ApiError::RateLimited { retry_after_secs }) => {
                is_connected = false;
                let exp_delay = backoff.next_delay();
                let wait =
                    exp_delay.max(Duration::from_secs(retry_after_secs.clamp(1, MAX_BACKOFF_SECS)));
                let attempt = backoff.attempts();
                warn!(
                    "Realtime sync rate-limited (attempt {}), retrying in {}s",
                    attempt,
                    wait.as_secs()
                );
                let _ = event_tx.send(SyncEvent::Disconnected {
                    reason: format!("Rate limited (retry after {retry_after_secs}s)"),
                    retry_in_secs: wait.as_secs(),
                    attempt,
                });
                wait
            }
            Err(err) => {
                is_connected = false;
                let wait = backoff.next_delay();
                let attempt = backoff.attempts();
                warn!(
                    "Realtime sync poll failed via {:?} (attempt {}): {} — retrying in {}s",
                    transport,
                    attempt,
                    err,
                    wait.as_secs()
                );
                let _ = event_tx.send(SyncEvent::Disconnected {
                    reason: err.to_string(),
                    retry_in_secs: wait.as_secs(),
                    attempt,
                });
                wait
            }
        };

        // Interruptible sleep listening for Pusher push wakeups, shutdown, active room switch,
        // or manual sync trigger.
        let woken_by_push = tokio::select! {
            _ = tokio::time::sleep(sleep_duration) => false,
            _ = push_wake.notified() => {
                last_init_reconcile = None;
                debug!("Realtime sync woken immediately by Pusher push");
                true
            }
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
                false
            }
            cmd = command_rx.recv() => {
                match cmd {
                    Some(SyncCommand::SetActiveRoom(rid)) => {
                        active_room_id = rid;
                        false
                    }
                    Some(SyncCommand::ForcePollNow) => {
                        last_init_reconcile = None;
                        debug!("Realtime sync woken immediately by ForcePollNow");
                        false
                    }
                    Some(SyncCommand::Stop) | None => break,
                }
            }
        };

        // Throttle Pusher-triggered bursts to at most 1 fetch per 500ms (matching live `CW.watch()`).
        if woken_by_push {
            let elapsed = poll_started.elapsed();
            if elapsed < PUSHER_FETCH_THROTTLE {
                let remain = PUSHER_FETCH_THROTTLE - elapsed;
                tokio::select! {
                    _ = tokio::time::sleep(remain) => {}
                    changed = shutdown_rx.changed() => {
                        if changed.is_err() || *shutdown_rx.borrow() {
                            break;
                        }
                    }
                }
            }
        }
    }

    if let Some(h) = &ws_handle {
        h.abort();
    }
    debug!("Realtime sync supervisor stopped cleanly");
}

/// Resilient fallback sync step when `/gateway/get_update.php` is unavailable on a tenant:
/// - Polls incremental messages for `active_room_id` via `client.load_chat`.
/// - Periodically reconciles room unread/mention badges & room metadata via `client.init_load`.
async fn poll_via_room_delta_fallback(
    client: &ChatworkClient,
    active_room_id: Option<u64>,
    dedup: &Arc<Mutex<EventDeduplicator>>,
    last_msg_by_room: &mut HashMap<u64, String>,
    room_snapshot: &mut HashMap<u64, Room>,
    last_init_reconcile: &mut Option<Instant>,
) -> Result<Vec<SyncEvent>, ApiError> {
    let mut events = Vec::new();
    let mut succeeded_any = false;

    // 1. Poll focused room messages incrementally.
    if let Some(rid) = active_room_id.filter(|&id| id > 0) {
        let last_seen = last_msg_by_room.get(&rid).cloned();
        let is_bootstrap_for_room = last_seen.is_none();
        match client.load_chat(rid, None, last_seen.as_deref(), 30).await {
            Ok(resp) => {
                succeeded_any = true;
                if let Some(newest_id) = resp
                    .messages
                    .iter()
                    .max_by_key(|m| (m.send_time, m.numeric_id()))
                    .map(|m| m.message_id.clone())
                {
                    last_msg_by_room.insert(rid, newest_id);
                }

                let mut guard = dedup.lock().await;
                if is_bootstrap_for_room {
                    // Seed dedup with messages already visible in the initial load so we don't
                    // fire false toast notifications for historical chat messages.
                    for msg in &resp.messages {
                        guard.record_new_message(rid, &msg.message_id);
                        if msg.is_edited() {
                            guard.record_edited_message(msg);
                        }
                    }
                } else {
                    let mut fresh_new = Vec::new();
                    for msg in resp.messages {
                        if msg.is_deleted {
                            if guard.record_deleted_message(rid, &msg.message_id) {
                                events.push(SyncEvent::DeletedMessage {
                                    room_id: rid,
                                    message_id: msg.message_id,
                                });
                            }
                        } else if msg.is_edited() {
                            if guard.record_edited_message(&msg) {
                                events.push(SyncEvent::EditedMessage {
                                    room_id: rid,
                                    message: msg,
                                });
                            }
                        } else if guard.record_new_message(rid, &msg.message_id) {
                            fresh_new.push(msg);
                        }
                    }
                    if !fresh_new.is_empty() {
                        fresh_new.sort_by_key(|m| (m.send_time, m.numeric_id()));
                        events.push(SyncEvent::NewMessages {
                            room_id: rid,
                            messages: fresh_new,
                        });
                    }
                }
            }
            Err(err @ ApiError::SessionExpired(_)) => return Err(err),
            Err(err) => {
                debug!("Fallback load_chat poll for room {} failed: {}", rid, err);
                // Let periodic init_load below confirm whether session/network is healthy.
            }
        }
    }

    // 2. Periodically reconcile all rooms & unread counts via `init_load`.
    let should_reconcile = match *last_init_reconcile {
        None => true,
        Some(prev) => prev.elapsed() >= FALLBACK_INIT_RECONCILE_INTERVAL,
    };

    if should_reconcile || !succeeded_any {
        let init_data = client.init_load().await?;
        *last_init_reconcile = Some(Instant::now());

        // Identify background rooms whose unread/mention/last_message_id increased BEFORE
        // updating `room_snapshot`, then fetch their latest 1-3 messages so desktop
        // notifications receive real sender names, message text, and `#!rid{room}-{msg}` targets.
        let bg_signals =
            detect_rooms_with_new_activity(room_snapshot, &init_data.rooms, active_room_id);
        let diff_events = diff_init_load_rooms(room_snapshot, &init_data.rooms);

        let bg_events =
            fetch_background_rooms_concurrent(client, &bg_signals, dedup, last_msg_by_room)
                .await?;
        events.extend(bg_events);
        events.extend(diff_events);
    }

    Ok(events)
}

/// Signal describing a background room whose unread count, mention count, or latest message
/// changed during a sync reconciliation pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomActivitySignal {
    pub room_id: u64,
    pub unread_delta: u32,
    pub mention_delta: u32,
    pub prev_room: Option<Room>,
    pub latest_update_time: i64,
}

/// Detect background rooms (`room_id != exclude_room_id`) with newly arrived messages by
/// comparing a fresh `init_load` room list against the previous `room_snapshot`.
///
/// Returns an empty list on the initial seed (`previous.is_empty()`) so historical unread
/// messages present at startup do not flood the user with notifications.
pub fn detect_rooms_with_new_activity(
    previous: &HashMap<u64, Room>,
    current: &[Room],
    exclude_room_id: Option<u64>,
) -> Vec<RoomActivitySignal> {
    if previous.is_empty() {
        return Vec::new();
    }

    let mut signals = Vec::new();
    for room in current {
        if Some(room.room_id) == exclude_room_id || room.is_archived {
            continue;
        }
        match previous.get(&room.room_id) {
            Some(prev) => {
                let unread_delta = room.unread_num.saturating_sub(prev.unread_num);
                let mention_delta = room.mention_num.saturating_sub(prev.mention_num);
                let msg_count_grew = room.message_num > prev.message_num;
                let prev_last_id = prev.last_message_id.parse::<u64>().unwrap_or(0);
                let curr_last_id = room.last_message_id.parse::<u64>().unwrap_or(0);
                let last_id_grew = !room.last_message_id.is_empty()
                    && room.last_message_id != prev.last_message_id
                    && (curr_last_id > prev_last_id || (curr_last_id == 0 && prev_last_id == 0));
                let updated_with_unread = room.last_update_time > prev.last_update_time
                    && (room.unread_num > 0 || room.mention_num > 0);

                if unread_delta > 0
                    || mention_delta > 0
                    || msg_count_grew
                    || last_id_grew
                    || updated_with_unread
                {
                    signals.push(RoomActivitySignal {
                        room_id: room.room_id,
                        unread_delta,
                        mention_delta,
                        prev_room: Some(prev.clone()),
                        latest_update_time: room.last_update_time,
                    });
                }
            }
            None => {
                if room.unread_num > 0 || room.mention_num > 0 || room.message_num > 0 {
                    signals.push(RoomActivitySignal {
                        room_id: room.room_id,
                        unread_delta: room.unread_num,
                        mention_delta: room.mention_num,
                        prev_room: None,
                        latest_update_time: room.last_update_time,
                    });
                }
            }
        }
    }

    signals.sort_by(|a, b| {
        (b.mention_delta > 0)
            .cmp(&(a.mention_delta > 0))
            .then_with(|| (b.unread_delta > 0).cmp(&(a.unread_delta > 0)))
            .then_with(|| b.latest_update_time.cmp(&a.latest_update_time))
            .then_with(|| a.room_id.cmp(&b.room_id))
    });
    signals.truncate(MAX_BACKGROUND_ROOM_FETCHES_PER_TICK);
    signals
}

/// Filter messages returned by a best-effort background `load_chat(..., limit=3)` call so only
/// genuinely newly arrived messages are emitted (never re-emitting already-read older history).
pub fn filter_newly_arrived_background_messages(
    mut messages: Vec<Message>,
    prev_room: Option<&Room>,
    prev_last_seen_id: Option<&str>,
    unread_delta: u32,
) -> Vec<Message> {
    if messages.is_empty() {
        return Vec::new();
    }
    messages.sort_by_key(|m| (m.send_time, m.numeric_id()));

    let seen_num = prev_last_seen_id
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let room_last_num = prev_room
        .and_then(|r| r.last_message_id.parse::<u64>().ok())
        .unwrap_or(0);
    let cutoff_id = seen_num.max(room_last_num);

    if cutoff_id > 0 {
        let newer: Vec<Message> = messages
            .into_iter()
            .filter(|m| {
                let id = m.numeric_id();
                id > cutoff_id || (id == 0 && prev_last_seen_id != Some(m.message_id.as_str()))
            })
            .collect();
        return newer;
    }

    if let Some(prev) = prev_room.filter(|r| r.last_update_time > 0) {
        let strictly_newer: Vec<Message> = messages
            .iter()
            .filter(|m| m.send_time > prev.last_update_time)
            .cloned()
            .collect();
        if !strictly_newer.is_empty() {
            return strictly_newer;
        }
        let same_or_newer: Vec<Message> = messages
            .iter()
            .filter(|m| m.send_time >= prev.last_update_time)
            .cloned()
            .collect();
        if !same_or_newer.is_empty() {
            let take_n = unread_delta.clamp(1, 3) as usize;
            let skip = same_or_newer.len().saturating_sub(take_n);
            return same_or_newer.into_iter().skip(skip).collect();
        }
    }

    let take_n = unread_delta.clamp(1, 3) as usize;
    let skip = messages.len().saturating_sub(take_n);
    messages.into_iter().skip(skip).collect()
}

/// Target room queued for concurrent `load_chat` delta extraction from `get_update.php`
/// (`result.update_info.room` compact signals or legacy `room_dat` unread deltas).
#[derive(Debug, Clone)]
struct RoomSignalFetchTarget {
    room_id: u64,
    prev_room: Option<Room>,
    unread_delta: u32,
    mention_delta: u32,
    latest_update_time: i64,
    signal_info_or_new: bool,
    edited_msg_ids: Vec<String>,
    reaction_msg_ids: Vec<String>,
    mention_msg_ids: Vec<String>,
}

impl RoomSignalFetchTarget {
    fn new(room_id: u64, prev_room: Option<Room>) -> Self {
        Self {
            room_id,
            prev_room,
            unread_delta: 0,
            mention_delta: 0,
            latest_update_time: 0,
            signal_info_or_new: false,
            edited_msg_ids: Vec::new(),
            reaction_msg_ids: Vec::new(),
            mention_msg_ids: Vec::new(),
        }
    }

    fn merge_room_signal(&mut self, sig: &UpdateRoomSignal) {
        if sig.info_changed
            || sig.added
            || sig.last_update_time > 0
            || !sig.mention_msg_ids.is_empty()
        {
            self.signal_info_or_new = true;
        }
        self.latest_update_time = self.latest_update_time.max(sig.last_update_time);
        for id in &sig.edited_msg_ids {
            if !self.edited_msg_ids.contains(id) {
                self.edited_msg_ids.push(id.clone());
            }
        }
        for id in &sig.reaction_msg_ids {
            if !self.reaction_msg_ids.contains(id) {
                self.reaction_msg_ids.push(id.clone());
            }
        }
        for id in &sig.mention_msg_ids {
            if !self.mention_msg_ids.contains(id) {
                self.mention_msg_ids.push(id.clone());
            }
        }
    }
}

/// Pure, unit-testable extractor turning a signaled room's `load_chat` snapshot into
/// deduplicated `NewMessages`, `EditedMessage`, and `ReactionUpdated` events while guarding
/// against false positives when a room was merely marked read on another device.
fn extract_signaled_room_events(
    target: &RoomSignalFetchTarget,
    mut fetched_messages: Vec<Message>,
    prev_seen_id: Option<&str>,
    is_active_room: bool,
    dedup: &mut EventDeduplicator,
) -> (Vec<SyncEvent>, Option<String>, i64) {
    fetched_messages.sort_by_key(|m| (m.send_time, m.numeric_id()));

    let newest = fetched_messages
        .iter()
        .max_by_key(|m| (m.send_time, m.numeric_id()));
    let newest_id = newest.map(|m| m.message_id.clone());
    let newest_send_time = newest.map(|m| m.send_time).unwrap_or(0);

    let all_fetched_ids: Vec<String> = fetched_messages
        .iter()
        .map(|m| m.message_id.clone())
        .collect();
    let edited_set: HashSet<&str> = target.edited_msg_ids.iter().map(String::as_str).collect();
    let reaction_set: HashSet<&str> = target.reaction_msg_ids.iter().map(String::as_str).collect();
    let mention_set: HashSet<&str> = target.mention_msg_ids.iter().map(String::as_str).collect();

    let mut events = Vec::new();
    let mut emitted_edit_ids: HashSet<String> = HashSet::new();

    // 1. Explicit `ce` edited messages (NEVER blocked by `seen_new`!)
    for msg in &fetched_messages {
        if !msg.is_deleted
            && (edited_set.contains(msg.message_id.as_str())
                || (is_active_room && msg.is_edited()))
            && dedup.record_edited_message(msg)
        {
            emitted_edit_ids.insert(msg.message_id.clone());
            events.push(SyncEvent::EditedMessage {
                room_id: target.room_id,
                message: msg.clone(),
            });
        }
    }

    // 2. Explicit `reaction` updates
    for msg in &fetched_messages {
        if reaction_set.contains(msg.message_id.as_str()) {
            events.push(SyncEvent::ReactionUpdated {
                room_id: target.room_id,
                message_id: msg.message_id.clone(),
                reactions: msg.reactions.clone(),
            });
        }
    }

    // 3. Newly arrived messages (when `i`, `lt`, `a`, `received_mention.add`, or unread delta signaled)
    if target.signal_info_or_new {
        let mut candidates = filter_signaled_room_new_messages(
            &fetched_messages,
            target.prev_room.as_ref(),
            prev_seen_id,
            target.unread_delta,
            target.latest_update_time,
            !mention_set.is_empty(),
        );

        // Explicitly include any message named in `received_mention.add` that wasn't already picked.
        if !mention_set.is_empty() {
            for msg in &fetched_messages {
                if mention_set.contains(msg.message_id.as_str())
                    && !candidates.iter().any(|c| c.message_id == msg.message_id)
                {
                    candidates.push(msg.clone());
                }
            }
        }

        let mut fresh = Vec::new();
        for msg in candidates {
            if !msg.is_deleted
                && !emitted_edit_ids.contains(&msg.message_id)
                && dedup.record_new_message(target.room_id, &msg.message_id)
            {
                fresh.push(msg);
            }
        }

        if !fresh.is_empty() {
            fresh.sort_by_key(|m| (m.send_time, m.numeric_id()));
            // Place `NewMessages` at the front so timeline & notifications fire first!
            events.insert(
                0,
                SyncEvent::NewMessages {
                    room_id: target.room_id,
                    messages: fresh,
                },
            );
        }
    }

    // Mark all fetched IDs as seen so historical neighbors are never re-emitted on later ticks.
    for id in all_fetched_ids {
        dedup.record_new_message(target.room_id, &id);
    }

    (events, newest_id, newest_send_time)
}

/// Filter newly arrived messages for a `get_update.php`-signaled room:
/// - When a numeric ID cursor (`prev_seen_id` or `prev_room.last_message_id`) exists, ONLY
///   messages strictly newer than `cutoff_id` are emitted (so read-only clears on other devices
///   emit zero messages!).
/// - When no ID cursor exists yet after startup, uses `prev_room.last_update_time`:
///   - Any message with `send_time > prev.last_update_time` is ALWAYS emitted (first incoming
///     message after startup!).
///   - Same-second `send_time == prev.last_update_time` messages are emitted ONLY when
///     `signal_lt > prev.last_update_time`, `unread_delta > 0`, or `has_mention` is true —
///     preventing false notifications when `i: 1` fired solely because the user marked the room
///     read on mobile/web!
fn filter_signaled_room_new_messages(
    messages: &[Message],
    prev_room: Option<&Room>,
    prev_last_seen_id: Option<&str>,
    unread_delta: u32,
    signal_lt: i64,
    has_mention: bool,
) -> Vec<Message> {
    if messages.is_empty() {
        return Vec::new();
    }

    let seen_num = prev_last_seen_id
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let room_last_num = prev_room
        .and_then(|r| r.last_message_id.parse::<u64>().ok())
        .unwrap_or(0);
    let cutoff_id = seen_num.max(room_last_num);

    if cutoff_id > 0 {
        return messages
            .iter()
            .filter(|m| {
                let id = m.numeric_id();
                id > cutoff_id || (id == 0 && prev_last_seen_id != Some(m.message_id.as_str()))
            })
            .cloned()
            .collect();
    }

    if let Some(prev) = prev_room.filter(|r| r.last_update_time > 0) {
        let strictly_newer: Vec<Message> = messages
            .iter()
            .filter(|m| m.send_time > prev.last_update_time)
            .cloned()
            .collect();
        if !strictly_newer.is_empty() {
            return strictly_newer;
        }
        // Only treat same-second messages as new when the update explicitly signaled growth
        // (advanced `lt`, unread delta, or mention) — NOT when user merely marked room read elsewhere.
        if signal_lt > prev.last_update_time || unread_delta > 0 || has_mention {
            let same_or_newer: Vec<Message> = messages
                .iter()
                .filter(|m| m.send_time >= prev.last_update_time)
                .cloned()
                .collect();
            if !same_or_newer.is_empty() {
                let take_n = unread_delta.clamp(1, 5) as usize;
                let skip = same_or_newer.len().saturating_sub(take_n);
                return same_or_newer.into_iter().skip(skip).collect();
            }
        }
        return Vec::new();
    }

    // Brand-new room (not in `room_snapshot`) or room without previous timestamp:
    // emit newest 1–5 messages when activity was signaled.
    let take_n = unread_delta.clamp(1, 5) as usize;
    let skip = messages.len().saturating_sub(take_n);
    messages.iter().skip(skip).cloned().collect()
}

/// Concurrently fetch latest 10 messages (`load_chat`) for every room signaled by `get_update.php`
/// (`active_room_id` + background rooms), emitting `NewMessages`, `EditedMessage`, and `ReactionUpdated`.
async fn fetch_signaled_rooms_concurrent(
    client: &ChatworkClient,
    targets: &[RoomSignalFetchTarget],
    active_room_id: Option<u64>,
    dedup: &Arc<Mutex<EventDeduplicator>>,
    last_msg_by_room: &mut HashMap<u64, String>,
    room_snapshot: &mut HashMap<u64, Room>,
) -> Result<Vec<SyncEvent>, ApiError> {
    if targets.is_empty() {
        return Ok(Vec::new());
    }

    let futs = targets.iter().map(|target| {
        let prev_seen = last_msg_by_room.get(&target.room_id).cloned();
        async move {
            let res = client.load_chat(target.room_id, None, None, 10).await;
            (target, prev_seen, res)
        }
    });

    let results = futures::future::join_all(futs).await;
    let mut events = Vec::new();
    let mut fatal_session_err: Option<ApiError> = None;

    for (target, prev_seen, res) in results {
        match res {
            Ok(resp) => {
                let is_active = Some(target.room_id) == active_room_id;
                let (room_events, newest_id, newest_ts) = {
                    let mut guard = dedup.lock().await;
                    extract_signaled_room_events(
                        target,
                        resp.messages,
                        prev_seen.as_deref(),
                        is_active,
                        &mut guard,
                    )
                };
                if let Some(ref mid) = newest_id {
                    last_msg_by_room.insert(target.room_id, mid.clone());
                }
                if let Some(snap) = room_snapshot.get_mut(&target.room_id) {
                    if let Some(mid) = newest_id {
                        snap.last_message_id = mid;
                    }
                    let max_ts = newest_ts.max(target.latest_update_time);
                    if max_ts > snap.last_update_time {
                        snap.last_update_time = max_ts;
                    }
                }
                events.extend(room_events);
            }
            Err(err @ ApiError::SessionExpired(_)) => {
                if fatal_session_err.is_none() {
                    fatal_session_err = Some(err);
                }
            }
            Err(err) => {
                debug!(
                    "Signaled load_chat for room {} failed: {}",
                    target.room_id, err
                );
            }
        }
    }

    if let Some(err) = fatal_session_err {
        return Err(err);
    }
    Ok(events)
}

/// Concurrently refresh room task lists for rooms whose `update_info.room` signaled `t`/`tc`/`te`/`td`.
async fn fetch_signaled_room_tasks_concurrent(
    client: &ChatworkClient,
    room_ids: &[u64],
) -> Result<Vec<SyncEvent>, ApiError> {
    if room_ids.is_empty() {
        return Ok(Vec::new());
    }
    let futs = room_ids
        .iter()
        .copied()
        .map(|rid| async move { (rid, client.get_room_tasks(rid).await) });
    let results = futures::future::join_all(futs).await;
    let mut events = Vec::new();
    let mut fatal_session_err: Option<ApiError> = None;

    for (rid, res) in results {
        match res {
            Ok(tasks) => {
                events.push(SyncEvent::TaskUpdated {
                    room_id: rid,
                    tasks,
                });
            }
            Err(err @ ApiError::SessionExpired(_)) => {
                if fatal_session_err.is_none() {
                    fatal_session_err = Some(err);
                }
            }
            Err(err) => {
                debug!("Signaled get_room_tasks for room {} failed: {}", rid, err);
            }
        }
    }

    if let Some(err) = fatal_session_err {
        return Err(err);
    }
    Ok(events)
}

/// Best-effort concurrent fetch of the latest 1–3 newly arrived messages for active/background
/// rooms so timelines and desktop notifications immediately receive sender names, real message
/// bodies, and `#!rid{room}-{msg}` targets in a single RTT.
async fn fetch_background_rooms_concurrent(
    client: &ChatworkClient,
    signals: &[RoomActivitySignal],
    dedup: &Arc<Mutex<EventDeduplicator>>,
    last_msg_by_room: &mut HashMap<u64, String>,
) -> Result<Vec<SyncEvent>, ApiError> {
    if signals.is_empty() {
        return Ok(Vec::new());
    }

    let futs = signals.iter().map(|sig| {
        let prev_seen = last_msg_by_room.get(&sig.room_id).cloned();
        async move {
            let res = client.load_chat(sig.room_id, None, None, 3).await;
            (sig, prev_seen, res)
        }
    });

    let results = futures::future::join_all(futs).await;
    let mut events = Vec::new();
    let mut fatal_session_err: Option<ApiError> = None;

    for (sig, prev_seen, res) in results {
        match res {
            Ok(resp) => {
                if let Some(newest_id) = resp
                    .messages
                    .iter()
                    .max_by_key(|m| (m.send_time, m.numeric_id()))
                    .map(|m| m.message_id.clone())
                {
                    last_msg_by_room.insert(sig.room_id, newest_id);
                }

                let all_fetched_ids: Vec<String> =
                    resp.messages.iter().map(|m| m.message_id.clone()).collect();
                let candidates = filter_newly_arrived_background_messages(
                    resp.messages,
                    sig.prev_room.as_ref(),
                    prev_seen.as_deref(),
                    sig.unread_delta,
                );

                let mut guard = dedup.lock().await;
                let mut fresh = Vec::new();
                for msg in candidates {
                    if !msg.is_deleted && guard.record_new_message(sig.room_id, &msg.message_id) {
                        fresh.push(msg);
                    }
                }
                // Mark all fetched IDs as seen so historical neighbors are never emitted on later ticks.
                for id in all_fetched_ids {
                    guard.record_new_message(sig.room_id, &id);
                }

                if !fresh.is_empty() {
                    fresh.sort_by_key(|m| (m.send_time, m.numeric_id()));
                    events.push(SyncEvent::NewMessages {
                        room_id: sig.room_id,
                        messages: fresh,
                    });
                }
            }
            Err(err @ ApiError::SessionExpired(_)) => {
                if fatal_session_err.is_none() {
                    fatal_session_err = Some(err);
                }
            }
            Err(err) => {
                debug!(
                    "Best-effort background load_chat for room {} failed: {}",
                    sig.room_id, err
                );
            }
        }
    }

    if let Some(err) = fatal_session_err {
        return Err(err);
    }
    Ok(events)
}

/// Diff a fresh `init_load` room list against the previous snapshot, returning only changed
/// `UnreadChanged`, `RoomUpdated`, and `RoomRemoved` events (and seeding silently on first call).
pub fn diff_init_load_rooms(
    previous: &mut HashMap<u64, Room>,
    current: &[Room],
) -> Vec<SyncEvent> {
    if previous.is_empty() {
        for room in current {
            previous.insert(room.room_id, room.clone());
        }
        return Vec::new();
    }

    let mut events = Vec::new();
    let mut seen_ids = HashSet::with_capacity(current.len());

    for room in current {
        seen_ids.insert(room.room_id);
        match previous.get(&room.room_id) {
            None => {
                events.push(SyncEvent::RoomUpdated { room: room.clone() });
            }
            Some(prev) => {
                let meta_changed = prev.name != room.name
                    || prev.description != room.description
                    || prev.sticky != room.sticky
                    || prev.icon_path != room.icon_path
                    || prev.is_muted != room.is_muted
                    || prev.role != room.role;
                let counts_changed = prev.unread_num != room.unread_num
                    || prev.mention_num != room.mention_num
                    || prev.mytask_num != room.mytask_num;

                if meta_changed {
                    events.push(SyncEvent::RoomUpdated { room: room.clone() });
                } else if counts_changed {
                    events.push(SyncEvent::UnreadChanged {
                        room_id: room.room_id,
                        unread_num: room.unread_num,
                        mention_num: room.mention_num,
                        mytask_num: room.mytask_num,
                    });
                }
            }
        }
        previous.insert(room.room_id, room.clone());
    }

    let removed_ids: Vec<u64> = previous
        .keys()
        .copied()
        .filter(|id| !seen_ids.contains(id))
        .collect();
    for rid in removed_ids {
        previous.remove(&rid);
        events.push(SyncEvent::RoomRemoved { room_id: rid });
    }

    events
}

/// Build the Pusher Protocol 7 WebSocket URL for a validated `PusherConfig`.
pub fn build_pusher_ws_url(cfg: &PusherConfig) -> Option<String> {
    let key = cfg.key.trim();
    let channel = cfg.channel_name.trim();
    if key.is_empty() || channel.is_empty() {
        return None;
    }
    if !key
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return None;
    }
    let cluster = {
        let c = cfg.cluster.trim();
        if c.is_empty() {
            "chatwork"
        } else {
            c
        }
    };
    if !cluster
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return None;
    }
    Some(format!(
        "wss://ws-{cluster}.pusher.com:443/app/{key}?protocol=7&client=js&version=4.4.0&flash=false"
    ))
}

/// Decoded Pusher Protocol 7 incoming WebSocket frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PusherIncomingFrame {
    ConnectionEstablished {
        socket_id: String,
        activity_timeout_secs: Option<u64>,
    },
    SubscriptionSucceeded {
        channel: String,
    },
    UpdatePush {
        event: String,
        channel: String,
    },
    Ping,
    Pong,
    Error {
        code: Option<i64>,
        message: String,
    },
    Other,
}

fn parse_pusher_data_object(data: Option<&Value>) -> Option<serde_json::Map<String, Value>> {
    let val = data?;
    if let Some(obj) = val.as_object() {
        return Some(obj.clone());
    }
    if let Some(s) = val.as_str() {
        if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(s) {
            return Some(obj);
        }
    }
    None
}

/// Parse a Pusher Protocol 7 JSON text frame.
pub fn parse_pusher_frame(text: &str, expected_event_name: &str) -> Option<PusherIncomingFrame> {
    let trimmed = text.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let event = val.get("event").and_then(Value::as_str)?;
    match event {
        "pusher:connection_established" => {
            let obj = parse_pusher_data_object(val.get("data"))?;
            let socket_id = pick_str(&obj, &["socket_id"]);
            if socket_id.is_empty() {
                return None;
            }
            let activity_timeout_secs = pick_u64(&obj, &["activity_timeout"]);
            Some(PusherIncomingFrame::ConnectionEstablished {
                socket_id,
                activity_timeout_secs,
            })
        }
        "pusher_internal:subscription_succeeded" => {
            let channel = val
                .get("channel")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            Some(PusherIncomingFrame::SubscriptionSucceeded { channel })
        }
        "pusher:ping" => Some(PusherIncomingFrame::Ping),
        "pusher:pong" => Some(PusherIncomingFrame::Pong),
        "pusher:error" => {
            let obj = parse_pusher_data_object(val.get("data")).unwrap_or_default();
            Some(PusherIncomingFrame::Error {
                code: pick_i64(&obj, &["code"]),
                message: pick_str(&obj, &["message"]),
            })
        }
        ev if ev == "update"
            || (!expected_event_name.trim().is_empty() && ev == expected_event_name.trim())
            || (!ev.starts_with("pusher:") && !ev.starts_with("pusher_internal:")) =>
        {
            let channel = val
                .get("channel")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            Some(PusherIncomingFrame::UpdatePush {
                event: ev.to_string(),
                channel,
            })
        }
        _ => Some(PusherIncomingFrame::Other),
    }
}

/// Build the `pusher:subscribe` Protocol 7 frame for private channel authorization.
pub fn build_pusher_subscribe_frame(channel_name: &str, auth: &str) -> String {
    json!({
        "event": "pusher:subscribe",
        "data": {
            "channel": channel_name,
            "auth": auth,
        }
    })
    .to_string()
}

/// Build a `pusher:ping` keepalive frame.
pub fn build_pusher_ping_frame() -> String {
    json!({ "event": "pusher:ping", "data": {} }).to_string()
}

/// Build a `pusher:pong` response frame.
pub fn build_pusher_pong_frame() -> String {
    json!({ "event": "pusher:pong", "data": {} }).to_string()
}

/// Extract the Pusher private-channel `auth` signature from `/gateway/get_pusher_auth.php`.
pub fn extract_pusher_auth_token(raw: &Value) -> Option<String> {
    raw.get("result")
        .and_then(Value::as_object)
        .map(|o| pick_str(o, &["auth"]))
        .filter(|s| !s.is_empty())
        .or_else(|| {
            raw.as_object()
                .map(|o| pick_str(o, &["auth"]))
                .filter(|s| !s.is_empty())
        })
}

fn build_pusher_ws_request(
    client: &ChatworkClient,
    ws_url: &str,
) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request, String> {
    let mut req = ws_url.into_client_request().map_err(|e| e.to_string())?;
    if let Ok(origin) = HeaderValue::from_str(client.base_url()) {
        req.headers_mut()
            .insert(HeaderName::from_static("origin"), origin);
    }
    if let Ok(ua) = HeaderValue::from_str(USER_AGENT) {
        req.headers_mut()
            .insert(HeaderName::from_static("user-agent"), ua);
    }
    Ok(req)
}

/// Live Chatwork Pusher Protocol 7 push listener.
///
/// Connects to `wss://ws-{cluster}.pusher.com`, authenticates the private user channel via
/// `/gateway/get_pusher_auth.php`, subscribes, keeps the socket warm with 60s `pusher:ping`,
/// and wakes the `get_update.php` supervisor immediately on every `update` push frame.
async fn run_pusher_listener(
    client: ChatworkClient,
    pusher: PusherConfig,
    event_tx: mpsc::UnboundedSender<SyncEvent>,
    mut shutdown_rx: watch::Receiver<bool>,
    ws_connected: Arc<AtomicBool>,
    push_wake: Arc<Notify>,
) {
    let Some(ws_url) = build_pusher_ws_url(&pusher) else {
        return;
    };
    let expected_event = if pusher.event_name.trim().is_empty() {
        "update".to_string()
    } else {
        pusher.event_name.trim().to_string()
    };

    let mut backoff = ExponentialBackoff::default();

    loop {
        if *shutdown_rx.borrow() || event_tx.is_closed() {
            break;
        }

        let request = match build_pusher_ws_request(&client, &ws_url) {
            Ok(req) => req,
            Err(err) => {
                warn!("Invalid Pusher WebSocket request: {}", err);
                return;
            }
        };

        match tokio_tungstenite::connect_async(request).await {
            Ok((ws_stream, _resp)) => {
                debug!("Chatwork Pusher socket connected; awaiting handshake");
                let (mut sink, mut stream) = ws_stream.split();
                let mut ping_interval = tokio::time::interval(PUSHER_PING_INTERVAL);
                ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                // Consume the immediate zero-delay tick so the first ping fires after 60s.
                ping_interval.tick().await;

                let mut session_expired = false;

                loop {
                    tokio::select! {
                        changed = shutdown_rx.changed() => {
                            if changed.is_err() || *shutdown_rx.borrow() {
                                let _ = sink.close().await;
                                ws_connected.store(false, Ordering::Relaxed);
                                return;
                            }
                        }
                        _ = ping_interval.tick() => {
                            if sink.send(WsMessage::Text(build_pusher_ping_frame().into())).await.is_err() {
                                debug!("Pusher keepalive ping send failed; reconnecting");
                                break;
                            }
                        }
                        frame = stream.next() => {
                            match frame {
                                Some(Ok(WsMessage::Text(text))) => {
                                    match parse_pusher_frame(text.as_str(), &expected_event) {
                                        Some(PusherIncomingFrame::ConnectionEstablished { socket_id, .. }) => {
                                            let auth_query = [
                                                ("socket_id", socket_id),
                                                ("channel_name", pusher.channel_name.clone()),
                                            ];
                                            match client
                                                .post_gateway_with_headers(
                                                    "get_pusher_auth.php",
                                                    &auth_query,
                                                    json!({}),
                                                    &[("X-Requested-With", "XMLHttpRequest")],
                                                )
                                                .await
                                            {
                                                Ok(raw) => {
                                                    if let Some(auth) = extract_pusher_auth_token(&raw) {
                                                        let sub_frame = build_pusher_subscribe_frame(
                                                            &pusher.channel_name,
                                                            &auth,
                                                        );
                                                        if let Err(err) = sink.send(WsMessage::Text(sub_frame.into())).await {
                                                            debug!("Failed sending pusher:subscribe: {}", err);
                                                            break;
                                                        }
                                                    } else {
                                                        debug!("get_pusher_auth.php response missing `auth` token");
                                                        break;
                                                    }
                                                }
                                                Err(ApiError::SessionExpired(reason)) => {
                                                    warn!("Pusher auth reported session expired: {}", reason);
                                                    let _ = event_tx.send(SyncEvent::SessionExpired { reason });
                                                    session_expired = true;
                                                    break;
                                                }
                                                Err(err) => {
                                                    debug!("get_pusher_auth.php failed: {}", err);
                                                    break;
                                                }
                                            }
                                        }
                                        Some(PusherIncomingFrame::SubscriptionSucceeded { channel }) => {
                                            backoff.reset();
                                            ws_connected.store(true, Ordering::Relaxed);
                                            let chan = if channel.is_empty() {
                                                pusher.channel_name.as_str()
                                            } else {
                                                channel.as_str()
                                            };
                                            info!("Chatwork Pusher realtime push subscribed on channel {}", chan);
                                            let _ = event_tx.send(SyncEvent::Connected);
                                        }
                                        Some(PusherIncomingFrame::UpdatePush { .. }) => {
                                            push_wake.notify_one();
                                        }
                                        Some(PusherIncomingFrame::Ping) => {
                                            let _ = sink.send(WsMessage::Text(build_pusher_pong_frame().into())).await;
                                        }
                                        Some(PusherIncomingFrame::Error { code, message }) => {
                                            debug!("Pusher protocol error (code={:?}): {}", code, message);
                                            if matches!(code, Some(4000..=4299)) {
                                                break;
                                            }
                                        }
                                        Some(PusherIncomingFrame::Pong)
                                        | Some(PusherIncomingFrame::Other)
                                        | None => {}
                                    }
                                }
                                Some(Ok(WsMessage::Ping(payload))) => {
                                    let _ = sink.send(WsMessage::Pong(payload)).await;
                                }
                                Some(Ok(WsMessage::Pong(_))) | Some(Ok(WsMessage::Binary(_))) => {}
                                Some(Ok(WsMessage::Close(_))) | None => {
                                    debug!("Chatwork Pusher WebSocket stream closed by remote");
                                    break;
                                }
                                Some(Err(err)) => {
                                    debug!("Chatwork Pusher WebSocket frame error: {}", err);
                                    break;
                                }
                                _ => {}
                            }
                        }
                    }
                }

                ws_connected.store(false, Ordering::Relaxed);
                if session_expired {
                    return;
                }
            }
            Err(err) => {
                ws_connected.store(false, Ordering::Relaxed);
                debug!("Chatwork Pusher connect failed: {}", err);
            }
        }

        let wait = backoff.next_delay();
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
        }
    }
}

async fn run_ws_listener(
    client: ChatworkClient,
    ws_config: WsConfig,
    event_tx: mpsc::UnboundedSender<SyncEvent>,
    mut shutdown_rx: watch::Receiver<bool>,
    dedup: Arc<Mutex<EventDeduplicator>>,
    ws_connected: Arc<AtomicBool>,
) {
    let Some(ws_url) = ws_config.url.as_deref().filter(|u| is_trusted_ws_url(u)) else {
        return;
    };

    let mut backoff = ExponentialBackoff::default();

    loop {
        if *shutdown_rx.borrow() || event_tx.is_closed() {
            break;
        }

        let request = match build_ws_request(&client, ws_url, ws_config.token.as_deref()) {
            Ok(req) => req,
            Err(err) => {
                warn!("Invalid WebSocket request for '{}': {}", ws_url, err);
                return;
            }
        };

        match tokio_tungstenite::connect_async(request).await {
            Ok((ws_stream, _resp)) => {
                info!("Realtime WebSocket connected to {}", ws_url);
                backoff.reset();
                ws_connected.store(true, Ordering::Relaxed);
                let _ = event_tx.send(SyncEvent::Connected);

                let (mut sink, mut stream) = ws_stream.split();

                loop {
                    tokio::select! {
                        changed = shutdown_rx.changed() => {
                            if changed.is_err() || *shutdown_rx.borrow() {
                                let _ = sink.close().await;
                                ws_connected.store(false, Ordering::Relaxed);
                                return;
                            }
                        }
                        frame = stream.next() => {
                            match frame {
                                Some(Ok(WsMessage::Text(text))) => {
                                    let text_str = text.as_str();
                                    let batch = {
                                        let mut guard = dedup.lock().await;
                                        parse_ws_frame(text_str, client.my_id(), client.base_url(), &mut guard)
                                    };
                                    if let Some(batch) = batch {
                                        for ev in batch.events {
                                            if event_tx.send(ev).is_err() {
                                                ws_connected.store(false, Ordering::Relaxed);
                                                return;
                                            }
                                        }
                                    }
                                }
                                Some(Ok(WsMessage::Ping(payload))) => {
                                    let _ = sink.send(WsMessage::Pong(payload)).await;
                                }
                                Some(Ok(WsMessage::Pong(_))) | Some(Ok(WsMessage::Binary(_))) => {}
                                Some(Ok(WsMessage::Close(_))) | None => {
                                    debug!("Realtime WebSocket stream closed by remote");
                                    break;
                                }
                                Some(Err(err)) => {
                                    warn!("Realtime WebSocket frame error: {}", err);
                                    break;
                                }
                                _ => {}
                            }
                        }
                    }
                }

                ws_connected.store(false, Ordering::Relaxed);
            }
            Err(err) => {
                ws_connected.store(false, Ordering::Relaxed);
                debug!("Realtime WebSocket connect failed: {}", err);
            }
        }

        let wait = backoff.next_delay();
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
        }
    }
}

fn build_ws_request(
    client: &ChatworkClient,
    ws_url: &str,
    ws_token: Option<&str>,
) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request, String> {
    let mut parsed = url::Url::parse(ws_url).map_err(|e| e.to_string())?;
    if let Some(token) = ws_token.filter(|t| !t.trim().is_empty()) {
        let has_token = parsed.query_pairs().any(|(k, _)| k == "token");
        if !has_token {
            parsed.query_pairs_mut().append_pair("token", token);
        }
    }

    let mut req = parsed
        .as_str()
        .into_client_request()
        .map_err(|e| e.to_string())?;

    // Map `wss://` -> `https://` when querying the reqwest cookie jar.
    let mut cookie_lookup_url = parsed.clone();
    let _ = cookie_lookup_url.set_scheme(if parsed.scheme() == "ws" {
        "http"
    } else {
        "https"
    });

    if let Some(cookie_hdr) = client.cookie_header_for(&cookie_lookup_url) {
        if let Ok(hv) = HeaderValue::from_str(&cookie_hdr) {
            req.headers_mut()
                .insert(HeaderName::from_static("cookie"), hv);
        }
    }
    if let Ok(origin) = HeaderValue::from_str(client.base_url()) {
        req.headers_mut()
            .insert(HeaderName::from_static("origin"), origin);
    }
    if let Ok(ua) = HeaderValue::from_str(USER_AGENT) {
        req.headers_mut()
            .insert(HeaderName::from_static("user-agent"), ua);
    }

    Ok(req)
}

/// Restrict WebSocket push URLs to trusted Chatwork/KDDI origins so cookies are never leaked.
pub fn is_trusted_ws_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    if !matches!(parsed.scheme(), "wss" | "ws")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return false;
    }
    let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    ["chatwork.com", "kcw.kddi.ne.jp", "kcw.kddi.com"]
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// Parse a `/gateway/get_update.php` JSON response into deduplicated `SyncEvent`s and updated cursors.
pub fn parse_get_update_response(
    raw: &Value,
    my_id: u64,
    base_url: &str,
    dedup: &mut EventDeduplicator,
) -> ParsedUpdateBatch {
    let result = raw.get("result").unwrap_or(raw);
    let raw_events = parse_update_events(raw, my_id, base_url);
    let mut batch = convert_update_events(raw_events, dedup);

    if batch.next_last_update_time.is_none() {
        batch.next_last_update_time = result
            .as_object()
            .and_then(|o| pick_i64(o, &["last_update_time", "update_time", "lt", "server_time"]))
            .filter(|&ts| ts > 0);
    }
    if let Some(info) = result.get("update_info").filter(|v| !v.is_null()) {
        batch.next_update_info = Some(info.clone());
    }
    batch
}

/// Parse a single text WebSocket push frame into deduplicated `SyncEvent`s.
/// Returns `None` for non-JSON heartbeats / ping strings.
pub fn parse_ws_frame(
    text: &str,
    my_id: u64,
    base_url: &str,
    dedup: &mut EventDeduplicator,
) -> Option<ParsedUpdateBatch> {
    let trimmed = text.trim();
    if trimmed.len() < 2 || (!trimmed.starts_with('{') && !trimmed.starts_with('[')) {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    Some(parse_get_update_response(&val, my_id, base_url, dedup))
}

/// Convert low-level `UpdateEvent`s from `models::parse_update_events` into grouped,
/// deduplicated `SyncEvent`s ready for UI consumption.
pub fn convert_update_events(
    raw_events: Vec<UpdateEvent>,
    dedup: &mut EventDeduplicator,
) -> ParsedUpdateBatch {
    let mut batch = ParsedUpdateBatch::default();

    // Group new messages and tasks by room while preserving room encounter order.
    let mut new_msg_room_order: Vec<u64> = Vec::new();
    let mut new_msgs_by_room: HashMap<u64, Vec<Message>> = HashMap::new();

    let mut task_room_order: Vec<u64> = Vec::new();
    let mut tasks_by_room: HashMap<u64, Vec<Task>> = HashMap::new();

    let mut other_events: Vec<SyncEvent> = Vec::new();

    for ev in raw_events {
        match ev {
            UpdateEvent::SyncCursor { last_update_time } => {
                if last_update_time > 0 {
                    batch.next_last_update_time = Some(
                        batch
                            .next_last_update_time
                            .map(|prev| prev.max(last_update_time))
                            .unwrap_or(last_update_time),
                    );
                }
            }
            UpdateEvent::NewMessage(msg) => {
                if msg.room_id > 0 && dedup.record_new_message(msg.room_id, &msg.message_id) {
                    if !new_msgs_by_room.contains_key(&msg.room_id) {
                        new_msg_room_order.push(msg.room_id);
                    }
                    new_msgs_by_room.entry(msg.room_id).or_default().push(msg);
                }
            }
            UpdateEvent::EditedMessage(msg) => {
                if msg.room_id > 0 && dedup.record_edited_message(&msg) {
                    let room_id = msg.room_id;
                    other_events.push(SyncEvent::EditedMessage {
                        room_id,
                        message: msg,
                    });
                }
            }
            UpdateEvent::DeletedMessage {
                room_id,
                message_id,
            } => {
                if room_id > 0 && dedup.record_deleted_message(room_id, &message_id) {
                    other_events.push(SyncEvent::DeletedMessage {
                        room_id,
                        message_id,
                    });
                }
            }
            UpdateEvent::ReactionUpdated {
                room_id,
                message_id,
                reactions,
            } => {
                other_events.push(SyncEvent::ReactionUpdated {
                    room_id,
                    message_id,
                    reactions,
                });
            }
            UpdateEvent::RoomUpdated(room) => {
                other_events.push(SyncEvent::RoomUpdated { room });
            }
            UpdateEvent::RoomRemoved { room_id } => {
                other_events.push(SyncEvent::RoomRemoved { room_id });
            }
            UpdateEvent::TaskUpdated(task) => {
                let rid = task.room_id;
                if !tasks_by_room.contains_key(&rid) {
                    task_room_order.push(rid);
                }
                tasks_by_room.entry(rid).or_default().push(task);
            }
            UpdateEvent::TaskRemoved { room_id, task_id } => {
                other_events.push(SyncEvent::TaskRemoved { room_id, task_id });
            }
            UpdateEvent::UnreadChanged {
                room_id,
                unread_num,
                mention_num,
                mytask_num,
            } => {
                other_events.push(SyncEvent::UnreadChanged {
                    room_id,
                    unread_num,
                    mention_num,
                    mytask_num,
                });
            }
            UpdateEvent::CategoriesUpdated(categories) => {
                other_events.push(SyncEvent::CategoriesUpdated { categories });
            }
            UpdateEvent::ContactUpdated(contact) => {
                other_events.push(SyncEvent::ContactUpdated { contact });
            }
        }
    }

    for room_id in new_msg_room_order {
        if let Some(mut messages) = new_msgs_by_room.remove(&room_id) {
            messages.sort_by_key(|m| (m.send_time, m.numeric_id()));
            batch
                .events
                .push(SyncEvent::NewMessages { room_id, messages });
        }
    }

    batch.events.extend(other_events);

    for room_id in task_room_order {
        if let Some(tasks) = tasks_by_room.remove(&room_id) {
            batch.events.push(SyncEvent::TaskUpdated { room_id, tasks });
        }
    }

    batch
}

/// Merge incoming messages into an existing room timeline without creating duplicates,
/// updating matching IDs in place and keeping chronological order `(send_time, numeric_id)`.
pub fn merge_messages(existing: &mut Vec<Message>, incoming: Vec<Message>) {
    if incoming.is_empty() {
        return;
    }
    let mut index_by_id: HashMap<String, usize> = existing
        .iter()
        .enumerate()
        .map(|(i, m)| (m.message_id.clone(), i))
        .collect();

    for msg in incoming {
        if let Some(&idx) = index_by_id.get(&msg.message_id) {
            existing[idx] = msg;
        } else {
            let idx = existing.len();
            index_by_id.insert(msg.message_id.clone(), idx);
            existing.push(msg);
        }
    }

    existing.sort_by_key(|m| (m.send_time, m.numeric_id()));
}

/// Apply a single message-scoped `SyncEvent` (New/Edited/Deleted/ReactionUpdated) to a
/// room's message slice without creating duplicates. Returns `true` if `messages` changed.
pub fn apply_sync_event_to_room_messages(
    room_id: u64,
    messages: &mut Vec<Message>,
    event: &SyncEvent,
) -> bool {
    match event {
        SyncEvent::NewMessages {
            room_id: rid,
            messages: incoming,
        } if *rid == room_id => {
            merge_messages(messages, incoming.clone());
            true
        }
        SyncEvent::EditedMessage {
            room_id: rid,
            message,
        } if *rid == room_id => {
            merge_messages(messages, vec![message.clone()]);
            true
        }
        SyncEvent::DeletedMessage {
            room_id: rid,
            message_id,
        } if *rid == room_id => {
            if let Some(target) = messages.iter_mut().find(|m| m.message_id == *message_id) {
                target.is_deleted = true;
                target.body = "[deleted]".to_string();
                true
            } else {
                false
            }
        }
        SyncEvent::ReactionUpdated {
            room_id: rid,
            message_id,
            reactions,
        } if *rid == room_id => {
            if let Some(target) = messages.iter_mut().find(|m| m.message_id == *message_id) {
                target.reactions = reactions.clone();
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exponential_backoff_ramps_from_1s_to_30s_and_resets() {
        let mut backoff = ExponentialBackoff::default();
        assert_eq!(backoff.attempts(), 0);
        assert_eq!(backoff.next_delay(), Duration::from_secs(1));
        assert_eq!(backoff.next_delay(), Duration::from_secs(2));
        assert_eq!(backoff.next_delay(), Duration::from_secs(4));
        assert_eq!(backoff.next_delay(), Duration::from_secs(8));
        assert_eq!(backoff.next_delay(), Duration::from_secs(16));
        assert_eq!(backoff.next_delay(), Duration::from_secs(30));
        assert_eq!(backoff.next_delay(), Duration::from_secs(30));
        assert_eq!(backoff.attempts(), 7);

        backoff.reset();
        assert_eq!(backoff.attempts(), 0);
        assert_eq!(backoff.next_delay(), Duration::from_secs(1));
    }

    #[test]
    fn trusted_ws_url_accepts_chatwork_and_kddi_only() {
        assert!(is_trusted_ws_url("wss://ws.chatwork.com/socket"));
        assert!(is_trusted_ws_url("wss://push.kcw.kddi.ne.jp/live"));
        assert!(is_trusted_ws_url("wss://chatwork.com/ws"));
        assert!(!is_trusted_ws_url("https://www.chatwork.com/ws"));
        assert!(!is_trusted_ws_url("wss://evil.example/ws"));
        assert!(!is_trusted_ws_url("wss://chatwork.com.evil.test/ws"));
        assert!(!is_trusted_ws_url("wss://user:pass@ws.chatwork.com/ws"));
    }

    #[test]
    fn update_cursor_extracts_last_id_version_and_timestamp() {
        let mut cursor = UpdateCursor::default();
        assert_eq!(cursor.effective_last_id(), "0");

        cursor.merge_from_value(&json!({
            "result": {
                "last_update_time": 1700010000,
                "version": 7,
                "update_info": { "num": "998877" }
            }
        }));
        assert_eq!(cursor.effective_last_id(), "998877");
        assert_eq!(cursor.version, 7);
        assert_eq!(cursor.last_update_time, 1700010000);
    }

    #[test]
    fn diff_init_load_rooms_detects_unread_metadata_and_removals() {
        let mut snap = HashMap::new();
        let initial = vec![
            Room {
                room_id: 1,
                name: "General".into(),
                unread_num: 0,
                ..Default::default()
            },
            Room {
                room_id: 2,
                name: "Temp".into(),
                unread_num: 1,
                ..Default::default()
            },
        ];
        // First call seeds silently
        assert!(diff_init_load_rooms(&mut snap, &initial).is_empty());

        let updated = vec![
            Room {
                room_id: 1,
                name: "General".into(),
                unread_num: 3,
                mention_num: 1,
                ..Default::default()
            },
            Room {
                room_id: 3,
                name: "New Room".into(),
                ..Default::default()
            },
        ];
        let events = diff_init_load_rooms(&mut snap, &updated);
        assert!(events.iter().any(|e| matches!(
            e,
            SyncEvent::UnreadChanged { room_id: 1, unread_num: 3, mention_num: 1, .. }
        )));
        assert!(events
            .iter()
            .any(|e| matches!(e, SyncEvent::RoomUpdated { room } if room.room_id == 3)));
        assert!(events
            .iter()
            .any(|e| matches!(e, SyncEvent::RoomRemoved { room_id: 2 })));
    }

    #[test]
    fn parse_get_update_deduplicates_replays_but_allows_subsequent_edits() {
        let payload = json!({
            "status": { "success": true },
            "result": {
                "last_update_time": 1700010000,
                "update_info": { "num": 42 },
                "room_dat": {
                    "5001": {
                        "chat_list": [
                            { "id": "100", "aid": 2002, "msg": "Hello team", "tm": 1700009990, "utm": 0 },
                            { "id": "101", "aid": 2002, "msg": "Edited v1", "tm": 1700009991, "utm": 1700009995 },
                            { "id": "102", "aid": 2002, "msg": "[deleted]", "tm": 1700009992 }
                        ],
                        "unread_num": 2,
                        "mention_num": 1,
                        "mytask_num": 0,
                        "task_dat": {
                            "901": { "tid": 901, "aid": 1001, "body": "Ship fix", "st": "open" }
                        }
                    }
                }
            }
        });

        let mut dedup = EventDeduplicator::new(256);
        let first =
            parse_get_update_response(&payload, 1001, "https://www.chatwork.com", &mut dedup);
        assert_eq!(first.next_last_update_time, Some(1700010000));
        assert_eq!(first.next_update_info, Some(json!({ "num": 42 })));

        assert!(first.events.iter().any(|e| matches!(
            e,
            SyncEvent::NewMessages { room_id: 5001, messages } if messages.len() == 1 && messages[0].message_id == "100"
        )));
        assert!(first.events.iter().any(|e| matches!(
            e,
            SyncEvent::EditedMessage { room_id: 5001, message } if message.message_id == "101"
        )));
        assert!(first.events.iter().any(|e| matches!(
            e,
            SyncEvent::DeletedMessage { room_id: 5001, message_id } if message_id == "102"
        )));
        assert!(first.events.iter().any(|e| matches!(
            e,
            SyncEvent::UnreadChanged { room_id: 5001, unread_num: 2, mention_num: 1, mytask_num: 0 }
        )));
        assert!(first.events.iter().any(|e| matches!(
            e,
            SyncEvent::TaskUpdated { room_id: 5001, tasks } if tasks.len() == 1 && tasks[0].task_id == 901
        )));

        // Replaying the exact same payload must NOT re-emit New/Edited/Deleted messages.
        let replay =
            parse_get_update_response(&payload, 1001, "https://www.chatwork.com", &mut dedup);
        assert!(!replay
            .events
            .iter()
            .any(|e| matches!(e, SyncEvent::NewMessages { .. })));
        assert!(!replay
            .events
            .iter()
            .any(|e| matches!(e, SyncEvent::EditedMessage { .. })));
        assert!(!replay
            .events
            .iter()
            .any(|e| matches!(e, SyncEvent::DeletedMessage { .. })));

        // A later edit to message 101 MUST emit.
        let later_edit = json!({
            "type": "message_updated",
            "room_id": 5001,
            "id": "101",
            "aid": 2002,
            "msg": "Edited v2",
            "tm": 1700009991,
            "utm": 1700010050
        });
        let edit_batch = parse_ws_frame(
            &later_edit.to_string(),
            1001,
            "https://www.chatwork.com",
            &mut dedup,
        )
        .unwrap();
        assert!(edit_batch.events.iter().any(|e| matches!(
            e,
            SyncEvent::EditedMessage { room_id: 5001, message } if message.body == "Edited v2"
        )));
    }

    #[test]
    fn parse_ws_frame_ignores_heartbeats_and_parses_reactions() {
        let mut dedup = EventDeduplicator::new(128);
        assert!(parse_ws_frame("ping", 1001, "https://www.chatwork.com", &mut dedup).is_none());
        assert!(parse_ws_frame("", 1001, "https://www.chatwork.com", &mut dedup).is_none());

        let reaction_frame = json!({
            "type": "reaction_updated",
            "room_id": 5001,
            "message_id": "100",
            "reactions": [
                { "reaction_type": "roger", "account_id": 1001 },
                { "reaction_type": "roger", "account_id": 2002 }
            ]
        });
        let batch = parse_ws_frame(
            &reaction_frame.to_string(),
            1001,
            "https://www.chatwork.com",
            &mut dedup,
        )
        .unwrap();
        assert!(batch.events.iter().any(|e| matches!(
            e,
            SyncEvent::ReactionUpdated { room_id: 5001, message_id, reactions }
                if message_id == "100" && reactions.len() == 1 && reactions[0].count == 2 && reactions[0].reacted_by_me
        )));
    }

    #[test]
    fn apply_sync_events_merges_without_duplicates_and_applies_edits_deletes_reactions() {
        let mut timeline = vec![Message {
            message_id: "10".into(),
            room_id: 5001,
            account_id: 2002,
            body: "Initial".into(),
            send_time: 100,
            ..Default::default()
        }];

        // Merge duplicate + new message
        let new_ev = SyncEvent::NewMessages {
            room_id: 5001,
            messages: vec![
                Message {
                    message_id: "10".into(),
                    room_id: 5001,
                    account_id: 2002,
                    body: "Initial".into(),
                    send_time: 100,
                    ..Default::default()
                },
                Message {
                    message_id: "11".into(),
                    room_id: 5001,
                    account_id: 3003,
                    body: "Second".into(),
                    send_time: 105,
                    ..Default::default()
                },
            ],
        };
        assert!(apply_sync_event_to_room_messages(5001, &mut timeline, &new_ev));
        assert_eq!(timeline.len(), 2);

        // Edit message 10
        let edit_ev = SyncEvent::EditedMessage {
            room_id: 5001,
            message: Message {
                message_id: "10".into(),
                room_id: 5001,
                account_id: 2002,
                body: "Updated".into(),
                send_time: 100,
                update_time: 120,
                ..Default::default()
            },
        };
        assert!(apply_sync_event_to_room_messages(5001, &mut timeline, &edit_ev));
        assert_eq!(timeline[0].body, "Updated");
        assert!(timeline[0].is_edited());

        // Reaction on message 10
        let react_ev = SyncEvent::ReactionUpdated {
            room_id: 5001,
            message_id: "10".into(),
            reactions: vec![Reaction {
                reaction_type: "yes".into(),
                count: 1,
                account_ids: vec![1001],
                reacted_by_me: true,
            }],
        };
        assert!(apply_sync_event_to_room_messages(5001, &mut timeline, &react_ev));
        assert_eq!(timeline[0].reactions.len(), 1);
        assert_eq!(timeline[0].reactions[0].reaction_type, "yes");

        // Delete message 11
        let del_ev = SyncEvent::DeletedMessage {
            room_id: 5001,
            message_id: "11".into(),
        };
        assert!(apply_sync_event_to_room_messages(5001, &mut timeline, &del_ev));
        assert!(timeline[1].is_deleted);
        assert_eq!(timeline[1].body, "[deleted]");

        // Event for another room must be ignored
        let other_room = SyncEvent::DeletedMessage {
            room_id: 9999,
            message_id: "10".into(),
        };
        assert!(!apply_sync_event_to_room_messages(5001, &mut timeline, &other_room));
        assert!(!timeline[0].is_deleted);
    }

    #[test]
    fn sync_config_from_init_load_filters_untrusted_ws_url() {
        let mut init = InitLoadData::default();
        init.ws_config = WsConfig {
            url: Some("wss://evil.example/ws".into()),
            token: Some("tok".into()),
            last_update_time: 12345,
        };
        let cfg = SyncConfig::from_init_load(&init);
        assert_eq!(cfg.initial_last_update_time, 12345);
        assert!(cfg.ws_config.is_none());

        init.ws_config.url = Some("wss://ws.chatwork.com/live".into());
        let cfg_ok = SyncConfig::from_init_load(&init);
        assert!(cfg_ok.ws_config.is_some());
    }

    #[test]
    fn event_deduplicator_evicts_oldest_entries_when_bounded() {
        let mut dedup = EventDeduplicator::new(64);
        for i in 0..80 {
            assert!(dedup.record_new_message(1, &i.to_string()));
        }
        // Entry 79 is still tracked
        assert!(!dedup.record_new_message(1, "79"));
        // Entry 0 was evicted once past capacity 64
        assert!(dedup.record_new_message(1, "0"));
    }

    #[test]
    fn detect_rooms_with_new_activity_prioritizes_mentions_and_excludes_active_room() {
        let mut previous = HashMap::new();
        previous.insert(
            10,
            Room {
                room_id: 10,
                name: "Active".into(),
                unread_num: 0,
                last_message_id: "100".into(),
                ..Default::default()
            },
        );
        previous.insert(
            20,
            Room {
                room_id: 20,
                name: "General".into(),
                unread_num: 1,
                mention_num: 0,
                last_message_id: "200".into(),
                last_update_time: 1000,
                ..Default::default()
            },
        );
        previous.insert(
            30,
            Room {
                room_id: 30,
                name: "Urgent".into(),
                unread_num: 0,
                mention_num: 0,
                last_message_id: "300".into(),
                last_update_time: 1000,
                ..Default::default()
            },
        );
        previous.insert(
            40,
            Room {
                room_id: 40,
                name: "Quiet".into(),
                unread_num: 2,
                last_message_id: "400".into(),
                last_update_time: 1000,
                ..Default::default()
            },
        );

        let current = vec![
            Room {
                room_id: 10,
                name: "Active".into(),
                unread_num: 1,
                last_message_id: "101".into(),
                ..Default::default()
            },
            Room {
                room_id: 20,
                name: "General".into(),
                unread_num: 3,
                mention_num: 0,
                last_message_id: "202".into(),
                last_update_time: 1020,
                ..Default::default()
            },
            Room {
                room_id: 30,
                name: "Urgent".into(),
                unread_num: 1,
                mention_num: 1,
                last_message_id: "301".into(),
                last_update_time: 1010,
                ..Default::default()
            },
            Room {
                room_id: 40,
                name: "Quiet".into(),
                unread_num: 2,
                last_message_id: "400".into(),
                last_update_time: 1000,
                ..Default::default()
            },
        ];

        // Empty seed never returns signals.
        assert!(detect_rooms_with_new_activity(&HashMap::new(), &current, Some(10)).is_empty());

        let signals = detect_rooms_with_new_activity(&previous, &current, Some(10));
        let ids: Vec<u64> = signals.iter().map(|s| s.room_id).collect();
        // Room 30 (mention) comes first, then room 20 (unread), excluding active room 10 & unchanged room 40.
        assert_eq!(ids, vec![30, 20]);
        assert_eq!(signals[0].mention_delta, 1);
        assert_eq!(signals[1].unread_delta, 2);
    }

    #[test]
    fn filter_newly_arrived_background_messages_uses_id_cursor_and_timestamp_without_old_leaks() {
        let msgs = vec![
            Message {
                message_id: "999".into(),
                room_id: 20,
                account_id: 2002,
                body: "Old read".into(),
                send_time: 900,
                ..Default::default()
            },
            Message {
                message_id: "1000".into(),
                room_id: 20,
                account_id: 2002,
                body: "Last known".into(),
                send_time: 1000,
                ..Default::default()
            },
            Message {
                message_id: "1001".into(),
                room_id: 20,
                account_id: 2002,
                body: "Brand new".into(),
                send_time: 1005,
                ..Default::default()
            },
        ];

        // 1. Cutoff by previous last_message_id
        let prev_room = Room {
            room_id: 20,
            last_message_id: "1000".into(),
            last_update_time: 1000,
            ..Default::default()
        };
        let filtered =
            filter_newly_arrived_background_messages(msgs.clone(), Some(&prev_room), None, 1);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].message_id, "1001");

        // 2. Cutoff by timestamp when last_message_id is absent
        let prev_ts_only = Room {
            room_id: 20,
            last_update_time: 1000,
            ..Default::default()
        };
        let filtered_ts =
            filter_newly_arrived_background_messages(msgs.clone(), Some(&prev_ts_only), None, 1);
        assert_eq!(filtered_ts.len(), 1);
        assert_eq!(filtered_ts[0].message_id, "1001");

        // 3. Fallback to unread_delta newest slice when neither ID nor timestamp exists
        let filtered_delta = filter_newly_arrived_background_messages(msgs, None, None, 1);
        assert_eq!(filtered_delta.len(), 1);
        assert_eq!(filtered_delta[0].message_id, "1001");
    }

    #[test]
    fn build_get_update_query_matches_live_chatwork_web_index_js() {
        let cursor = UpdateCursor {
            last_id: "987654321".into(),
            version: 12,
            last_update_time: 1700000000,
        };
        assert_eq!(
            build_get_update_query(123456, &cursor),
            vec![
                ("account_id", "123456".into()),
                ("last_id", "987654321".into()),
                ("ver", PROTOCOL_VERSION.into()),
                ("new", "1".into()),
            ]
        );
    }

    #[test]
    fn pusher_url_frame_parsing_subscribe_and_update_cursor_last_id() {
        // 1. PusherConfig URL construction + validation
        let cfg = PusherConfig {
            key: "cw_live_key_123".into(),
            cluster: "chatwork".into(),
            channel_name: "private-user-100001".into(),
            event_name: "update".into(),
        };
        assert_eq!(
            build_pusher_ws_url(&cfg).as_deref(),
            Some("wss://ws-chatwork.pusher.com:443/app/cw_live_key_123?protocol=7&client=js&version=4.4.0&flash=false")
        );
        let bad_cfg = PusherConfig {
            key: "bad/key?x=1".into(),
            cluster: "chatwork".into(),
            channel_name: "private-user-1".into(),
            event_name: "update".into(),
        };
        assert_eq!(build_pusher_ws_url(&bad_cfg), None);

        // 2. Pusher Protocol 7 frame parsing (`connection_established`, `subscription_succeeded`, `update`, `ping`)
        let established_raw = r#"{"event":"pusher:connection_established","data":"{\"socket_id\":\"12345.67890\",\"activity_timeout\":120}"}"#;
        assert_eq!(
            parse_pusher_frame(established_raw, "update"),
            Some(PusherIncomingFrame::ConnectionEstablished {
                socket_id: "12345.67890".into(),
                activity_timeout_secs: Some(120),
            })
        );

        let sub_json: Value = serde_json::from_str(&build_pusher_subscribe_frame(
            "private-user-100001",
            "cw_live_key_123:deadbeef",
        ))
        .expect("valid subscribe json");
        assert_eq!(sub_json["event"], "pusher:subscribe");
        assert_eq!(sub_json["data"]["channel"], "private-user-100001");
        assert_eq!(sub_json["data"]["auth"], "cw_live_key_123:deadbeef");

        assert_eq!(
            extract_pusher_auth_token(&json!({
                "status": { "success": true },
                "result": { "auth": "k:sig1" }
            }))
            .as_deref(),
            Some("k:sig1")
        );
        assert_eq!(
            extract_pusher_auth_token(&json!({ "auth": "k:sig2" })).as_deref(),
            Some("k:sig2")
        );

        let sub_ok_raw = r#"{"event":"pusher_internal:subscription_succeeded","data":"{}","channel":"private-user-100001"}"#;
        assert_eq!(
            parse_pusher_frame(sub_ok_raw, "update"),
            Some(PusherIncomingFrame::SubscriptionSucceeded {
                channel: "private-user-100001".into(),
            })
        );

        let push_raw = r#"{"event":"update","data":"{}","channel":"private-user-100001"}"#;
        assert_eq!(
            parse_pusher_frame(push_raw, "update"),
            Some(PusherIncomingFrame::UpdatePush {
                event: "update".into(),
                channel: "private-user-100001".into(),
            })
        );
        assert_eq!(
            parse_pusher_frame(r#"{"event":"pusher:ping","data":{}}"#, "update"),
            Some(PusherIncomingFrame::Ping)
        );

        // 3. `UpdateCursor::merge_from_value` prioritizes top-level `result.last_id` over `update_info.num`
        let mut cursor = UpdateCursor::default();
        let first_id = "123456_0000000000000000000000000000000000001";
        let second_id = "123456_0000000000000000000000000000000000002";
        cursor.merge_from_value(&json!({
            "status": { "success": true },
            "result": {
                "last_id": first_id,
                "update_info": { "num": 10, "last_update_time": 1797490100 }
            }
        }));
        assert_eq!(cursor.last_id, first_id);
        assert_eq!(cursor.effective_last_id(), first_id);
        assert_eq!(cursor.last_update_time, 1797490100);

        cursor.merge_from_value(&json!({
            "status": { "success": true },
            "result": {
                "last_id": second_id,
                "update_info": { "num": 11 }
            }
        }));
        assert_eq!(cursor.last_id, second_id);

        // 4. `SyncConfig::from_init_load` preserves `initial_last_id` and `pusher_config`
        let mut init = InitLoadData::default();
        init.initial_last_id = second_id.into();
        init.pusher = Some(cfg.clone());
        let sync_cfg = SyncConfig::from_init_load(&init);
        assert_eq!(sync_cfg.initial_last_id, second_id);
        assert_eq!(sync_cfg.pusher_config, Some(cfg));

        // 5. Pusher wide-event wakeup: any non-`pusher:` / non-`pusher_internal:` channel event wakes sync!
        assert_eq!(
            parse_pusher_frame(
                r#"{"event":"room_message","data":"{}","channel":"private-channel-1"}"#,
                "update"
            ),
            Some(PusherIncomingFrame::UpdatePush {
                event: "room_message".into(),
                channel: "private-channel-1".into(),
            })
        );
        assert_eq!(
            parse_pusher_frame(
                r#"{"event":"pusher_internal:member_added","data":"{}"}"#,
                "update"
            ),
            Some(PusherIncomingFrame::Other)
        );
        assert_eq!(WS_RECONCILE_POLL_INTERVAL, Duration::from_secs(15));
    }

    #[test]
    fn signaled_room_extraction_emits_first_message_edits_reactions_and_suppresses_read_only_clears() {
        let mut dedup = EventDeduplicator::new(128);

        // Scenario A: Startup room has `last_update_time = 1000` (no `last_message_id` yet).
        // Live `get_update.php` signals `i: 1, lt: 1005, received_mention.add: ["502"]`, `ce: {"500": 1}`, `reaction: {"501": 1}`.
        let live_payload = json!({
            "status": { "success": true },
            "result": {
                "last_id": "123456_0000000000000000000000000000000000009",
                "update_info": {
                    "room": {
                        "777": {
                            "i": 1,
                            "lt": 1005,
                            "received_mention": { "add": ["502"] },
                            "ce": { "500": 1 },
                            "reaction": { "501": 1 }
                        }
                    }
                }
            }
        });
        let sigs = parse_update_info_signals(&live_payload);
        assert_eq!(sigs.room_signals.len(), 1);

        let prev_room = Room {
            room_id: 777,
            last_update_time: 1000,
            last_message_id: String::new(),
            ..Default::default()
        };
        let mut target = RoomSignalFetchTarget::new(777, Some(prev_room.clone()));
        target.merge_room_signal(&sigs.room_signals[0]);

        let fetched = vec![
            Message {
                message_id: "500".into(),
                room_id: 777,
                account_id: 2002,
                body: "Edited earlier msg".into(),
                send_time: 990,
                update_time: 1004,
                ..Default::default()
            },
            Message {
                message_id: "501".into(),
                room_id: 777,
                account_id: 2002,
                body: "Reacted earlier msg".into(),
                send_time: 1000,
                reactions: vec![Reaction {
                    reaction_type: "yes".into(),
                    count: 1,
                    account_ids: vec![3003],
                    reacted_by_me: false,
                }],
                ..Default::default()
            },
            Message {
                message_id: "502".into(),
                room_id: 777,
                account_id: 3003,
                body: "[To:1001] Brand new incoming message!".into(),
                send_time: 1005,
                ..Default::default()
            },
        ];

        let (events, newest_id, newest_ts) =
            extract_signaled_room_events(&target, fetched.clone(), None, false, &mut dedup);
        assert_eq!(newest_id.as_deref(), Some("502"));
        assert_eq!(newest_ts, 1005);

        // `NewMessages` arrives FIRST containing ONLY brand-new msg 502 (not historical 500/501)
        assert!(matches!(
            &events[0],
            SyncEvent::NewMessages { room_id: 777, messages }
                if messages.len() == 1 && messages[0].message_id == "502"
        ));
        assert!(events.iter().any(|e| matches!(
            e,
            SyncEvent::EditedMessage { room_id: 777, message } if message.message_id == "500"
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            SyncEvent::ReactionUpdated { room_id: 777, message_id, reactions }
                if message_id == "501" && reactions.len() == 1
        )));

        // Scenario B: User reads room 888 on mobile -> `get_update.php` emits `i: 1` WITHOUT newer `lt`
        // and WITHOUT new message (newest msg send_time == prev.last_update_time == 2000).
        // MUST emit ZERO `NewMessages` (no false notification!).
        let read_only_payload = json!({
            "status": { "success": true },
            "result": {
                "update_info": {
                    "room": {
                        "888": { "i": 1 }
                    }
                }
            }
        });
        let ro_sigs = parse_update_info_signals(&read_only_payload);
        let prev_888 = Room {
            room_id: 888,
            last_update_time: 2000,
            last_message_id: String::new(),
            ..Default::default()
        };
        let mut target_888 = RoomSignalFetchTarget::new(888, Some(prev_888));
        target_888.merge_room_signal(&ro_sigs.room_signals[0]);

        let old_msgs = vec![Message {
            message_id: "900".into(),
            room_id: 888,
            account_id: 2002,
            body: "Old message already read on mobile".into(),
            send_time: 2000,
            ..Default::default()
        }];
        let (ro_events, ro_newest, _) =
            extract_signaled_room_events(&target_888, old_msgs, None, false, &mut dedup);
        assert!(
            ro_events.is_empty(),
            "read-only clear without newer timestamp must NOT emit false NewMessages"
        );
        assert_eq!(ro_newest.as_deref(), Some("900"));
    }
}
