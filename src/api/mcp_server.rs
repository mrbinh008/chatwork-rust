//! Built-in Pure-Rust Stateless Streamable HTTP MCP Server for THK-Chat
//! (modeled after `tam1012/local-mcp-gemini` — ZERO extra `Cargo.toml` dependencies).
//!
//! Exposes Chatwork workspace context (rooms, messages, search, tasks, bookmarks, room info,
//! safe composer draft insertion, and opt-in write tools) to external AI clients such as
//! Gemini Web (`gemini.google.com`), Claude.ai, and ChatGPT over a stateless JSON-RPC 2.0
//! Streamable HTTP endpoint (`POST /mcp`).
//!
//! Security model:
//! - Binds strictly to loopback `127.0.0.1:<port>` (external access via user's HTTPS tunnel).
//! - Constant-time secret key validation (`crate::session::constant_time_eq`) BEFORE reading
//!   request bodies (`?key=<secret>` or `Authorization: Bearer <secret>`).
//! - Missing key -> `401 Unauthorized`; invalid key -> `403 Forbidden`; body > 4 MiB -> `413`.
//! - Read-only + safe draft tools are always available; destructive/outbound write tools
//!   (`thk_send_message`, `thk_create_task`, `thk_schedule_message`) are hidden and rejected
//!   unless `allow_write_tools` is explicitly enabled.
//! - Secret keys, cookies, and `_t` tokens are NEVER logged or emitted in tool outputs.

use crate::api::ai::mask_url_secrets;
use crate::api::models::{TaskLimitType, TaskStatus};
use crate::api::ChatworkClient;
use crate::app::APP_VERSION;
use crate::domain::bbcode;
use crate::domain::scheduled::parse_local_date_time;
use crate::session::constant_time_eq;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tracing::{debug, info, warn};

const MAX_REQUEST_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_HEADER_BYTES: usize = 64 * 1024;
const SOCKET_IO_TIMEOUT_SECS: u64 = 15;
const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
const MCP_SERVER_NAME: &str = "thk-chat-mcp";

/// Lightweight snapshot of a Chatwork room exposed to MCP tools.
#[derive(Debug, Clone, Default)]
pub struct McpRoomSnapshot {
    pub room_id: u64,
    pub name: String,
    pub room_type: String,
    pub unread_num: u32,
    pub mention_num: u32,
    pub task_num: u32,
    pub pinned: bool,
    pub description: String,
    pub readonly: bool,
}

/// Lightweight plain-text snapshot of a Chatwork message exposed to MCP tools.
#[derive(Debug, Clone, Default)]
pub struct McpMessageSnapshot {
    pub message_id: String,
    pub sender_id: u64,
    pub sender_name: String,
    pub send_time: i64,
    pub body_plain: String,
}

/// Lightweight snapshot of a Chatwork task exposed to MCP tools.
#[derive(Debug, Clone, Default)]
pub struct McpTaskSnapshot {
    pub task_id: u64,
    pub room_id: u64,
    pub room_name: String,
    pub assignee_id: u64,
    pub assignee_name: String,
    pub assigned_by_id: u64,
    pub assigned_by_name: String,
    pub body_plain: String,
    pub limit_time: Option<i64>,
    pub status: String,
}

/// Lightweight snapshot of a bookmarked message exposed to MCP tools.
#[derive(Debug, Clone, Default)]
pub struct McpBookmarkSnapshot {
    pub room_id: u64,
    pub room_name: String,
    pub message_id: String,
    pub sender_name: String,
    pub body_plain: String,
}

/// Thread-safe workspace snapshot synchronized from `NativeApp` into `McpServerRuntime`.
#[derive(Debug, Clone, Default)]
pub struct McpWorkspaceSnapshot {
    pub my_account_id: u64,
    pub my_name: String,
    pub active_room_id: Option<u64>,
    pub rooms: Vec<McpRoomSnapshot>,
    pub messages_by_room: HashMap<u64, Vec<McpMessageSnapshot>>,
    pub tasks_by_room: HashMap<u64, Vec<McpTaskSnapshot>>,
    pub my_tasks: Vec<McpTaskSnapshot>,
    pub bookmarks: Vec<McpBookmarkSnapshot>,
    pub accounts_names: HashMap<u64, String>,
}

/// Actions dispatched from MCP tools back into the Iced UI thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpBridgeAction {
    InsertDraft {
        room_id: Option<u64>,
        text: String,
    },
    ScheduleMessage {
        room_id: u64,
        room_name: String,
        body: String,
        scheduled_at: i64,
    },
}

/// Shared runtime state held by the running MCP HTTP server and updated live by `NativeApp`.
pub struct McpServerRuntime {
    pub snapshot: Arc<RwLock<McpWorkspaceSnapshot>>,
    pub client: Arc<RwLock<Option<ChatworkClient>>>,
    pub bridge_tx: tokio::sync::mpsc::UnboundedSender<McpBridgeAction>,
    pub secret_key: Arc<RwLock<String>>,
    pub allow_write_tools: Arc<AtomicBool>,
}

/// Handle controlling the lifecycle of a running local MCP server.
#[derive(Debug)]
pub struct McpServerHandle {
    pub bound_port: u16,
    shutdown: Arc<AtomicBool>,
    accept_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl McpServerHandle {
    /// Gracefully stop the MCP server listener and release the bound loopback port.
    pub fn stop(&self) {
        if !self.shutdown.swap(true, Ordering::AcqRel) {
            // Wake any blocking accept/poll promptly by poking the loopback socket.
            let _ = TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], self.bound_port)),
                Duration::from_millis(120),
            );
        }
        if let Ok(mut guard) = self.accept_thread.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for McpServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Start the stateless Streamable HTTP MCP server bound to `127.0.0.1:{port}`.
