//! OpenAPI reference for the primary HTTP operations used by THK-Chat.
use std::sync::OnceLock;

use serde_json::{json, Map, Value};
use url::Url;

use super::{APP_PROTOCOL_VERSION, PROTOCOL_VERSION};
use crate::domain::translator::ProviderKind;

const CHAT: &str = "Chatwork Gateway";
const REALTIME: &str = "Chatwork Realtime";
const FILES: &str = "Files";
const TRANSLATION: &str = "Translation";
const UPDATES: &str = "App Updates";
const AI: &str = "AI Providers";
const MCP: &str = "MCP Server";

pub(crate) fn reference() -> &'static Value {
    static REFERENCE: OnceLock<Value> = OnceLock::new();
    REFERENCE.get_or_init(|| {
        let mut doc = Reference::default();
        add_chatwork(&mut doc);
        add_chatwork_ai_search(&mut doc);
        add_files_and_realtime(&mut doc);
        add_translation_and_updates(&mut doc);
        add_ai_and_mcp(&mut doc);
        let tags = [CHAT, REALTIME, FILES, TRANSLATION, UPDATES, AI, MCP]
            .map(|name| json!({ "name": name }));
        json!({
            "openapi": "3.1.1",
            "info": {
                "title": "THK-Chat API reference",
                "version": crate::app::APP_VERSION,
                "description": "Primary operations used by the app. Chatwork Gateway is the web client protocol. Examples are illustrative; tenant responses and fallback requests may vary."
            },
            "servers": [{ "url": crate::app::CHATWORK_URL.trim_end_matches('/') }],
            "tags": tags,
            "components": { "securitySchemes": {
                "chatworkSession": { "type": "apiKey", "in": "header", "name": "Cookie", "description": "Existing authenticated Chatwork browser session." },
                "geminiWebSession": { "type": "apiKey", "in": "header", "name": "Cookie", "description": "Existing authenticated Google browser session." },
                "bearerAuth": { "type": "http", "scheme": "bearer" },
                "geminiKey": { "type": "apiKey", "in": "header", "name": "x-goog-api-key" },
                "anthropicKey": { "type": "apiKey", "in": "header", "name": "x-api-key" },
                "mcpKey": { "type": "apiKey", "in": "query", "name": "key" }
            }},
            "paths": doc.paths
        })
    })
}

pub(crate) fn export(host: &str, mcp_port: u16) -> String {
    let mut doc = reference().clone();
    if let Some(origin) = display_origin(host) {
        doc["servers"][0]["url"] = json!(origin);
    }
    for (path, method) in [("/health", "get"), ("/mcp", "post")] {
        doc["paths"][path][method]["servers"][0]["url"] =
            json!(format!("http://127.0.0.1:{mcp_port}"));
    }
    serde_json::to_string_pretty(&doc).expect("OpenAPI JSON is serializable")
}

pub(crate) fn display_origin(endpoint: &str) -> Option<String> {
    let url = Url::parse(endpoint).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
}

#[derive(Default)]
struct Reference {
    paths: Map<String, Value>,
}

impl Reference {
    fn add(&mut self, method: &str, path: &str, operation: Value) {
        self.paths.entry(path).or_insert_with(|| json!({}))[method] = operation;
    }