/// Passing `port == 0` binds an ephemeral OS port (returned in `McpServerHandle::bound_port`).
pub async fn start_mcp_server(
    port: u16,
    runtime: Arc<McpServerRuntime>,
) -> Result<McpServerHandle, String> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("Không thể khởi động MCP Server trên 127.0.0.1:{port}: {e}"))?;
    let bound_port = listener
        .local_addr()
        .map_err(|e| format!("Failed to read bound MCP port: {e}"))?
        .port();
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Failed to configure non-blocking MCP listener: {e}"))?;

    let tokio_handle = tokio::runtime::Handle::current();
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_loop = Arc::clone(&shutdown);

    let accept_thread = std::thread::Builder::new()
        .name(format!("thk-mcp-{bound_port}"))
        .spawn(move || {
            info!("THK-Chat MCP Server listening on http://127.0.0.1:{bound_port}/mcp (stateless)");
            while !shutdown_loop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _peer)) => {
                        if shutdown_loop.load(Ordering::Acquire) {
                            break;
                        }
                        let rt = Arc::clone(&runtime);
                        let handle = tokio_handle.clone();
                        tokio_handle.spawn(async move {
                            handle_connection(stream, rt, handle).await;
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    Err(e) => {
                        if !shutdown_loop.load(Ordering::Acquire) {
                            warn!("MCP server accept error on 127.0.0.1:{bound_port}: {e}");
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            }
            info!("THK-Chat MCP Server stopped on 127.0.0.1:{bound_port}");
        })
        .map_err(|e| format!("Failed to spawn MCP accept thread: {e}"))?;

    Ok(McpServerHandle {
        bound_port,
        shutdown,
        accept_thread: Mutex::new(Some(accept_thread)),
    })
}

struct ParsedHttpHead {
    method: String,
    path: String,
    query: String,
    headers: HashMap<String, String>,
    reader: BufReader<TcpStream>,
}

struct HttpResponse {
    status: u16,
    reason: &'static str,
    content_type: Option<&'static str>,
    extra_headers: Vec<(&'static str, &'static str)>,
    body: String,
}

impl HttpResponse {
    fn json(status: u16, reason: &'static str, body: Value) -> Self {
        Self {
            status,
            reason,
            content_type: Some("application/json; charset=utf-8"),
            extra_headers: Vec::new(),
            body: body.to_string(),
        }
    }

    fn empty(status: u16, reason: &'static str) -> Self {
        Self {
            status,
            reason,
            content_type: None,
            extra_headers: Vec::new(),
            body: String::new(),
        }
    }
}

async fn handle_connection(
    stream: TcpStream,
    runtime: Arc<McpServerRuntime>,
    tokio_handle: tokio::runtime::Handle,
) {
    let parsed_head = tokio::task::spawn_blocking(move || read_http_head(stream)).await;
    let Ok(Ok(head)) = parsed_head else {
        return;
    };

    let method = head.method.as_str();
    let path = head.path.as_str();
    let safe_path_log = mask_url_secrets(&format!(
        "{}{}",
        head.path,
        if head.query.is_empty() {
            String::new()
        } else {
            format!("?{}", head.query)
        }
    ));
    debug!("MCP HTTP {} {}", method, safe_path_log);

    // 1. CORS Preflight (`OPTIONS *` -> 204)
    if method.eq_ignore_ascii_case("OPTIONS") {
        let stream = head.reader.into_inner();
        let _ = tokio::task::spawn_blocking(move || {
            write_http_response(stream, &HttpResponse::empty(204, "No Content"));
        })
        .await;
        return;
    }

    // 2. Unauthenticated Health Check (`GET /health` or `HEAD /health`)
    if (method.eq_ignore_ascii_case("GET") || method.eq_ignore_ascii_case("HEAD"))
        && path == "/health"
    {
        let write_enabled = runtime.allow_write_tools.load(Ordering::Relaxed);
        let resp = if method.eq_ignore_ascii_case("HEAD") {
            HttpResponse {
                status: 200,
                reason: "OK",
                content_type: Some("application/json; charset=utf-8"),
                extra_headers: Vec::new(),
                body: String::new(),
            }
        } else {
            HttpResponse::json(
                200,
                "OK",
                json!({
                    "status": "ok",
                    "server": MCP_SERVER_NAME,
                    "version": APP_VERSION,
                    "stateless": true,
                    "writeToolsEnabled": write_enabled
                }),
            )
        };
        let stream = head.reader.into_inner();
        let _ = tokio::task::spawn_blocking(move || write_http_response(stream, &resp)).await;
        return;
    }

    // 3. Only `/mcp` and `/` are valid MCP endpoints
    if path != "/mcp" && path != "/" {
        let resp = HttpResponse::json(
            404,
            "Not Found",
            json!({ "error": "not_found", "message": "Endpoint not found. Use /mcp or /health." }),
        );
        let stream = head.reader.into_inner();
        let _ = tokio::task::spawn_blocking(move || write_http_response(stream, &resp)).await;
        return;
    }

    // 4. Constant-time Authentication BEFORE reading request body!
    let provided_key = extract_provided_key(&head.query, &head.headers);
    let expected_key = runtime
        .secret_key
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    let auth_error = match provided_key {
        None => Some(HttpResponse::json(
            401,
            "Unauthorized",
            json!({
                "error": "unauthorized",
                "message": "Missing MCP secret key (pass ?key=... or Authorization: Bearer ...)."
            }),
        )),
        Some(ref candidate)
            if expected_key.is_empty()
                || !constant_time_eq(candidate.as_bytes(), expected_key.as_bytes()) =>
        {
            Some(HttpResponse::json(
                403,
                "Forbidden",
                json!({
                    "error": "forbidden",
                    "message": "Invalid MCP secret key."
                }),
            ))
        }
        Some(_) => None,
    };

    if let Some(resp) = auth_error {
        let stream = head.reader.into_inner();
        let _ = tokio::task::spawn_blocking(move || write_http_response(stream, &resp)).await;
        return;
    }

    // 5. Handle stateless DELETE / GET / HEAD on `/mcp`
    if method.eq_ignore_ascii_case("DELETE") {
        let stream = head.reader.into_inner();
        let _ = tokio::task::spawn_blocking(move || {
            write_http_response(stream, &HttpResponse::empty(204, "No Content"));
        })
        .await;
        return;
    }
    if !method.eq_ignore_ascii_case("POST") {
        let mut resp = HttpResponse::json(
            405,
            "Method Not Allowed",
            json!({
                "error": "method_not_allowed",
                "message": "Stateless MCP server accepts POST /mcp for JSON-RPC 2.0 requests."
            }),
        );
        resp.extra_headers.push(("Allow", "POST, OPTIONS, DELETE"));
        let stream = head.reader.into_inner();
        let _ = tokio::task::spawn_blocking(move || write_http_response(stream, &resp)).await;
        return;
    }

    // 6. Read bounded HTTP body (<= 4 MiB, supports Content-Length and chunked transfer encoding)
    let ParsedHttpHead {
        headers, reader, ..
    } = head;
    let body_read = tokio::task::spawn_blocking(move || read_http_body(reader, &headers)).await;
    let (stream, body_bytes) = match body_read {
        Ok(Ok((s, bytes))) => (s, bytes),
        Ok(Err((s, BodyReadError::TooLarge))) => {
            let resp = HttpResponse::json(
                413,
                "Payload Too Large",
                json!({ "error": "payload_too_large", "message": "Request body exceeds 4 MiB limit." }),
            );
            let _ = tokio::task::spawn_blocking(move || write_http_response(s, &resp)).await;
            return;
        }
        Ok(Err((s, BodyReadError::Invalid(msg)))) => {
            let resp = HttpResponse::json(
                400,
                "Bad Request",
                json!({ "error": "bad_request", "message": msg }),
            );
            let _ = tokio::task::spawn_blocking(move || write_http_response(s, &resp)).await;
            return;
        }
        Err(_) => return,
    };

    // 7. Parse & dispatch JSON-RPC 2.0
    let _ = &tokio_handle;
    let resp = dispatch_jsonrpc_body(&body_bytes, &runtime).await;
    let _ = tokio::task::spawn_blocking(move || write_http_response(stream, &resp)).await;
}

fn read_http_head(stream: TcpStream) -> Result<ParsedHttpHead, String> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(SOCKET_IO_TIMEOUT_SECS)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(SOCKET_IO_TIMEOUT_SECS)));

    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    let n = reader
        .read_line(&mut request_line)
        .map_err(|e| format!("read request line failed: {e}"))?;
    if n == 0 {
        return Err("empty connection".to_string());
    }
    let mut parts = request_line.trim_end_matches(['\r', '\n']).split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| "missing HTTP method".to_string())?
        .to_string();
    let raw_target = parts
        .next()
        .ok_or_else(|| "missing HTTP target".to_string())?;
    let (raw_path, query) = match raw_target.split_once('?') {
        Some((p, q)) => (p, q.to_string()),
        None => (raw_target, String::new()),
    };
    let path = if raw_path.len() > 1 {
        raw_path.trim_end_matches('/').to_string()
    } else {
        raw_path.to_string()
    };

    let mut headers = HashMap::new();
    let mut total_header_bytes = request_line.len();
    loop {
        let mut line = String::new();
        let bytes_read = reader
            .read_line(&mut line)
            .map_err(|e| format!("read header failed: {e}"))?;
        if bytes_read == 0 {
            break;
        }
        total_header_bytes += bytes_read;
        if total_header_bytes > MAX_HEADER_BYTES {
            return Err("headers too large".to_string());
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    Ok(ParsedHttpHead {
        method,
        path,
        query,
        headers,
        reader,
    })
}

enum BodyReadError {
    TooLarge,
    Invalid(String),
}

fn read_http_body(
    mut reader: BufReader<TcpStream>,
    headers: &HashMap<String, String>,
) -> Result<(TcpStream, Vec<u8>), (TcpStream, BodyReadError)> {
    let is_chunked = headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));

    if is_chunked {
        let mut body = Vec::new();
        loop {
            let mut size_line = String::new();
            if let Err(e) = reader.read_line(&mut size_line) {
                return Err((
                    reader.into_inner(),
                    BodyReadError::Invalid(format!("failed reading chunk size: {e}")),
                ));
            }
            let size_hex = size_line
                .trim()
                .split(';')
                .next()
                .unwrap_or("")
                .trim();
            let Ok(chunk_len) = usize::from_str_radix(size_hex, 16) else {
                return Err((
                    reader.into_inner(),
                    BodyReadError::Invalid("invalid chunked transfer size".to_string()),
                ));
            };
            if chunk_len == 0 {
                // Drain optional trailing CRLF
                let mut trailer = String::new();
                let _ = reader.read_line(&mut trailer);
                break;
            }
            if body.len().saturating_add(chunk_len) > MAX_REQUEST_BODY_BYTES {
                return Err((reader.into_inner(), BodyReadError::TooLarge));
            }
            let start = body.len();
            body.resize(start + chunk_len, 0);
            if let Err(e) = reader.read_exact(&mut body[start..]) {
                return Err((
                    reader.into_inner(),
                    BodyReadError::Invalid(format!("truncated chunk payload: {e}")),
                ));
            }
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf);
        }
        return Ok((reader.into_inner(), body));
    }

    let content_length = match headers.get("content-length") {
        Some(raw) => match raw.trim().parse::<usize>() {
            Ok(n) => n,
            Err(_) => {
                return Err((
                    reader.into_inner(),
                    BodyReadError::Invalid("invalid Content-Length header".to_string()),
                ));
            }
        },
        None => 0,
    };

    if content_length > MAX_REQUEST_BODY_BYTES {
        return Err((reader.into_inner(), BodyReadError::TooLarge));
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        if let Err(e) = reader.read_exact(&mut body) {
            return Err((
                reader.into_inner(),
                BodyReadError::Invalid(format!("failed reading HTTP body: {e}")),
            ));
        }
    }
    Ok((reader.into_inner(), body))
}

fn write_http_response(mut stream: TcpStream, resp: &HttpResponse) {
    let mut raw = format!(
        "HTTP/1.1 {} {}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, POST, DELETE, OPTIONS, HEAD\r\n\
         Access-Control-Allow-Headers: Origin, X-Requested-With, Content-Type, Accept, Authorization, mcp-session-id, mcp-protocol-version, last-event-id\r\n\
         Access-Control-Expose-Headers: mcp-session-id\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n",
        resp.status, resp.reason
    );
    if let Some(ct) = resp.content_type {
        raw.push_str(&format!("Content-Type: {ct}\r\n"));
    }
    for &(k, v) in &resp.extra_headers {
        raw.push_str(&format!("{k}: {v}\r\n"));
    }
    raw.push_str(&format!("Content-Length: {}\r\n\r\n", resp.body.len()));
    let _ = stream.write_all(raw.as_bytes());
    if !resp.body.is_empty() {
        let _ = stream.write_all(resp.body.as_bytes());
    }
    let _ = stream.flush();
}

fn extract_provided_key(query: &str, headers: &HashMap<String, String>) -> Option<String> {
    if !query.is_empty() {
        for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
            if k == "key" {
                let trimmed = v.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    if let Some(auth) = headers.get("authorization") {
        let trimmed = auth.trim();
        if trimmed.len() > 7 && trimmed[..7].eq_ignore_ascii_case("bearer ") {
            let token = trimmed[7..].trim();
            if !token.is_empty() {
                return Some(token.to_string());
            }
        }
    }
    None
}

async fn dispatch_jsonrpc_body(body_bytes: &[u8], runtime: &Arc<McpServerRuntime>) -> HttpResponse {
    let Ok(val) = serde_json::from_slice::<Value>(body_bytes) else {
        return HttpResponse::json(
            200,
            "OK",
            json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": "Parse error: invalid JSON" }
            }),
        );
    };

    let Some(obj) = val.as_object() else {
        return HttpResponse::json(
            200,
            "OK",
            json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32600, "message": "Invalid Request: expected JSON object" }
            }),
        );
    };

    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        let id = obj.get("id").cloned().unwrap_or(Value::Null);
        return HttpResponse::json(
            200,
            "OK",
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32600, "message": "Invalid Request: missing method" }
            }),
        );
    };

    let id_opt = obj.get("id").filter(|v| !v.is_null()).cloned();

    // JSON-RPC notifications (no `id`) -> 202 Accepted with empty body (per Streamable HTTP spec).
    if id_opt.is_none() || method == "notifications/initialized" {
        return HttpResponse::empty(202, "Accepted");
    }
    let id = id_opt.unwrap_or(Value::Null);
    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => HttpResponse::json(
            200,
            "OK",
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {
                        "tools": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": MCP_SERVER_NAME,
                        "version": APP_VERSION
                    }
                }
            }),
        ),
        "ping" => HttpResponse::json(
            200,
            "OK",
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {}
            }),
        ),
        "tools/list" => {
            let allow_write = runtime.allow_write_tools.load(Ordering::Relaxed);
            HttpResponse::json(
                200,
                "OK",
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "tools": build_tools_list(allow_write)
                    }
                }),
            )
        }
        "tools/call" => {
            let tool_name = params
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if tool_name.is_empty() {
                return HttpResponse::json(
                    200,
                    "OK",
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32602, "message": "Invalid params: missing tool name" }
                    }),
                );
            }
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let tool_result = execute_tool_call(tool_name, &arguments, runtime).await;
            HttpResponse::json(
                200,
                "OK",
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": tool_result
                }),
            )
        }
        _ => HttpResponse::json(
            200,
            "OK",
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            }),
        ),
    }
}