    fn gateway(
        &mut self,
        path: &str,
        summary: &str,
        tag: &str,
        params: impl IntoIterator<Item = Value>,
        payload: Value,
        required_body: &[&str],
        result: Value,
    ) {
        let mut query = vec![
            param("myid", "query", true, json!(1001), "Current account ID."),
            param(
                "_v",
                "query",
                true,
                json!(PROTOCOL_VERSION),
                "Gateway protocol version.",
            ),
            param(
                "_av",
                "query",
                true,
                json!(APP_PROTOCOL_VERSION),
                "Client protocol version.",
            ),
            param("ln", "query", true, json!("en"), "Gateway language."),
        ];
        query.extend(params);
        let mut payload = payload;
        payload["_t"] = json!("<csrf-token>");
        let mut schema = example_schema(&payload);
        let mut required = required_body.to_vec();
        required.push("_t");
        schema["required"] = json!(required);
        schema["properties"]["_t"]["description"] =
            json!("CSRF token obtained from the active session.");
        if schema["properties"].get("limit_type").is_some() {
            schema["properties"]["limit_type"]["enum"] = json!(["none", "date", "time"]);
            schema["properties"]["task_limit"]["description"] =
                json!("Unix timestamp in seconds when a deadline is set.");
        }

        self.add("post", path, json!({
            "tags": [tag],
            "summary": summary,
            "security": [{ "chatworkSession": [] }],
            "parameters": query,
            "requestBody": form_body("pdata", schema, payload),
            "responses": {
                "200": json_response(
                    "Gateway response. Check status.success for application-level errors.",
                    json!({ "status": { "success": true }, "result": result }),
                ),
                "default": { "description": "HTTP error, expired session, or gateway rejection. Response format varies." }
            }
        }));
    }
}

fn param(name: &str, location: &str, required: bool, example: Value, description: &str) -> Value {
    json!({
        "name": name, "in": location, "required": required,
        "description": description, "schema": example_schema(&example), "example": example
    })
}

fn query(name: &str, required: bool, example: Value, description: &str) -> Value {
    param(name, "query", required, example, description)
}

fn room_query() -> Value {
    query("room_id", true, json!(5001), "Chatwork room ID.")
}

fn add_chatwork_ai_search(doc: &mut Reference) {
    use super::ai_search::{CREATE, RESULT, SEND};

    doc.gateway(
        "/gateway/get_access_token.php",
        "Get a short-lived Chatwork web access token",
        CHAT,
        [],
        json!({}),
        &[],
        json!({ "access_token": "<web-access-token>", "refresh_after": 300 }),
    );
    let create = json!({
        "query": CREATE.trim(),
        "variables": { "input": { "context": "accounts", "contextId": "1001", "title": "Bàn giao" } }
    });
    let send = json!({
        "query": SEND.trim(),
        "variables": { "input": {
            "conversationId": "<conversation-id>",
            "message": json!({ "schemaVersion": "1.0", "node": { "type": "ai_search", "query": "Bàn giao" } }).to_string(),
            "promptHint": "ai_search"
        } }
    });
    let poll = json!({
        "query": RESULT.trim(),
        "variables": { "conversationId": "<conversation-id>" }
    });
    let result = json!({
        "data": { "node": { "__typename": "AiSecretaryConversation", "messages": { "edges": [
            { "node": { "__typename": "AiSecretaryAiMessage", "message": json!({
                "schemaVersion": "1.0", "node": {
                    "type": "ai_search_result", "query": "Bàn giao", "answer": "Thứ Hai",
                    "content": [{ "type": "paragraph", "text": "Thứ Hai" }],
                    "search_scope": { "hit_room_count": 1, "hit_message_count": 1 },
                    "sources": [{ "room_id": "5001", "messages": [
                        { "message_id": "42", "account_id": "1001", "excerpt": "Bàn giao thứ Hai.", "posted_at": 1735552800 }
                    ] }]
                }
            }).to_string() } }
        ] } } }
    });
    doc.add("post", "/graphql", json!({
        "tags": [CHAT],
        "summary": "Chatwork AI Search Mode",
        "description": "Chatwork web protocol. Create a conversation, send one question, then poll that conversation for its answer and source messages. The answer message is a JSON-encoded string.",
        "security": [{ "chatworkSession": [], "bearerAuth": [] }],
        "parameters": [param("x-csrf-token", "header", true, json!("<csrf-token>"), "CSRF token from the active Chatwork session.")],
        "requestBody": {
            "required": true,
            "content": { "application/json": {
                "schema": { "type": "object", "required": ["query", "variables"], "properties": {
                    "query": { "type": "string", "description": "GraphQL document." },
                    "variables": { "type": "object", "description": "Operation-specific input.", "anyOf": [
                        example_schema(&create["variables"]), example_schema(&send["variables"]), example_schema(&poll["variables"])
                    ] }
                }},
                "examples": {
                    "createConversation": { "value": create },
                    "sendQuestion": { "value": send },
                    "pollAnswer": { "value": poll }
                }
            }}
        },
        "responses": {
            "200": {
                "description": "GraphQL data or application errors. A successful poll without an AI message is still pending.",
                "content": { "application/json": {
                    "schema": { "type": "object", "properties": {
                        "data": { "type": ["object", "null"] }, "errors": { "type": "array", "items": { "type": "object" } }
                    }},
                    "examples": {
                        "createConversation": { "value": { "data": { "createAiSecretaryConversation": {
                            "__typename": "CreateAiSecretaryConversationPayload", "conversationId": "<conversation-id>"
                        } } } },
                        "sendQuestion": { "value": { "data": { "sendAiSecretaryMessage": {
                            "__typename": "SendAiSecretaryMessagePayload"
                        } } } },
                        "answer": { "value": result }
                    }
                }}
            },
            "default": { "description": "HTTP failure such as expired session or request rate limit." }
        }
    }));
}

fn example_schema(example: &Value) -> Value {
    match example {
        Value::Object(entries)
            if !entries.is_empty()
                && entries
                    .keys()
                    .all(|key| key.bytes().all(|byte| byte.is_ascii_digit())) =>
        {
            json!({ "type": "object", "additionalProperties": example_schema(entries.values().next().unwrap()) })
        }
        Value::Object(entries) => {
            let properties: Map<_, _> = entries
                .iter()
                .map(|(key, value)| (key.clone(), example_schema(value)))
                .collect();
            json!({ "type": "object", "properties": properties })
        }
        Value::Array(items) => {
            let item_schema = items
                .first()
                .map(example_schema)
                .filter(|first| {
                    items
                        .iter()
                        .skip(1)
                        .all(|item| example_schema(item) == *first)
                })
                .unwrap_or_else(|| json!({}));
            json!({ "type": "array", "items": item_schema })
        }
        Value::String(_) => json!({ "type": "string" }),
        Value::Bool(_) => json!({ "type": "boolean" }),
        Value::Number(number) if number.is_i64() || number.is_u64() => json!({ "type": "integer" }),
        Value::Number(_) => json!({ "type": "number" }),
        Value::Null => json!({}),
    }
}

fn form_body(field: &str, schema: Value, example: Value) -> Value {
    json!({
        "required": true,
        "content": { "application/x-www-form-urlencoded": {
            "schema": {
                "type": "object", "required": [field],
                "properties": { (field): {
                    "type": "string",
                    "description": "JSON-encoded string. See contentSchema for decoded fields.",
                    "contentMediaType": "application/json", "contentSchema": schema
                }}
            },
            "example": { (field): example.to_string() }
        }}
    })
}

fn json_body(example: Value, required: &[&str]) -> Value {
    let mut schema = example_schema(&example);
    schema["required"] = json!(required);
    json!({ "required": true, "content": { "application/json": { "schema": schema, "example": example } } })
}

fn json_response(description: &str, example: Value) -> Value {
    json!({ "description": description, "content": {
        "application/json": { "schema": example_schema(&example), "example": example }
    } })
}