fn build_tools_list(allow_write_tools: bool) -> Vec<Value> {
    let mut tools = vec![
        json!({
            "name": "thk_workspace_overview",
            "description": "1-shot summary of THK-Chat workspace: account info, active room, unread/mention/task counts, top unread rooms, and pinned rooms.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "thk_list_rooms",
            "description": "List Chatwork rooms with optional filters (query, room_type, unread_only, pinned_only, limit).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Case-insensitive substring filter on room name or description" },
                    "room_type": { "type": "string", "enum": ["group", "direct", "my"], "description": "Filter by room type" },
                    "unread_only": { "type": "boolean", "description": "Only return rooms with unread messages" },
                    "pinned_only": { "type": "boolean", "description": "Only return pinned rooms" },
                    "limit": { "type": "integer", "description": "Max rooms to return (default 40, max 150)" }
                }
            },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "thk_get_room_messages",
            "description": "Fetch recent plain-text messages from a Chatwork room (defaults to the active room).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "room_id": { "type": "integer", "description": "Chatwork room ID (defaults to active room)" },
                    "limit": { "type": "integer", "description": "Max messages to return (default 30, max 80)" }
                }
            },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "thk_search_messages",
            "description": "Search Chatwork messages globally or within a single room.",
            "inputSchema": {
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": { "type": "string", "description": "Search keyword" },
                    "room_id": { "type": "integer", "description": "Optional room ID to scope the search" },
                    "limit": { "type": "integer", "description": "Max matches to return (default 20, max 50)" }
                }
            },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "thk_list_tasks",
            "description": "List Chatwork tasks by scope (room, my_open, created_by_me, done).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scope": { "type": "string", "enum": ["room", "my_open", "created_by_me", "done"], "description": "Task filter scope (default: my_open)" },
                    "room_id": { "type": "integer", "description": "Room ID when scope is 'room' (defaults to active room)" }
                }
            },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "thk_list_bookmarks",
            "description": "List bookmarked Chatwork messages.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "room_id": { "type": "integer", "description": "Optional room ID filter" },
                    "limit": { "type": "integer", "description": "Max bookmarks to return (default 40, max 100)" }
                }
            },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "thk_get_room_info",
            "description": "Get room description, members, and shared files for a Chatwork room (defaults to active room).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "room_id": { "type": "integer", "description": "Chatwork room ID (defaults to active room)" }
                }
            },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "thk_insert_draft",
            "description": "Safely insert a draft message into the THK-Chat composer for the user to review and send manually (never sends automatically).",
            "inputSchema": {
                "type": "object",
                "required": ["text"],
                "properties": {
                    "text": { "type": "string", "description": "Draft message text to insert into the composer" },
                    "room_id": { "type": "integer", "description": "Optional target room ID (defaults to active room)" }
                }
            },
            "annotations": { "readOnlyHint": false }
        }),
    ];

    if allow_write_tools {
        tools.push(json!({
            "name": "thk_send_message",
            "description": "Send a Chatwork message directly to a room (requires write tools enabled).",
            "inputSchema": {
                "type": "object",
                "required": ["room_id", "body"],
                "properties": {
                    "room_id": { "type": "integer", "description": "Target Chatwork room ID" },
                    "body": { "type": "string", "description": "Message body to send" }
                }
            },
            "annotations": { "readOnlyHint": false }
        }));
        tools.push(json!({
            "name": "thk_create_task",
            "description": "Create a Chatwork task in a room (requires write tools enabled).",
            "inputSchema": {
                "type": "object",
                "required": ["room_id", "body"],
                "properties": {
                    "room_id": { "type": "integer", "description": "Target Chatwork room ID" },
                    "body": { "type": "string", "description": "Task description" },
                    "assignee_ids": {
                        "type": "array",
                        "items": { "type": "integer" },
                        "description": "Assignee account IDs (defaults to current user)"
                    },
                    "limit_date": { "type": "string", "description": "Optional deadline date in YYYY-MM-DD format" }
                }
            },
            "annotations": { "readOnlyHint": false }
        }));
        tools.push(json!({
            "name": "thk_schedule_message",
            "description": "Schedule a Chatwork message for automatic sending at a local date/time (requires write tools enabled).",
            "inputSchema": {
                "type": "object",
                "required": ["room_id", "body", "date", "time"],
                "properties": {
                    "room_id": { "type": "integer", "description": "Target Chatwork room ID" },
                    "body": { "type": "string", "description": "Message body to schedule" },
                    "date": { "type": "string", "description": "Local date in YYYY-MM-DD format" },
                    "time": { "type": "string", "description": "Local 24-hour time in HH:MM format" }
                }
            },
            "annotations": { "readOnlyHint": false }
        }));
    }

    tools
}