fn add_chatwork(doc: &mut Reference) {
    doc.gateway("/gateway/init_load.php", "Load the workspace", CHAT, [
        query("rid", true, json!(0), "Initial workspace cursor."),
        query("with_unconnected_in_organization", false, json!(1), "Include unconnected organization accounts when supported."),
    ], json!({}), &[], json!({
        "room_dat": { "5001": { "n": "Example group", "m": { "1001": "admin", "2002": "member" } } },
        "account_dat": { "1001": { "aid": 1001, "nm": "Example user" } }
    }));
    doc.gateway(
        "/gateway/get_update.php",
        "Poll for updates",
        REALTIME,
        [
            query(
                "account_id",
                true,
                json!(1001),
                "Account ID receiving updates.",
            ),
            query("last_id", true, json!("0"), "Last update cursor."),
            query(
                "ver",
                true,
                json!(PROTOCOL_VERSION),
                "Update protocol version.",
            ),
            query("new", true, json!(1), "Request the current update format."),
        ],
        json!({}),
        &[],
        json!({ "last_id": "123", "update_info": { "i": 1, "lt": 1700000100 } }),
    );
    let messages = json!({
        "chat_list": [{ "id": "184500001", "aid": 2002, "msg": "Example message", "tm": 1700000100 }],
        "file_dat": { "42": { "fn": "notes.txt", "aid": 2002, "fs": 2048 } },
    });
    doc.gateway(
        "/gateway/load_chat.php",
        "Load room messages and optional metadata",
        CHAT,
        [
            room_query(),
            query(
                "last_chat_id",
                false,
                json!("0"),
                "Cursor for newer messages.",
            ),
            query(
                "first_chat_id",
                false,
                json!("0"),
                "Older message cursor in supported fallback requests.",
            ),
            query("jump_to_chat_id", false, json!("0"), "Message to jump to."),
            query("unread_num", false, json!(0), "Unread count flag."),
            query("bookmark", false, json!(1), "Include bookmarks."),
            query("file", false, json!(1), "Include room files."),
            query("desc", false, json!(1), "Include room description."),
            query(
                "task",
                false,
                json!(1),
                "Include room tasks when requested.",
            ),
        ],
        json!({ "load_file_version": "2" }),
        &[],
        messages.clone(),
    );
    doc.gateway(
        "/gateway/load_old_chat.php",
        "Load older room messages",
        CHAT,
        [
            room_query(),
            query(
                "first_chat_id",
                true,
                json!("184500001"),
                "Oldest loaded message ID.",
            ),
        ],
        json!({}),
        &[],
        messages,
    );
    doc.gateway(
        "/gateway/send_chat.php",
        "Send or edit a message",
        CHAT,
        [
            room_query(),
            query(
                "edit_id",
                false,
                json!("184500001"),
                "Existing message ID when editing.",
            ),
            query("read", true, json!(1), "Mark the room read."),
            param(
                "x-cw-task-edit-multi-enabled",
                "header",
                true,
                json!("true"),
                "Chatwork client capability flag.",
            ),
        ],
        json!({ "text": "Example reply" }),
        &["text"],
        json!({ "new_message_id": "184500002" }),
    );
    doc.gateway("/gateway/search_message.php", "Search messages by keyword", CHAT, [
        param("x-cw-task-edit-multi-enabled", "header", true, json!("true"), "Chatwork client capability flag."),
    ], json!({ "room_id": 0, "opt": { "q": "release", "aid": 2002, "page": 2 } }),
        &["room_id", "opt"],
        json!({ "max_results": 200, "msg_dat": { "184500001": {
            "id": "184500001", "rid": "5001", "aid": "2002", "msg": "Release notes", "tm": 1700000100
        } } }));
    doc.paths["/gateway/search_message.php"]["post"]["requestBody"]["content"]
        ["application/x-www-form-urlencoded"]["schema"]["properties"]["pdata"]["contentSchema"]
        ["properties"]["opt"]["required"] = json!(["q"]);
    doc.gateway(
        "/gateway/get_room_info.php",
        "Read room metadata and members",
        CHAT,
        [
            query("rid", true, json!(5001), "Room ID."),
            query(
                "load_file_version",
                true,
                json!("2"),
                "Room file metadata format.",
            ),
        ],
        json!({}),
        &[],
        json!({ "member_dat": { "1001": "admin", "2002": "member" } }),
    );
    let account = json!({ "aid": 1001, "nm": "Example user" });
    doc.gateway(
        "/gateway/get_account_info.php",
        "Load account profiles",
        CHAT,
        [],
        json!({ "aid": [1001, 2002] }),
        &["aid"],
        json!({ "account_dat": { "1001": account.clone() } }),
    );
    doc.gateway("/gateway/get_contact_list.php", "Read contacts and pending requests", CHAT, [],
        json!({}), &[], json!({ "contact_dat": { "1001": account.clone() }, "request_dat": {}, "myrequest_dat": {} }));
    doc.gateway(
        "/gateway/get_detail_account_info.php",
        "Read the current account profile",
        CHAT,
        [
            query("aid", true, json!(1001), "Account ID."),
            query(
                "get_priv_setting",
                true,
                json!(1),
                "Include profile privacy settings.",
            ),
        ],
        json!({}),
        &[],
        account,
    );
    doc.gateway(
        "/gateway/get_category.php",
        "List Chatwork categories",
        CHAT,
        [],
        json!({}),
        &[],
        json!({ "cat_dat": { "42": { "name": "Example category", "list": [5001] } } }),
    );
    doc.gateway("/gateway/load_task.php", "List tasks in a room", CHAT, [
        room_query(), query("status", true, json!("open"), "Task status: open or done."),
    ], json!({}), &[], json!({ "task_dat": { "8001": {
        "tid": 8001, "rid": 5001, "aid": 2002, "aaid": 1001, "body": "Review release", "lt": 1700009000, "ltt": "date", "st": "open"
    } } }));
    let task = json!({ "task": "Review release", "assign": [2002], "limit_type": "date", "task_limit": 1700009000 });
    doc.gateway(
        "/gateway/add_task.php",
        "Create tasks for selected members",
        CHAT,
        [room_query()],
        task.clone(),
        &["task", "assign", "limit_type"],
        json!({ "task_ids": ["8001"] }),
    );
    doc.gateway(
        "/gateway/edit_task.php",
        "Update a task",
        CHAT,
        [
            room_query(),
            query("task_id", true, json!(8001), "Task ID to update."),
            param(
                "x-cw-task-edit-multi-enabled",
                "header",
                true,
                json!("true"),
                "Enables the task editor protocol.",
            ),
        ],
        task,
        &["task", "assign", "limit_type"],
        json!({ "task_ids": ["8001"] }),
    );
}

fn add_files_and_realtime(doc: &mut Reference) {
    doc.gateway("/gateway/get_upload_file_info_sig_v4.php", "Obtain a signed S3 upload form", FILES, [
        room_query(),
        param("x-cw-task-edit-multi-enabled", "header", true, json!("true"), "Chatwork client capability flag."),
    ], json!({
        "list": [{ "key": 0, "name": "notes.txt", "size": 2048, "message": "Example attachment" }],
        "noredirect": true, "region": "tokyo"
    }), &["list", "noredirect", "region"], json!({
        "upload_info": [{
            "key": 0, "uri": "room/example/notes.txt",
            "upload_url": "https://example-bucket.s3.amazonaws.com",
            "policy": "<signed-policy>", "x-amz-signature": "<signature>"
        }]
    }));
    let binary = json!({ "schema": { "type": "string", "format": "binary" } });
    doc.add("get", "/gateway/download_file.php", json!({
        "tags": [FILES], "summary": "Download an attachment",
        "security": [{ "chatworkSession": [] }],
        "parameters": [
            query("file_id", true, json!(42), "Chatwork attachment ID."),
            query("bin", true, json!(1), "Return the file as binary data.")
        ],
        "responses": {
            "200": { "description": "File data; the actual media type depends on the attachment.", "content": { "application/octet-stream": binary } },
            "3XX": { "description": "Redirect to the file download URL." },
            "default": { "description": "The file cannot be downloaded." }
        }
    }));
    doc.add("post", "/", json!({
        "tags": [FILES], "summary": "Upload bytes to the signed S3 URL",
        "description": "Use the exact URL and form fields issued by Chatwork. The file must be the last multipart part.",
        "servers": [{ "url": "https://tky-chat-work-appdata.s3.amazonaws.com", "description": "Default when the gateway does not return an upload URL." }],
        "requestBody": { "required": true, "content": { "multipart/form-data": {
            "schema": { "type": "object", "required": ["key", "policy", "x-amz-signature", "file"], "properties": {
                "key": { "type": "string", "description": "Object key from upload_info.uri." },
                "policy": { "type": "string", "description": "Server-issued upload policy." },
                "x-amz-signature": { "type": "string", "description": "Server-issued signature." },
                "file": { "type": "string", "format": "binary" }
            }, "additionalProperties": { "type": "string" } }
        }}},
        "responses": {
            "2XX": { "description": "S3 received the upload." },
            "3XX": { "description": "S3 returned a finalize redirect.", "headers": {
                "Location": { "schema": { "type": "string", "format": "uri" } }
            }},
            "default": { "description": "S3 rejected the multipart upload." }
        }
    }));
    doc.gateway(
        "/gateway/get_pusher_auth.php",
        "Authorize the private Pusher channel",
        REALTIME,
        [
            query(
                "socket_id",
                true,
                json!("123.456"),
                "Socket ID from the connection-established event.",
            ),
            query(
                "channel_name",
                true,
                json!("private-example"),
                "Channel assigned by Chatwork.",
            ),
        ],
        json!({}),
        &[],
        json!({ "auth": "<channel-authorization>" }),
    );
    doc.add("get", "/app/{key}", json!({
        "tags": [REALTIME], "summary": "Upgrade to Pusher WebSocket",
        "description": "The server sends a connection event with a socket ID. Subscribe after getting channel authorization from Chatwork.",
        "servers": [{ "url": "https://ws-{cluster}.pusher.com", "variables": { "cluster": { "default": "example", "description": "Cluster supplied by Chatwork." } } }],
        "parameters": [
            param("key", "path", true, json!("<pusher-key>"), "App key supplied by Chatwork."),
            query("protocol", true, json!(7), "Pusher protocol version."),
            query("client", true, json!("js"), "Pusher client type."),
            query("version", true, json!("4.4.0"), "Pusher client version."),
            query("flash", true, json!(false), "Flash capability flag."),
        ],
        "responses": {
            "101": { "description": "Switching Protocols. Chatwork sends update notifications on the socket." },
            "default": { "description": "WebSocket connection could not be established." }
        }
    }));
}