fn tool_ok_json(payload: Value) -> Value {
    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

fn tool_err(message: impl Into<String>) -> Value {
    let clean = mask_url_secrets(&message.into());
    json!({
        "content": [{ "type": "text", "text": clean }],
        "isError": true
    })
}

fn arg_u64(args: &Value, key: &str) -> Option<u64> {
    args.get(key).and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    })
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn arg_bool(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn room_name_from_snapshot(snap: &McpWorkspaceSnapshot, room_id: u64) -> String {
    snap.rooms
        .iter()
        .find(|r| r.room_id == room_id)
        .map(|r| r.name.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("Room #{room_id}"))
}

async fn execute_tool_call(
    tool_name: &str,
    args: &Value,
    runtime: &Arc<McpServerRuntime>,
) -> Value {
    let snap = runtime
        .snapshot
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    let client = runtime.client.read().ok().and_then(|g| g.clone());
    let allow_write = runtime.allow_write_tools.load(Ordering::Relaxed);

    match tool_name {
        "thk_workspace_overview" => {
            let total_unread: u32 = snap.rooms.iter().map(|r| r.unread_num).sum();
            let total_mentions: u32 = snap.rooms.iter().map(|r| r.mention_num).sum();
            let total_open_tasks = snap
                .my_tasks
                .iter()
                .filter(|t| t.status.eq_ignore_ascii_case("open"))
                .count();
            let active_room_name = snap
                .active_room_id
                .map(|rid| room_name_from_snapshot(&snap, rid));

            let mut unread_rooms: Vec<&McpRoomSnapshot> =
                snap.rooms.iter().filter(|r| r.unread_num > 0).collect();
            unread_rooms.sort_by(|a, b| {
                b.mention_num
                    .cmp(&a.mention_num)
                    .then_with(|| b.unread_num.cmp(&a.unread_num))
            });
            let top_unread: Vec<Value> = unread_rooms
                .into_iter()
                .take(15)
                .map(|r| {
                    json!({
                        "room_id": r.room_id,
                        "name": r.name,
                        "room_type": r.room_type,
                        "unread_num": r.unread_num,
                        "mention_num": r.mention_num,
                        "task_num": r.task_num,
                        "pinned": r.pinned
                    })
                })
                .collect();

            let pinned_rooms: Vec<Value> = snap
                .rooms
                .iter()
                .filter(|r| r.pinned)
                .take(15)
                .map(|r| {
                    json!({
                        "room_id": r.room_id,
                        "name": r.name,
                        "room_type": r.room_type,
                        "unread_num": r.unread_num,
                        "mention_num": r.mention_num
                    })
                })
                .collect();

            tool_ok_json(json!({
                "my_account_id": snap.my_account_id,
                "my_name": snap.my_name,
                "active_room_id": snap.active_room_id,
                "active_room_name": active_room_name,
                "total_rooms": snap.rooms.len(),
                "total_unread": total_unread,
                "total_mentions": total_mentions,
                "open_my_tasks": total_open_tasks,
                "bookmarks_count": snap.bookmarks.len(),
                "top_unread_rooms": top_unread,
                "pinned_rooms": pinned_rooms
            }))
        }

        "thk_list_rooms" => {
            let query_lower = arg_str(args, "query").map(str::to_ascii_lowercase);
            let room_type = arg_str(args, "room_type").map(str::to_ascii_lowercase);
            let unread_only = arg_bool(args, "unread_only");
            let pinned_only = arg_bool(args, "pinned_only");
            let limit = arg_u64(args, "limit").unwrap_or(40).clamp(1, 150) as usize;

            let filtered: Vec<Value> = snap
                .rooms
                .iter()
                .filter(|r| {
                    if unread_only && r.unread_num == 0 {
                        return false;
                    }
                    if pinned_only && !r.pinned {
                        return false;
                    }
                    if let Some(ref rt) = room_type {
                        if !r.room_type.eq_ignore_ascii_case(rt) {
                            return false;
                        }
                    }
                    if let Some(ref q) = query_lower {
                        if !r.name.to_ascii_lowercase().contains(q)
                            && !r.description.to_ascii_lowercase().contains(q)
                        {
                            return false;
                        }
                    }
                    true
                })
                .take(limit)
                .map(|r| {
                    json!({
                        "room_id": r.room_id,
                        "name": r.name,
                        "room_type": r.room_type,
                        "unread_num": r.unread_num,
                        "mention_num": r.mention_num,
                        "task_num": r.task_num,
                        "pinned": r.pinned,
                        "readonly": r.readonly
                    })
                })
                .collect();

            tool_ok_json(json!({
                "count": filtered.len(),
                "rooms": filtered
            }))
        }

        "thk_get_room_messages" => {
            let Some(room_id) = arg_u64(args, "room_id")
                .filter(|&id| id > 0)
                .or(snap.active_room_id)
            else {
                return tool_err("No room_id provided and no active room is selected in THK-Chat.");
            };
            let limit = arg_u64(args, "limit").unwrap_or(30).clamp(1, 80) as usize;
            let room_name = room_name_from_snapshot(&snap, room_id);

            let (source, messages) = if let Some(ref cli) = client {
                match cli.load_chat(room_id, None, None, limit).await {
                    Ok(resp) => {
                        let mut names = snap.accounts_names.clone();
                        for acc in &resp.accounts {
                            if !acc.name.trim().is_empty() {
                                names.insert(acc.account_id, acc.name.clone());
                            }
                        }
                        for mem in &resp.members {
                            if !mem.name.trim().is_empty() {
                                names.insert(mem.account_id, mem.name.clone());
                            }
                        }
                        let start = resp.messages.len().saturating_sub(limit);
                        let list = resp.messages[start..]
                            .iter()
                            .map(|m| {
                                let sender_name = names
                                    .get(&m.account_id)
                                    .cloned()
                                    .unwrap_or_else(|| format!("Account #{}", m.account_id));
                                let body_plain =
                                    bbcode::to_plain_text_resolved(&m.body, "vi", |aid| {
                                        names.get(&aid).cloned()
                                    });
                                json!({
                                    "message_id": m.message_id,
                                    "sender_id": m.account_id,
                                    "sender_name": sender_name,
                                    "send_time": m.send_time,
                                    "body": body_plain
                                })
                            })
                            .collect::<Vec<_>>();
                        ("live", list)
                    }
                    Err(_) => ("cache", cached_room_messages_json(&snap, room_id, limit)),
                }
            } else {
                ("cache", cached_room_messages_json(&snap, room_id, limit))
            };

            tool_ok_json(json!({
                "room_id": room_id,
                "room_name": room_name,
                "source": source,
                "count": messages.len(),
                "messages": messages
            }))
        }

        "thk_search_messages" => {
            let Some(query) = arg_str(args, "query") else {
                return tool_err("Missing required parameter 'query'.");
            };
            let room_id = arg_u64(args, "room_id").filter(|&id| id > 0);
            let limit = arg_u64(args, "limit").unwrap_or(20).clamp(1, 50) as usize;

            let (source, results) = if let Some(ref cli) = client {
                match cli.search_messages(query, room_id, None, 1).await {
                    Ok(resp) => {
                        let list = resp
                            .results
                            .into_iter()
                            .take(limit)
                            .map(|r| {
                                let sender_name = snap
                                    .accounts_names
                                    .get(&r.account_id)
                                    .cloned()
                                    .unwrap_or_else(|| format!("Account #{}", r.account_id));
                                let rname = room_name_from_snapshot(&snap, r.room_id);
                                let body_plain =
                                    bbcode::to_plain_text_resolved(&r.body, "vi", |aid| {
                                        snap.accounts_names.get(&aid).cloned()
                                    });
                                json!({
                                    "room_id": r.room_id,
                                    "room_name": rname,
                                    "message_id": r.message_id,
                                    "sender_id": r.account_id,
                                    "sender_name": sender_name,
                                    "send_time": r.send_time,
                                    "body": body_plain
                                })
                            })
                            .collect::<Vec<_>>();
                        ("live", list)
                    }
                    Err(_) => ("cache", search_cached_messages(&snap, query, room_id, limit)),
                }
            } else {
                ("cache", search_cached_messages(&snap, query, room_id, limit))
            };

            tool_ok_json(json!({
                "query": query,
                "room_id": room_id,
                "source": source,
                "count": results.len(),
                "results": results
            }))
        }

        "thk_list_tasks" => {
            let scope = arg_str(args, "scope").unwrap_or("my_open");
            let room_id = arg_u64(args, "room_id")
                .filter(|&id| id > 0)
                .or(snap.active_room_id);

            let (source, tasks): (&str, Vec<Value>) = match scope {
                "room" => {
                    let Some(rid) = room_id else {
                        return tool_err("No room_id provided and no active room selected.");
                    };
                    if let Some(ref cli) = client {
                        match cli.get_room_tasks(rid).await {
                            Ok(live) => (
                                "live",
                                live.iter()
                                    .map(|t| api_task_to_json(t, &snap))
                                    .collect(),
                            ),
                            Err(_) => ("cache", cached_room_tasks_json(&snap, rid)),
                        }
                    } else {
                        ("cache", cached_room_tasks_json(&snap, rid))
                    }
                }
                "my_open" | "created_by_me" | "done" => {
                    let status_filter = match scope {
                        "done" => Some(TaskStatus::Done),
                        "my_open" => Some(TaskStatus::Open),
                        _ => None,
                    };
                    if let Some(ref cli) = client {
                        match cli.get_my_tasks(status_filter).await {
                            Ok(live) => {
                                let my_id = snap.my_account_id;
                                let list = live
                                    .iter()
                                    .filter(|t| match scope {
                                        "my_open" => {
                                            t.status == TaskStatus::Open
                                                && (my_id == 0 || t.account_id == my_id)
                                        }
                                        "created_by_me" => {
                                            my_id == 0 || t.assigned_by_account_id == my_id
                                        }
                                        "done" => {
                                            t.status == TaskStatus::Done
                                                && (my_id == 0
                                                    || t.account_id == my_id
                                                    || t.assigned_by_account_id == my_id)
                                        }
                                        _ => true,
                                    })
                                    .map(|t| api_task_to_json(t, &snap))
                                    .collect();
                                ("live", list)
                            }
                            Err(_) => ("cache", cached_my_tasks_json(&snap, scope)),
                        }
                    } else {
                        ("cache", cached_my_tasks_json(&snap, scope))
                    }
                }
                other => {
                    return tool_err(format!(
                        "Invalid scope '{other}'. Expected one of: room, my_open, created_by_me, done."
                    ));
                }
            };

            tool_ok_json(json!({
                "scope": scope,
                "source": source,
                "count": tasks.len(),
                "tasks": tasks
            }))
        }

        "thk_list_bookmarks" => {
            let room_filter = arg_u64(args, "room_id").filter(|&id| id > 0);
            let limit = arg_u64(args, "limit").unwrap_or(40).clamp(1, 100) as usize;

            let (source, bookmarks) = if snap.bookmarks.is_empty() {
                if let Some(ref cli) = client {
                    match cli.get_bookmarks().await {
                        Ok(live) => {
                            let list = live
                                .into_iter()
                                .filter(|b| room_filter.is_none_or(|rf| b.room_id == rf))
                                .take(limit)
                                .map(|b| {
                                    let rname = room_name_from_snapshot(&snap, b.room_id);
                                    let sender = snap
                                        .accounts_names
                                        .get(&b.account_id)
                                        .cloned()
                                        .unwrap_or_else(|| format!("Account #{}", b.account_id));
                                    let body_plain =
                                        bbcode::to_plain_text_resolved(&b.body, "vi", |aid| {
                                            snap.accounts_names.get(&aid).cloned()
                                        });
                                    json!({
                                        "room_id": b.room_id,
                                        "room_name": rname,
                                        "message_id": b.message_id,
                                        "sender_name": sender,
                                        "body": body_plain
                                    })
                                })
                                .collect::<Vec<_>>();
                            ("live", list)
                        }
                        Err(_) => ("cache", Vec::new()),
                    }
                } else {
                    ("cache", Vec::new())
                }
            } else {
                let list = snap
                    .bookmarks
                    .iter()
                    .filter(|b| room_filter.is_none_or(|rf| b.room_id == rf))
                    .take(limit)
                    .map(|b| {
                        json!({
                            "room_id": b.room_id,
                            "room_name": b.room_name,
                            "message_id": b.message_id,
                            "sender_name": b.sender_name,
                            "body": b.body_plain
                        })
                    })
                    .collect();
                ("cache", list)
            };

            tool_ok_json(json!({
                "source": source,
                "count": bookmarks.len(),
                "bookmarks": bookmarks
            }))
        }

        "thk_get_room_info" => {
            let Some(room_id) = arg_u64(args, "room_id")
                .filter(|&id| id > 0)
                .or(snap.active_room_id)
            else {
                return tool_err("No room_id provided and no active room selected.");
            };
            let room_snap = snap.rooms.iter().find(|r| r.room_id == room_id);
            let mut description = room_snap.map(|r| r.description.clone()).unwrap_or_default();
            let mut members_json: Vec<Value> = Vec::new();
            let mut files_json: Vec<Value> = Vec::new();

            if let Some(ref cli) = client {
                if let Ok(members) = cli
                    .get_room_members_with_fallback(room_id, None, &[], None)
                    .await
                {
                    members_json = members
                        .into_iter()
                        .take(100)
                        .map(|m| {
                            let name = if !m.name.trim().is_empty() {
                                m.name
                            } else {
                                snap.accounts_names
                                    .get(&m.account_id)
                                    .cloned()
                                    .unwrap_or_else(|| format!("Account #{}", m.account_id))
                            };
                            json!({
                                "account_id": m.account_id,
                                "name": name,
                                "role": m.role.as_api_str(),
                                "organization": m.organization_name
                            })
                        })
                        .collect();
                }
                if let Ok(files) = cli.list_room_files(room_id, None).await {
                    files_json = files
                        .into_iter()
                        .take(40)
                        .map(|f| {
                            json!({
                                "file_id": f.file_id,
                                "filename": f.filename,
                                "filesize": f.filesize,
                                "upload_time": f.upload_time,
                                "uploader_name": f.uploader_name
                            })
                        })
                        .collect();
                }
                if description.trim().is_empty() {
                    if let Ok(chat) = cli.load_chat(room_id, None, None, 1).await {
                        if let Some(desc) = chat.description {
                            description = desc;
                        }
                    }
                }
            }

            tool_ok_json(json!({
                "room_id": room_id,
                "name": room_name_from_snapshot(&snap, room_id),
                "room_type": room_snap.map(|r| r.room_type.as_str()).unwrap_or("group"),
                "readonly": room_snap.is_some_and(|r| r.readonly),
                "pinned": room_snap.is_some_and(|r| r.pinned),
                "description": description,
                "members_count": members_json.len(),
                "members": members_json,
                "files_count": files_json.len(),
                "files": files_json
            }))
        }

        "thk_insert_draft" => {
            let Some(text) = arg_str(args, "text") else {
                return tool_err("Missing required parameter 'text'.");
            };
            let room_id = arg_u64(args, "room_id").filter(|&id| id > 0);
            if runtime
                .bridge_tx
                .send(McpBridgeAction::InsertDraft {
                    room_id,
                    text: text.to_string(),
                })
                .is_err()
            {
                return tool_err("THK-Chat UI bridge channel is closed.");
            }
            tool_ok_json(json!({
                "inserted": true,
                "room_id": room_id.or(snap.active_room_id),
                "note": "Draft inserted into THK-Chat composer for user review."
            }))
        }

        "thk_send_message" => {
            if !allow_write {
                return tool_err(
                    "Write tools are disabled in THK-Chat MCP Server settings. Enable 'Allow AI write tools' or use 'thk_insert_draft' instead.",
                );
            }
            let Some(room_id) = arg_u64(args, "room_id").filter(|&id| id > 0) else {
                return tool_err("Missing or invalid required parameter 'room_id'.");
            };
            let Some(body) = arg_str(args, "body") else {
                return tool_err("Missing required parameter 'body'.");
            };
            let Some(ref cli) = client else {
                return tool_err("THK-Chat is not authenticated with Chatwork.");
            };
            match cli.send_chat(room_id, body, None).await {
                Ok(sent) => tool_ok_json(json!({
                    "sent": true,
                    "room_id": sent.room_id,
                    "message_id": sent.message_id
                })),
                Err(err) => tool_err(format!("Failed to send Chatwork message: {err}")),
            }
        }

        "thk_create_task" => {
            if !allow_write {
                return tool_err(
                    "Write tools are disabled in THK-Chat MCP Server settings. Enable 'Allow AI write tools' to create tasks.",
                );
            }
            let Some(room_id) = arg_u64(args, "room_id").filter(|&id| id > 0) else {
                return tool_err("Missing or invalid required parameter 'room_id'.");
            };
            let Some(body) = arg_str(args, "body") else {
                return tool_err("Missing required parameter 'body'.");
            };
            let mut assignees: Vec<u64> = args
                .get("assignee_ids")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| {
                            v.as_u64()
                                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
                        })
                        .filter(|&id| id > 0)
                        .collect()
                })
                .unwrap_or_default();
            if assignees.is_empty() && snap.my_account_id > 0 {
                assignees.push(snap.my_account_id);
            }
            if assignees.is_empty() {
                return tool_err("Missing assignee_ids and current account_id is unknown.");
            }
            let (limit_time, limit_type) = match arg_str(args, "limit_date") {
                Some(date_str) => match parse_local_date_time(date_str, "23:59") {
                    Ok(ts) => (Some(ts), TaskLimitType::Date),
                    Err(err) => {
                        return tool_err(format!(
                            "Invalid limit_date '{date_str}' (expected YYYY-MM-DD): {err}"
                        ));
                    }
                },
                None => (None, TaskLimitType::None),
            };
            let Some(ref cli) = client else {
                return tool_err("THK-Chat is not authenticated with Chatwork.");
            };
            match cli
                .create_task(room_id, body, &assignees, limit_time, limit_type)
                .await
            {
                Ok(created) => tool_ok_json(json!({
                    "created": true,
                    "count": created.len(),
                    "task_ids": created.iter().map(|t| t.task_id).collect::<Vec<_>>()
                })),
                Err(err) => tool_err(format!("Failed to create task: {err}")),
            }
        }

        "thk_schedule_message" => {
            if !allow_write {
                return tool_err(
                    "Write tools are disabled in THK-Chat MCP Server settings. Enable 'Allow AI write tools' to schedule messages.",
                );
            }
            let Some(room_id) = arg_u64(args, "room_id").filter(|&id| id > 0) else {
                return tool_err("Missing or invalid required parameter 'room_id'.");
            };
            let Some(body) = arg_str(args, "body") else {
                return tool_err("Missing required parameter 'body'.");
            };
            let Some(date_str) = arg_str(args, "date") else {
                return tool_err("Missing required parameter 'date' (YYYY-MM-DD).");
            };
            let Some(time_str) = arg_str(args, "time") else {
                return tool_err("Missing required parameter 'time' (HH:MM).");
            };
            let scheduled_at = match parse_local_date_time(date_str, time_str) {
                Ok(ts) => ts,
                Err(err) => return tool_err(format!("Invalid schedule date/time: {err}")),
            };
            let now_unix = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            if scheduled_at <= now_unix - 30 {
                return tool_err("Scheduled time must be in the future.");
            }
            let room_name = room_name_from_snapshot(&snap, room_id);
            if runtime
                .bridge_tx
                .send(McpBridgeAction::ScheduleMessage {
                    room_id,
                    room_name: room_name.clone(),
                    body: body.to_string(),
                    scheduled_at,
                })
                .is_err()
            {
                return tool_err("THK-Chat UI bridge channel is closed.");
            }
            tool_ok_json(json!({
                "scheduled": true,
                "room_id": room_id,
                "room_name": room_name,
                "scheduled_at": scheduled_at
            }))
        }

        unknown => tool_err(format!("Unknown MCP tool: '{unknown}'.")),
    }
}

fn cached_room_messages_json(
    snap: &McpWorkspaceSnapshot,
    room_id: u64,
    limit: usize,
) -> Vec<Value> {
    let Some(msgs) = snap.messages_by_room.get(&room_id) else {
        return Vec::new();
    };
    let start = msgs.len().saturating_sub(limit);
    msgs[start..]
        .iter()
        .map(|m| {
            json!({
                "message_id": m.message_id,
                "sender_id": m.sender_id,
                "sender_name": m.sender_name,
                "send_time": m.send_time,
                "body": m.body_plain
            })
        })
        .collect()
}

fn search_cached_messages(
    snap: &McpWorkspaceSnapshot,
    query: &str,
    room_id: Option<u64>,
    limit: usize,
) -> Vec<Value> {
    let q_lower = query.to_ascii_lowercase();
    let mut hits = Vec::new();
    for (&rid, msgs) in &snap.messages_by_room {
        if room_id.is_some_and(|want| want != rid) {
            continue;
        }
        let rname = room_name_from_snapshot(snap, rid);
        for m in msgs.iter().rev() {
            if m.body_plain.to_ascii_lowercase().contains(&q_lower)
                || m.sender_name.to_ascii_lowercase().contains(&q_lower)
            {
                hits.push(json!({
                    "room_id": rid,
                    "room_name": rname,
                    "message_id": m.message_id,
                    "sender_id": m.sender_id,
                    "sender_name": m.sender_name,
                    "send_time": m.send_time,
                    "body": m.body_plain
                }));
                if hits.len() >= limit {
                    return hits;
                }
            }
        }
    }
    hits
}