fn add_translation_and_updates(doc: &mut Reference) {
    for (kind, label, example) in [
        (
            ProviderKind::GoogleGtx,
            "Google GTX",
            json!([[["Xin chào", "Hello"]], null, "en"]),
        ),
        (
            ProviderKind::GoogleWeb,
            "Google Web / Client5",
            json!([["Xin chào", "en"]]),
        ),
        (
            ProviderKind::MyMemory,
            "MyMemory",
            json!({ "responseData": { "translatedText": "Xin chào" }, "responseStatus": 200 }),
        ),
    ] {
        let endpoint = Url::parse(kind.default_endpoint()).expect("fixed translation endpoint");
        let mut servers = vec![json!({ "url": endpoint.origin().ascii_serialization() })];
        let mut params = vec![query("q", true, json!("Hello"), "Text to translate.")];
        if kind == ProviderKind::MyMemory {
            params.push(query(
                "langpair",
                true,
                json!("autodetect|vi"),
                "Source and target language codes.",
            ));
        } else {
            let client = if kind == ProviderKind::GoogleGtx {
                "gtx"
            } else {
                "dict-chrome-ex"
            };
            params.extend([
                query(
                    "client",
                    true,
                    json!(client),
                    "Translation client identifier.",
                ),
                query("sl", true, json!("auto"), "Source language."),
                query("tl", true, json!("vi"), "Target language."),
            ]);
            if kind == ProviderKind::GoogleGtx {
                params.push(query("dt", true, json!("t"), "Request translated text."));
            } else {
                let client5 = Url::parse(ProviderKind::GoogleClient5.default_endpoint()).unwrap();
                servers.insert(0, json!({ "url": client5.origin().ascii_serialization() }));
            }
        }
        doc.add("get", endpoint.path(), json!({
            "tags": [TRANSLATION], "summary": label, "servers": servers,
            "parameters": params,
            "responses": { "200": json_response("Translation and source language when available.", example),
                "default": { "description": "The provider rejected the translation or was unavailable." } }
        }));
    }
    let release = json!({
        "tag_name": "v2.26.26", "name": "THK-Chat v2.26.26", "body": "Release notes",
        "html_url": "https://example.com/releases/v2.26.26",
        "draft": false, "prerelease": false,
        "assets": [{ "name": "THK-Chat-Windows-x64.zip", "size": 16000000, "browser_download_url": "https://example.com/download.zip" }]
    });
    let releases_path = format!("/repos/{}/releases", crate::updater::REPOSITORY);
    for (suffix, title, example) in [
        ("", "List release candidates", json!([release.clone()])),
        ("/latest", "Check the latest release", release),
    ] {
        let params = if suffix.is_empty() {
            vec![query(
                "per_page",
                false,
                json!(15),
                "Maximum releases per page.",
            )]
        } else {
            vec![]
        };
        doc.add("get", &format!("{releases_path}{suffix}"), json!({
            "tags": [UPDATES], "summary": title, "servers": [{ "url": "https://api.github.com" }],
            "parameters": params,
            "responses": { "200": json_response("Release metadata and downloadable assets.", example),
                "default": { "description": "GitHub API error, for example rate limiting." } }
        }));
    }
}