fn cached_room_tasks_json(snap: &McpWorkspaceSnapshot, room_id: u64) -> Vec<Value> {
    snap.tasks_by_room
        .get(&room_id)
        .map(|list| list.iter().map(task_snapshot_to_json).collect())
        .unwrap_or_default()
}

fn cached_my_tasks_json(snap: &McpWorkspaceSnapshot, scope: &str) -> Vec<Value> {
    let my_id = snap.my_account_id;
    snap.my_tasks
        .iter()
        .filter(|t| match scope {
            "my_open" => {
                t.status.eq_ignore_ascii_case("open") && (my_id == 0 || t.assignee_id == my_id)
            }
            "created_by_me" => my_id == 0 || t.assigned_by_id == my_id,
            "done" => {
                t.status.eq_ignore_ascii_case("done")
                    && (my_id == 0 || t.assignee_id == my_id || t.assigned_by_id == my_id)
            }
            _ => true,
        })
        .map(task_snapshot_to_json)
        .collect()
}

fn task_snapshot_to_json(t: &McpTaskSnapshot) -> Value {
    json!({
        "task_id": t.task_id,
        "room_id": t.room_id,
        "room_name": t.room_name,
        "assignee_id": t.assignee_id,
        "assignee_name": t.assignee_name,
        "assigned_by_id": t.assigned_by_id,
        "assigned_by_name": t.assigned_by_name,
        "body": t.body_plain,
        "limit_time": t.limit_time,
        "status": t.status
    })
}

fn api_task_to_json(t: &crate::api::models::Task, snap: &McpWorkspaceSnapshot) -> Value {
    let rname = room_name_from_snapshot(snap, t.room_id);
    let assignee = snap
        .accounts_names
        .get(&t.account_id)
        .cloned()
        .unwrap_or_else(|| format!("Account #{}", t.account_id));
    let assigned_by = snap
        .accounts_names
        .get(&t.assigned_by_account_id)
        .cloned()
        .unwrap_or_else(|| format!("Account #{}", t.assigned_by_account_id));
    let body_plain = bbcode::to_plain_text_resolved(&t.body, "vi", |aid| {
        snap.accounts_names.get(&aid).cloned()
    });
    json!({
        "task_id": t.task_id,
        "room_id": t.room_id,
        "room_name": rname,
        "assignee_id": t.account_id,
        "assignee_name": assignee,
        "assigned_by_id": t.assigned_by_account_id,
        "assigned_by_name": assigned_by,
        "body": body_plain,
        "limit_time": (t.limit_time > 0).then_some(t.limit_time),
        "status": t.status.as_api_str()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_test_runtime(
        secret: &str,
        allow_write: bool,
    ) -> (
        Arc<McpServerRuntime>,
        tokio::sync::mpsc::UnboundedReceiver<McpBridgeAction>,
    ) {
        let mut messages_by_room = HashMap::new();
        messages_by_room.insert(
            5001,
            vec![
                McpMessageSnapshot {
                    message_id: "m1".into(),
                    sender_id: 2002,
                    sender_name: "An Nguyen".into(),
                    send_time: 1_797_400_000,
                    body_plain: "Please review PR #144 before release.".into(),
                },
                McpMessageSnapshot {
                    message_id: "m2".into(),
                    sender_id: 1001,
                    sender_name: "Binh".into(),
                    send_time: 1_797_400_120,
                    body_plain: "Confirmed, running QA sweep now.".into(),
                },
            ],
        );

        let mut accounts_names = HashMap::new();
        accounts_names.insert(1001, "Binh".into());
        accounts_names.insert(2002, "An Nguyen".into());

        let snapshot = McpWorkspaceSnapshot {
            my_account_id: 1001,
            my_name: "Binh".into(),
            active_room_id: Some(5001),
            rooms: vec![
                McpRoomSnapshot {
                    room_id: 5001,
                    name: "Core Engineering".into(),
                    room_type: "group".into(),
                    unread_num: 4,
                    mention_num: 1,
                    task_num: 2,
                    pinned: true,
                    description: "Main dev room".into(),
                    readonly: false,
                },
                McpRoomSnapshot {
                    room_id: 5002,
                    name: "An Nguyen".into(),
                    room_type: "direct".into(),
                    unread_num: 0,
                    mention_num: 0,
                    task_num: 0,
                    pinned: false,
                    description: String::new(),
                    readonly: false,
                },
            ],
            messages_by_room,
            tasks_by_room: HashMap::new(),
            my_tasks: vec![McpTaskSnapshot {
                task_id: 901,
                room_id: 5001,
                room_name: "Core Engineering".into(),
                assignee_id: 1001,
                assignee_name: "Binh".into(),
                assigned_by_id: 2002,
                assigned_by_name: "An Nguyen".into(),
                body_plain: "Verify MCP server".into(),
                limit_time: Some(1_797_500_000),
                status: "open".into(),
            }],
            bookmarks: vec![McpBookmarkSnapshot {
                room_id: 5001,
                room_name: "Core Engineering".into(),
                message_id: "m1".into(),
                sender_name: "An Nguyen".into(),
                body_plain: "Please review PR #144 before release.".into(),
            }],
            accounts_names,
        };

        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let runtime = Arc::new(McpServerRuntime {
            snapshot: Arc::new(RwLock::new(snapshot)),
            client: Arc::new(RwLock::new(None)),
            bridge_tx: tx,
            secret_key: Arc::new(RwLock::new(secret.to_string())),
            allow_write_tools: Arc::new(AtomicBool::new(allow_write)),
        });
        (runtime, rx)
    }

    #[tokio::test]
    async fn mcp_server_e2e_health_cors_auth_tools_draft_and_write_guard() {
        let secret = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let (runtime, mut bridge_rx) = build_test_runtime(secret, false);
        let handle = start_mcp_server(0, Arc::clone(&runtime))
            .await
            .expect("start MCP server on ephemeral port");
        let port = handle.bound_port;
        assert!(port > 0);

        let base = format!("http://127.0.0.1:{port}");
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();

        // 1. GET /health (unauthenticated, zero secrets)
        let health = http.get(format!("{base}/health")).send().await.unwrap();
        assert_eq!(health.status().as_u16(), 200);
        let health_json: Value = health.json().await.unwrap();
        assert_eq!(health_json["status"], "ok");
        assert_eq!(health_json["server"], "thk-chat-mcp");
        assert_eq!(health_json["stateless"], true);
        assert_eq!(health_json["writeToolsEnabled"], false);

        // 2. OPTIONS /mcp CORS preflight
        let cors = http
            .request(reqwest::Method::OPTIONS, format!("{base}/mcp"))
            .send()
            .await
            .unwrap();
        assert_eq!(cors.status().as_u16(), 204);
        assert_eq!(
            cors.headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("*")
        );
        assert!(cors
            .headers()
            .get("access-control-allow-headers")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .contains("mcp-session-id"));

        // 3. 401 Missing key
        let unauth = http
            .post(format!("{base}/mcp"))
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status().as_u16(), 401);

        // 4. 403 Wrong key (both query & bearer)
        let forbidden_q = http
            .post(format!("{base}/mcp?key=wrongkey"))
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
            .send()
            .await
            .unwrap();
        assert_eq!(forbidden_q.status().as_u16(), 403);

        let forbidden_b = http
            .post(format!("{base}/mcp"))
            .header("Authorization", "Bearer wrongkey")
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
            .send()
            .await
            .unwrap();
        assert_eq!(forbidden_b.status().as_u16(), 403);

        // 5. `initialize` via `?key=` query auth
        let init_resp = http
            .post(format!("{base}/mcp?key={secret}"))
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2025-03-26", "capabilities": {} }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(init_resp.status().as_u16(), 200);
        let init_json: Value = init_resp.json().await.unwrap();
        assert_eq!(init_json["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(init_json["result"]["serverInfo"]["name"], "thk-chat-mcp");

        // 6. `notifications/initialized` via Bearer auth -> 202 Accepted
        let notif_resp = http
            .post(format!("{base}/mcp"))
            .header("Authorization", format!("Bearer {secret}"))
            .json(&json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}}))
            .send()
            .await
            .unwrap();
        assert_eq!(notif_resp.status().as_u16(), 202);

        // 7. `tools/list` when write tools disabled (8 tools, no thk_send_message)
        let list_ro: Value = http
            .post(format!("{base}/mcp?key={secret}"))
            .json(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let ro_names: Vec<&str> = list_ro["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert_eq!(ro_names.len(), 8);
        assert!(ro_names.contains(&"thk_workspace_overview"));
        assert!(ro_names.contains(&"thk_insert_draft"));
        assert!(!ro_names.contains(&"thk_send_message"));

        // 8. `tools/call` -> `thk_workspace_overview`
        let ov_resp: Value = http
            .post(format!("{base}/mcp?key={secret}"))
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "thk_workspace_overview", "arguments": {} }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ov_resp["result"]["isError"], false);
        let ov_text = ov_resp["result"]["content"][0]["text"].as_str().unwrap();
        let ov_data: Value = serde_json::from_str(ov_text).unwrap();
        assert_eq!(ov_data["my_name"], "Binh");
        assert_eq!(ov_data["total_unread"], 4);
        assert_eq!(ov_data["open_my_tasks"], 1);

        // 9. `tools/call` -> `thk_list_rooms` + `thk_get_room_messages`
        let rooms_resp: Value = http
            .post(format!("{base}/mcp"))
            .header("Authorization", format!("Bearer {secret}"))
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": { "name": "thk_list_rooms", "arguments": { "unread_only": true } }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let rooms_data: Value =
            serde_json::from_str(rooms_resp["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(rooms_data["count"], 1);
        assert_eq!(rooms_data["rooms"][0]["room_id"], 5001);

        let msgs_resp: Value = http
            .post(format!("{base}/mcp?key={secret}"))
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": { "name": "thk_get_room_messages", "arguments": { "limit": 10 } }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let msgs_data: Value =
            serde_json::from_str(msgs_resp["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(msgs_data["room_id"], 5001);
        assert_eq!(msgs_data["count"], 2);
        assert!(msgs_data["messages"][0]["body"]
            .as_str()
            .unwrap()
            .contains("PR #144"));

        // 10. `tools/call` -> `thk_insert_draft` delivers McpBridgeAction::InsertDraft!
        let draft_resp: Value = http
            .post(format!("{base}/mcp?key={secret}"))
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {
                    "name": "thk_insert_draft",
                    "arguments": { "room_id": 5001, "text": "LGTM! Ready to ship." }
                }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(draft_resp["result"]["isError"], false);
        let action = bridge_rx.try_recv().expect("bridge_rx should receive InsertDraft");
        assert_eq!(
            action,
            McpBridgeAction::InsertDraft {
                room_id: Some(5001),
                text: "LGTM! Ready to ship.".to_string(),
            }
        );

        // 11. Write tool (`thk_send_message`) MUST return `isError: true` when disabled
        let blocked_send: Value = http
            .post(format!("{base}/mcp?key={secret}"))
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 7,
                "method": "tools/call",
                "params": {
                    "name": "thk_send_message",
                    "arguments": { "room_id": 5001, "body": "should be blocked" }
                }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(blocked_send["result"]["isError"], true);

        // 12. Toggle `allow_write_tools` live (no restart!) -> `tools/list` exposes all 11 tools
        runtime.allow_write_tools.store(true, Ordering::Relaxed);
        let list_rw: Value = http
            .post(format!("{base}/mcp?key={secret}"))
            .json(&json!({"jsonrpc": "2.0", "id": 8, "method": "tools/list", "params": {}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let rw_names: Vec<&str> = list_rw["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert_eq!(rw_names.len(), 11);
        assert!(rw_names.contains(&"thk_send_message"));
        assert!(rw_names.contains(&"thk_create_task"));
        assert!(rw_names.contains(&"thk_schedule_message"));

        // 13. Clean stop releases port
        handle.stop();
        assert!(
            TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
                Duration::from_millis(150),
            )
            .is_err(),
            "stopped MCP server must no longer accept connections"
        );
    }
}