fn add_ai_and_mcp(doc: &mut Reference) {
    use crate::config::AiProviderKind as Kind;
    let compatible = [
        Kind::OpenAi,
        Kind::OpenRouter,
        Kind::Groq,
        Kind::Cloudflare,
        Kind::Ollama,
        Kind::Custom,
    ];
    let compatible_servers: Vec<Value> = compatible.into_iter().map(|kind| {
        let mut server = json!({ "url": kind.default_base_url(), "description": kind.display_name() });
        if kind == Kind::Cloudflare {
            server["variables"] = json!({ "ACCOUNT_ID": { "default": "example", "description": "Cloudflare account ID." } });
        }
        server
    }).collect();
    doc.add("post", "/chat/completions", json!({
        "tags": [AI], "summary": "OpenAI-compatible AI request",
        "servers": compatible_servers,
        "security": [{ "bearerAuth": [] }, {}],
        "requestBody": json_body(json!({
            "model": "example-model", "messages": [{ "role": "user", "content": "Example prompt" }],
            "temperature": 0.3, "max_tokens": 1536, "stream": false
        }), &["model", "messages"]),
        "responses": {
            "200": json_response("Assistant output.", json!({ "choices": [{ "message": { "content": "Example answer" } }] })),
            "default": { "description": "Provider rejected the request or was unavailable." }
        }
    }));
    doc.add("post", "/models/{model}:generateContent", json!({
        "tags": [AI], "summary": "Google Gemini content generation",
        "servers": [{ "url": Kind::Gemini.default_base_url() }], "security": [{ "geminiKey": [] }],
        "parameters": [param("model", "path", true, json!("gemini-2.5-flash"), "Configured model identifier.")],
        "requestBody": json_body(json!({
            "contents": [{ "role": "user", "parts": [{ "text": "Example prompt" }] }],
            "generationConfig": { "temperature": 0.3, "maxOutputTokens": 1536 }
        }), &["contents"]),
        "responses": {
            "200": json_response("Generated candidates.", json!({ "candidates": [{ "content": { "parts": [{ "text": "Example answer" }] } }] })),
            "default": { "description": "Provider rejected the request or was unavailable." }
        }
    }));
    doc.add("post", "/messages", json!({
        "tags": [AI], "summary": "Anthropic Claude Messages",
        "servers": [{ "url": Kind::Anthropic.default_base_url() }], "security": [{ "anthropicKey": [] }],
        "parameters": [param("anthropic-version", "header", true, json!("2023-06-01"), "Anthropic API version.")],
        "requestBody": json_body(json!({
            "model": "example-model", "system": "Example instruction",
            "messages": [{ "role": "user", "content": "Example prompt" }], "max_tokens": 1536
        }), &["model", "messages", "max_tokens"]),
        "responses": {
            "200": json_response("Assistant content blocks.", json!({ "content": [{ "type": "text", "text": "Example answer" }] })),
            "default": { "description": "Provider rejected the request or was unavailable." }
        }
    }));
    doc.add("post", "/_/BardChatUi/data/assistant.lamda.BardFrontendService/StreamGenerate", json!({
        "tags": [AI], "summary": "Gemini Web streaming protocol",
        "description": "The configured Google account can add an /u/{account} prefix to this path.",
        "servers": [{ "url": Kind::GeminiWeb.default_base_url() }], "security": [{ "geminiWebSession": [] }],
        "parameters": [
            query("bl", true, json!("<frontend-build>"), "Frontend build label."),
            query("hl", true, json!("en"), "Web UI language."),
            query("_reqid", true, json!(100000), "Request ID."),
            query("rt", true, json!("c"), "Stream response mode."),
        ],
        "requestBody": { "required": true, "content": { "application/x-www-form-urlencoded": {
            "schema": { "type": "object", "required": ["f.req"], "properties": {
                "f.req": { "type": "string", "contentMediaType": "application/json", "description": "JSON-encoded Gemini Web payload." },
                "at": { "type": "string", "description": "Page-issued request token when present." }
            }}
        }}},
        "responses": {
            "200": { "description": "Framed Gemini Web stream.", "content": { "text/plain": { "schema": { "type": "string" } } } },
            "default": { "description": "Web session rejected or service unavailable." }
        }
    }));
    let local = json!([{ "url": "http://127.0.0.1:3847" }]);
    doc.add(
        "get",
        "/health",
        json!({
            "tags": [MCP], "summary": "Check whether the local MCP server is up",
            "servers": local, "security": [],
            "responses": { "200": json_response("Local server health.", json!({
                "status": "ok", "server": "THK-Chat", "version": crate::app::APP_VERSION,
                "stateless": true, "writeToolsEnabled": false
            })) }
        }),
    );
    doc.add("post", "/mcp", json!({
        "tags": [MCP], "summary": "Call the local MCP JSON-RPC endpoint",
        "description": "THK-Chat also supports an operator-configured remote MCP endpoint for AI tools.",
        "servers": local, "security": [{ "bearerAuth": [] }, { "mcpKey": [] }],
        "requestBody": json_body(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }), &["jsonrpc", "method"]),
        "responses": {
            "200": json_response("JSON-RPC result or error.", json!({ "jsonrpc": "2.0", "id": 1, "result": { "tools": [] } })),
            "202": { "description": "Notification accepted without a JSON-RPC response." },
            "401": json_response("Missing credentials.", json!({ "error": "unauthorized", "message": "Missing MCP secret key." })),
            "403": json_response("Invalid credentials.", json!({ "error": "forbidden", "message": "Invalid MCP secret key." }))
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_reference_exports_operations_and_redacts_the_configured_origin() {
        let doc: Value = serde_json::from_str(&export(
            "https://user:pass@www.chatwork.com/path-token?key=secret#fragment",
            5399,
        ))
        .unwrap();
        assert_eq!(doc["openapi"], "3.1.1");
        assert_eq!(doc["servers"][0]["url"], "https://www.chatwork.com");
        assert_eq!(
            doc["paths"]["/mcp"]["post"]["servers"][0]["url"],
            "http://127.0.0.1:5399"
        );
        let send = &doc["paths"]["/gateway/send_chat.php"]["post"];
        assert!(send["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "room_id" && p["required"] == true));
        let body = &send["requestBody"]["content"]["application/x-www-form-urlencoded"];
        let pdata: Value =
            serde_json::from_str(body["example"]["pdata"].as_str().unwrap()).unwrap();
        assert_eq!(
            pdata,
            json!({"_t": "<csrf-token>", "text": "Example reply"})
        );
        assert_eq!(
            send["responses"]["200"]["content"]["application/json"]["example"]["result"]
                ["new_message_id"],
            "184500002"
        );
        assert_eq!(display_origin("file:///local-only"), None);
    }
}
