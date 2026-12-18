//! Chatwork file listing, bounded preview download, streaming download-to-disk, S3 SigV4 upload, and delete.
//!
//! Synchronized 1:1 with live Chatwork Web `index.js` (`CLIENT_VER = "1.80a"`):
//! - `list_room_files` via `/gateway/load_chat.php` with `file=1`
//! - Trusted Chatwork/KDDI host validation before sending session cookies
//! - `download_file_bytes` with `max_bytes` guard (2 MiB text / 25 MiB Office / 64 MiB media)
//! - `stream_download_to_path` writing via atomic `.part` file with progress callback
//! - `upload_file` & `upload_file_bytes`: Probe #0 3-step S3 SigV4 (`get_upload_file_info_sig_v4.php`
//!   -> multipart S3 POST -> finalize `/gateway/{cmd}.php`) with legacy `upload_file.php` fallback
//! - `delete_file`: `POST /gateway/delete_file.php` with `pdata: {"f": [file_id]}`

use crate::api::models::{
    parse_files, pick_str, pick_u64, sanitize_chatwork_url, value_to_string, Account,
    FileAttachment,
};
use crate::api::{ApiError, ChatworkClient};
use reqwest::header::CONTENT_TYPE;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use tokio::io::AsyncWriteExt;
use tracing::{debug, warn};

const DEFAULT_S3_UPLOAD_URL: &str = "https://tky-chat-work-appdata.s3.amazonaws.com";

/// Preview size safety limits matching `src/file-preview.js`.
pub const MAX_TEXT_PREVIEW_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_OFFICE_PREVIEW_BYTES: u64 = 25 * 1024 * 1024;
pub const MAX_MEDIA_PREVIEW_BYTES: u64 = 64 * 1024 * 1024;

/// Build the canonical Chatwork gateway binary download URL for `file_id`.
pub fn build_download_url(base_url: &str, file_id: u64) -> String {
    format!(
        "{}/gateway/download_file.php?file_id={}&bin=1",
        base_url.trim_end_matches('/'),
        file_id
    )
}

/// Build the lightweight Chatwork gateway preview/thumbnail URL for `file_id`.
pub fn build_preview_url(base_url: &str, file_id: u64) -> String {
    format!(
        "{}/gateway/preview_file.php?bin=1&preview=1&file_id={}",
        base_url.trim_end_matches('/'),
        file_id
    )
}

/// Returns ordered, deduplicated trusted candidate URLs for downloading or previewing `file`
/// (matching `window.__thkFiles.previewUrls` in `src/files.js`).
pub fn candidate_download_urls(base_url: &str, file: &FileAttachment) -> Vec<String> {
    let mut urls = Vec::new();
    let mut seen = HashSet::new();

    let mut push_trusted = |raw: &str| {
        let clean = sanitize_chatwork_url(base_url, raw);
        if !clean.is_empty() && seen.insert(clean.clone()) {
            urls.push(clean);
        }
    };

    push_trusted(&file.download_url);
    if file.file_id > 0 {
        let gateway = build_download_url(base_url, file.file_id);
        push_trusted(&gateway);
    }
    push_trusted(&file.preview_url);
    urls
}

/// Infer a safe MIME type string from a filename's extension.
pub fn guess_mime_type(filename: &str) -> &'static str {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "xml" => "application/xml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" => "text/javascript",
        "zip" => "application/zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "doc" => "application/msword",
        "xls" => "application/vnd.ms-excel",
        "ppt" => "application/vnd.ms-powerpoint",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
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
    /// List all files uploaded to `room_id` via `/gateway/load_chat.php` (`file=1`).
    ///
    /// Tries the canonical Chatwork Web query+pdata format first, then falls back to
    /// the exact `src/files.js` `FormData` multipart format and `/gateway.php?cmd=load_chat`
    /// if the gateway rejects a parameter variant.
    pub async fn list_room_files(
        &self,
        room_id: u64,
        contacts: Option<&HashMap<u64, Account>>,
    ) -> Result<Vec<FileAttachment>, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }

        let query = vec![
            ("room_id", room_id.to_string()),
            ("last_chat_id", "0".to_string()),
            ("first_chat_id", "0".to_string()),
            ("jump_to_chat_id", "0".to_string()),
            ("unread_num", "0".to_string()),
            ("bookmark", "0".to_string()),
            ("file", "1".to_string()),
            ("desc", "0".to_string()),
            ("task", "0".to_string()),
        ];

        let pdata_canonical = json!({
            "load_file_version": "2",
            "room_id": room_id,
            "last_chat_id": 0,
            "first_chat_id": 0,
            "limit_num": 1,
            "file": 1,
        });

        let json = match self
            .post_gateway("load_chat.php", &query, pdata_canonical.clone())
            .await
        {
            Ok(v) => v,
            Err(err) if is_gateway_fallback_err(&err) => {
                // Exact `src/files.js` proven live convention: multipart FormData with `pdata`.
                let raw_lang = self.language().to_ascii_lowercase();
                let gw_lang = if raw_lang.starts_with("ja") {
                    "ja"
                } else if raw_lang.starts_with("zh") {
                    "zh-tw"
                } else {
                    "en"
                };
                let files_js_pdata = json!({
                    "_v": crate::api::PROTOCOL_VERSION,
                    "_av": crate::api::APP_PROTOCOL_VERSION,
                    "ln": gw_lang,
                    "room_id": room_id,
                    "last_chat_id": 0,
                    "limit_num": 1,
                    "file": 1,
                    "load_file_version": "2",
                });
                match self
                    .post_multipart_gateway(
                        "load_chat.php",
                        &[],
                        files_js_pdata,
                        reqwest::multipart::Form::new,
                    )
                    .await
                {
                    Ok(v) => v,
                    Err(err2) if is_gateway_fallback_err(&err2) => {
                        self.post_gateway_cmd("load_chat", &query, pdata_canonical)
                            .await?
                    }
                    Err(err2) => return Err(err2),
                }
            }
            Err(err) => return Err(err),
        };

        Ok(parse_files(&json, room_id, self.base_url(), contacts))
    }

    /// Download a trusted Chatwork file URL into memory, strictly enforcing `max_bytes`.
    ///
    /// - Rejects any URL outside trusted Chatwork/KDDI origins so session cookies never leak.
    /// - When `reject_html` is `true`, rejects `text/html` responses (e.g. error/login pages
    ///   when fetching images, Office documents, or PDFs).
    /// - Aborts immediately if `Content-Length` or accumulated streamed bytes exceed `max_bytes`.
    pub async fn download_file_bytes(
        &self,
        url: &str,
        max_bytes: u64,
        reject_html: bool,
    ) -> Result<Vec<u8>, ApiError> {
        if max_bytes == 0 {
            return Err(ApiError::InvalidInput("max_bytes must be positive".into()));
        }
        let trusted_url = sanitize_chatwork_url(self.base_url(), url);
        if trusted_url.is_empty() {
            return Err(ApiError::InvalidInput(format!(
                "refusing to download from untrusted URL: {url}"
            )));
        }

        let mut resp = self
            .http_client()
            .get(&trusted_url)
            .header(reqwest::header::ACCEPT, "*/*")
            .send()
            .await?;

        self.check_http_status(&resp)?;

        if let Some(content_len) = resp.content_length() {
            if content_len > max_bytes {
                return Err(ApiError::FileTooLarge {
                    size: content_len,
                    limit: max_bytes,
                });
            }
        }

        let content_type = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if reject_html && content_type.contains("text/html") {
            let preview = resp
                .text()
                .await
                .unwrap_or_default()
                .to_ascii_lowercase();
            if preview.contains("login.php") || preview.contains("cw-login") {
                return Err(ApiError::SessionExpired(
                    "file download returned login HTML".into(),
                ));
            }
            return Err(ApiError::Parse(
                "file endpoint returned HTML instead of binary content".into(),
            ));
        }

        let capacity = resp
            .content_length()
            .map(|n| n.min(max_bytes).min(8 * 1024 * 1024) as usize)
            .unwrap_or(0);
        let mut buf = Vec::with_capacity(capacity);

        while let Some(chunk) = resp.chunk().await? {
            let next_len = (buf.len() as u64).saturating_add(chunk.len() as u64);
            if next_len > max_bytes {
                return Err(ApiError::FileTooLarge {
                    size: next_len,
                    limit: max_bytes,
                });
            }
            buf.extend_from_slice(&chunk);
        }

        Ok(buf)
    }

    /// Download bytes for a `FileAttachment`, trying all trusted candidate URLs in order
    /// (matching `src/file-preview.js` `fetchBlob`).
    pub async fn download_attachment_bytes(
        &self,
        file: &FileAttachment,
        max_bytes: u64,
        reject_html: bool,
    ) -> Result<Vec<u8>, ApiError> {
        if file.filesize > max_bytes {
            return Err(ApiError::FileTooLarge {
                size: file.filesize,
                limit: max_bytes,
            });
        }

        let candidates = candidate_download_urls(self.base_url(), file);
        if candidates.is_empty() {
            return Err(ApiError::InvalidInput(
                "file has no trusted Chatwork download URL".into(),
            ));
        }

        let mut last_err: Option<ApiError> = None;
        for url in candidates {
            match self.download_file_bytes(&url, max_bytes, reject_html).await {
                Ok(bytes) => return Ok(bytes),
                Err(err @ ApiError::SessionExpired(_)) => return Err(err),
                Err(err @ ApiError::FileTooLarge { .. }) => return Err(err),
                Err(err) => last_err = Some(err),
            }
        }

        Err(last_err.unwrap_or_else(|| ApiError::Network("failed to download file".into())))
    }

    /// Stream a Chatwork file URL directly to `dest_path` on disk, invoking `on_progress`
    /// with `(downloaded_bytes, total_bytes)` as chunks arrive.
    ///
    /// Writes into a temporary `.part` sibling and renames atomically upon completion so
    /// interrupted downloads never leave a half-written target file.
    pub async fn stream_download_to_path<F>(
        &self,
        url: &str,
        dest_path: &Path,
        mut on_progress: F,
    ) -> Result<u64, ApiError>
    where
        F: FnMut(u64, Option<u64>),
    {
        let trusted_url = sanitize_chatwork_url(self.base_url(), url);
        if trusted_url.is_empty() {
            return Err(ApiError::InvalidInput(format!(
                "refusing to stream download from untrusted URL: {url}"
            )));
        }

        if let Some(parent) = dest_path.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent).await?;
            }
        }

        let mut resp = self
            .http_client()
            .get(&trusted_url)
            .header(reqwest::header::ACCEPT, "*/*")
            .send()
            .await?;

        self.check_http_status(&resp)?;
        let total = resp.content_length();
        on_progress(0, total);

        let part_path = temp_part_path(dest_path);
        let write_result = async {
            let mut file = tokio::fs::File::create(&part_path).await?;
            let mut downloaded: u64 = 0;

            while let Some(chunk) = resp.chunk().await? {
                file.write_all(&chunk).await?;
                downloaded = downloaded.saturating_add(chunk.len() as u64);
                on_progress(downloaded, total);
            }
            file.flush().await?;
            file.sync_data().await?;
            drop(file);

            // On Windows, `rename` fails if destination already exists; remove first when present.
            if tokio::fs::try_exists(dest_path).await.unwrap_or(false) {
                let _ = tokio::fs::remove_file(dest_path).await;
            }
            tokio::fs::rename(&part_path, dest_path).await?;
            Ok::<u64, ApiError>(downloaded)
        }
        .await;

        if write_result.is_err() {
            let _ = tokio::fs::remove_file(&part_path).await;
        }
        write_result
    }

    /// Upload a local file on disk to `room_id` via multipart POST to `/gateway/upload_file.php`.
    pub async fn upload_file(
        &self,
        room_id: u64,
        file_path: &Path,
        message: Option<&str>,
    ) -> Result<FileAttachment, ApiError> {
        let filename = file_path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                ApiError::InvalidInput(format!("invalid file path: {}", file_path.display()))
            })?
            .to_string();

        let bytes = tokio::fs::read(file_path).await?;
        let mime = guess_mime_type(&filename);
        self.upload_file_bytes(room_id, &filename, bytes, Some(mime), message)
            .await
    }

    /// Upload raw in-memory bytes (e.g. pasted clipboard screenshot) to `room_id`.
    ///
    /// Probe #0 implements live Chatwork Web's 3-step S3 SigV4 upload flow:
    /// 1. `POST /gateway/get_upload_file_info_sig_v4.php?room_id={rid}`
    /// 2. Multipart `POST` directly to S3 with SigV4 policy fields + `file`
    /// 3. Finalize `POST /gateway/{cmd}.php` with redirect query params + `filename` and `pdata: {"with_message": msg}`
    ///
    /// Falls back cleanly to legacy `/gateway/upload_file.php` if step 1 fails.
    pub async fn upload_file_bytes(
        &self,
        room_id: u64,
        filename: &str,
        bytes: Vec<u8>,
        mime_type: Option<&str>,
        message: Option<&str>,
    ) -> Result<FileAttachment, ApiError> {
        if room_id == 0 {
            return Err(ApiError::InvalidInput("room_id must be non-zero".into()));
        }
        let clean_name = filename.trim();
        if clean_name.is_empty() {
            return Err(ApiError::InvalidInput("filename cannot be empty".into()));
        }
        if bytes.is_empty() {
            return Err(ApiError::InvalidInput("cannot upload empty file".into()));
        }

        let filesize = bytes.len() as u64;
        let mime = mime_type
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| guess_mime_type(clean_name))
            .to_string();
        let message_text = message.unwrap_or("").to_string();

        // Probe #0: 3-step S3 SigV4 upload flow verified 1:1 against live Chatwork Web `index.js`.
        match self
            .upload_file_via_s3_sigv4(room_id, clean_name, &bytes, &message_text)
            .await
        {
            Ok(Some(att)) => return Ok(att),
            Ok(None) => {
                debug!(
                    "S3 SigV4 upload info unavailable for room {}; falling back to legacy upload_file.php",
                    room_id
                );
            }
            Err(err) => {
                warn!("S3 SigV4 upload failed for room {}: {}", room_id, err);
                return Err(err);
            }
        }

        let name_owned = clean_name.to_string();
        let pdata = json!({
            "room_id": room_id,
            "message": message_text,
            "text": message_text,
        });

        let json = self
            .post_multipart_gateway(
                "upload_file.php",
                &[("room_id", room_id.to_string())],
                pdata,
                move || {
                    let part = reqwest::multipart::Part::bytes(bytes.clone())
                        .file_name(name_owned.clone());
                    let part = part.mime_str(&mime).unwrap_or_else(|_| {
                        reqwest::multipart::Part::bytes(bytes.clone()).file_name(name_owned.clone())
                    });
                    let mut form = reqwest::multipart::Form::new()
                        .text("room_id", room_id.to_string())
                        .part("file", part);
                    if !message_text.is_empty() {
                        form = form.text("message", message_text.clone());
                    }
                    form
                },
            )
            .await?;

        Ok(parse_uploaded_file(
            &json,
            room_id,
            self.my_id(),
            clean_name,
            filesize,
            self.base_url(),
        ))
    }

    async fn upload_file_via_s3_sigv4(
        &self,
        room_id: u64,
        clean_name: &str,
        bytes: &[u8],
        message_text: &str,
    ) -> Result<Option<FileAttachment>, ApiError> {
        let filesize = bytes.len() as u64;
        let step1_query = [("room_id", room_id.to_string())];
        let step1_pdata = build_s3_upload_info_pdata(clean_name, filesize, message_text);
        const CW_UPLOAD_HEADERS: &[(&str, &str)] = &[("x-cw-task-edit-multi-enabled", "true")];

        let step1_json = match self
            .post_gateway_with_headers(
                "get_upload_file_info_sig_v4.php",
                &step1_query,
                step1_pdata,
                CW_UPLOAD_HEADERS,
            )
            .await
        {
            Ok(v) => v,
            Err(ApiError::HttpStatus {
                status: 404 | 405, ..
            }) => return Ok(None),
            Err(err) => return Err(err),
        };

        let Some(info) = parse_s3_upload_info(&step1_json, clean_name) else {
            return Err(ApiError::Parse(
                "get_upload_file_info_sig_v4.php returned no valid S3 upload_info entry".into(),
            ));
        };
        if !is_trusted_s3_upload_url(&info.upload_url) {
            return Err(ApiError::InvalidInput(format!(
                "refusing to upload file bytes to untrusted S3 URL: {}",
                info.upload_url
            )));
        }

        // Step 2: Multipart POST directly to S3 with exact SigV4 fields (NO Chatwork cookies,
        // NO extra non-policy fields — AWS S3 rejects any extra field with HTTP 403).
        let mut form = reqwest::multipart::Form::new().percent_encode_noop();
        for (k, v) in &info.form_fields {
            form = form.text(k.clone(), v.clone());
        }
        let safe_part_name = clean_name.replace(['"', '\\', '\r', '\n'], "_");
        let file_part = reqwest::multipart::Part::bytes(bytes.to_vec())
            .file_name(safe_part_name.clone())
            .mime_str("application/octet-stream")
            .unwrap_or_else(|_| {
                reqwest::multipart::Part::bytes(bytes.to_vec()).file_name(safe_part_name)
            });
        // AWS S3 POST policy requires `file` to be the final multipart field.
        form = form.part("file", file_part);

        let s3_client = reqwest::Client::builder()
            .user_agent(crate::app::USER_AGENT)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(15))
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .map_err(|e| ApiError::Network(format!("failed to build S3 upload client: {e}")))?;

        let s3_resp = s3_client
            .post(&info.upload_url)
            .multipart(form)
            .send()
            .await?;

        let s3_status = s3_resp.status();
        let redirect_location = s3_resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        if !s3_status.is_success() && !s3_status.is_redirection() {
            let body_snippet: String = s3_resp
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(300)
                .collect();
            return Err(ApiError::HttpStatus {
                status: s3_status.as_u16(),
                body: format!("S3 upload rejected: {body_snippet}"),
            });
        }

        // Step 3: Finalize upload via Chatwork gateway callback endpoint (matches `Vce.redirect`
        // in live Chatwork Web `index.js`: extracts `cmd` & `with_message`, strips `cmd`/`with_message`/`_t`,
        // sets `filename`, and posts `{ "with_message": ... }` in `pdata`).
        let redirect_source = info
            .redirect_url
            .as_deref()
            .or(redirect_location.as_deref())
            .unwrap_or("");
        let finalize = parse_s3_finalize_target(redirect_source, room_id, clean_name);
        let finalize_query_refs: Vec<(&str, String)> = finalize
            .query
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect();
        let finalize_with_message = finalize
            .with_message
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(message_text);

        let finalize_json = self
            .post_gateway_with_headers(
                &finalize.endpoint,
                &finalize_query_refs,
                json!({ "with_message": finalize_with_message }),
                CW_UPLOAD_HEADERS,
            )
            .await?;

        let mut att = parse_uploaded_file(
            &finalize_json,
            room_id,
            self.my_id(),
            clean_name,
            filesize,
            self.base_url(),
        );
        if att.file_id == 0 {
            if let Some(fid) = finalize.file_id.filter(|&id| id > 0) {
                att.file_id = fid;
                if att.download_url.is_empty() {
                    att.download_url = build_download_url(self.base_url(), fid);
                }
            }
        }

        Ok(Some(att))
    }

    /// Delete an uploaded file by `file_id`.
    ///
    /// Matches live Chatwork Web `index.js`: `POST /gateway/delete_file.php` with `pdata: {"f": [file_id]}`.
    #[allow(dead_code)]
    pub async fn delete_file(&self, file_id: u64) -> Result<(), ApiError> {
        if file_id == 0 {
            return Err(ApiError::InvalidInput("file_id must be non-zero".into()));
        }
        let pdata = build_delete_file_pdata(file_id);
        match self.post_gateway("delete_file.php", &[], pdata).await {
            Ok(_) => Ok(()),
            Err(err) if is_gateway_fallback_err(&err) => {
                self.post_gateway(
                    "delete_file.php",
                    &[("file_id", file_id.to_string())],
                    json!({ "file_id": file_id }),
                )
                .await?;
                Ok(())
            }
            Err(err) => Err(err),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct S3UploadInfo {
    upload_url: String,
    form_fields: Vec<(String, String)>,
    redirect_url: Option<String>,
}

fn build_s3_upload_info_pdata(filename: &str, size: u64, message: &str) -> Value {
    json!({
        "list": [{
            "key": 0,
            "name": filename,
            "size": size,
            "message": message,
        }],
        "noredirect": true,
        "region": "tokyo",
    })
}

fn build_delete_file_pdata(file_id: u64) -> Value {
    json!({ "f": [file_id] })
}

fn is_trusted_s3_upload_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return false;
    }
    let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    host.ends_with(".amazonaws.com")
        || host == "chatwork.com"
        || host.ends_with(".chatwork.com")
        || host == "kcw.kddi.ne.jp"
        || host.ends_with(".kcw.kddi.ne.jp")
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct S3FinalizeTarget {
    endpoint: String,
    query: Vec<(String, String)>,
    with_message: Option<String>,
    file_id: Option<u64>,
}

fn parse_s3_upload_info(raw: &Value, filename: &str) -> Option<S3UploadInfo> {
    let result = raw.get("result").unwrap_or(raw);
    let entry = result
        .get("upload_info")
        .and_then(|u| {
            u.as_array()
                .and_then(|a| a.first())
                .or_else(|| u.as_object().and_then(|o| o.get("0").or_else(|| o.values().next())))
        })
        .or_else(|| result.get("list").and_then(|l| l.as_array()).and_then(|a| a.first()))
        .or_else(|| result.as_array().and_then(|a| a.first()))
        .unwrap_or(result);

    let obj = entry.as_object()?;
    let fields_obj: &Map<String, Value> = obj
        .get("form")
        .or_else(|| obj.get("fields"))
        .or_else(|| obj.get("params"))
        .or_else(|| obj.get("s3_params"))
        .and_then(Value::as_object)
        .unwrap_or(obj);

    // Live Chatwork `get_upload_file_info_sig_v4.php` returns `key: 0` (the batch list index)
    // and `uri: "<s3-object-key>"` (`o.append("key", e.uri)` in Chatwork Web `index.js`).
    // Always prefer `uri` over `key`, and never accept a bare integer batch index as the S3 key.
    let key = {
        let uri = pick_str(fields_obj, &["uri", "s3_key", "object_key"]);
        if !uri.is_empty() {
            uri
        } else {
            let fallback_key = pick_str(fields_obj, &["key"]);
            if fallback_key.chars().all(|c| c.is_ascii_digit()) {
                String::new()
            } else {
                fallback_key
            }
        }
    };
    let policy = pick_str(fields_obj, &["policy"]);
    let signature = pick_str(
        fields_obj,
        &["x-amz-signature", "X-Amz-Signature", "signature"],
    );
    if key.is_empty() || policy.is_empty() || signature.is_empty() {
        return None;
    }

    let upload_url = {
        let found = pick_str(obj, &["upload_url", "url", "action", "endpoint"]);
        if found.is_empty() {
            DEFAULT_S3_UPLOAD_URL.to_string()
        } else {
            found
        }
    };

    let redirect_url = {
        let found = pick_str(
            obj,
            &[
                "redirect",
                "redirect_url",
                "success_action_redirect",
                "finalize_url",
                "callback_url",
                "complete_url",
            ],
        );
        if !found.is_empty() {
            Some(found)
        } else {
            let from_fields = pick_str(
                fields_obj,
                &["success_action_redirect", "redirect", "redirect_url"],
            );
            (!from_fields.is_empty()).then_some(from_fields)
        }
    };

    let mut form_fields: Vec<(String, String)> = Vec::new();
    let mut inserted_lower: HashSet<String> = HashSet::new();
    let mut push_field = |name: &str, val: String| {
        if !val.is_empty() && inserted_lower.insert(name.to_ascii_lowercase()) {
            form_fields.push((name.to_string(), val));
        }
    };

    // Exact field names and order matching live Chatwork Web `index.js`:
    // `key`, `acl`, `policy`, `x-amz-algorithm`, `x-amz-date`, `x-amz-credential`,
    // `x-amz-signature`, `Content-Type`, `Content-Disposition`,
    // `x-amz-server-side-encryption`, optional `x-amz-security-token`.
    push_field("key", key);
    let acl = pick_str(fields_obj, &["acl"]);
    if !acl.is_empty() {
        push_field("acl", acl);
    }
    push_field("policy", policy);

    let algo = pick_str(
        fields_obj,
        &["x-amz-algorithm", "X-Amz-Algorithm", "algorithm"],
    );
    if !algo.is_empty() {
        push_field("x-amz-algorithm", algo);
    }
    let amz_date = pick_str(fields_obj, &["x-amz-date", "X-Amz-Date", "date"]);
    if !amz_date.is_empty() {
        push_field("x-amz-date", amz_date);
    }
    let credential = pick_str(
        fields_obj,
        &["x-amz-credential", "X-Amz-Credential", "credential"],
    );
    if !credential.is_empty() {
        push_field("x-amz-credential", credential);
    }
    push_field("x-amz-signature", signature);

    let content_type = {
        let ct = pick_str(fields_obj, &["Content-Type", "content-type"]);
        if ct.is_empty() {
            "application/octet-stream".to_string()
        } else {
            ct
        }
    };
    push_field("Content-Type", content_type);

    let content_disp = {
        let cd = pick_str(
            fields_obj,
            &["Content-Disposition", "content-disposition", "disposition"],
        );
        if cd.is_empty() {
            let safe_fn = filename.replace(['"', '\\', '\r', '\n'], "_");
            format!("attachment; filename=\"{safe_fn}\"")
        } else {
            cd
        }
    };
    push_field("Content-Disposition", content_disp);

    let sse = {
        let s = pick_str(
            fields_obj,
            &[
                "x-amz-server-side-encryption",
                "X-Amz-Server-Side-Encryption",
            ],
        );
        if s.is_empty() {
            "AES256".to_string()
        } else {
            s
        }
    };
    push_field("x-amz-server-side-encryption", sse);

    let sec_token = pick_str(
        fields_obj,
        &[
            "x-amz-security-token",
            "X-Amz-Security-Token",
            "auth_token",
            "security_token",
        ],
    );
    if !sec_token.is_empty() {
        push_field("x-amz-security-token", sec_token);
    }

    // ONLY forward explicitly allowlisted AWS S3 POST policy fields — NEVER forward raw
    // Chatwork response metadata (`uri`, `algorithm`, `date`, `credential`, `disposition`,
    // `auth_token`, `key` index, `redirect`, etc.) or AWS S3 rejects the POST with 403!
    for (k, v) in fields_obj {
        let kl = k.to_ascii_lowercase();
        let is_s3_extra = matches!(
            kl.as_str(),
            "success_action_status" | "success_action_redirect" | "cache-control" | "expires"
        ) || kl.starts_with("x-amz-meta-");
        if !is_s3_extra {
            continue;
        }
        let val = value_to_string(v);
        if !val.is_empty() {
            push_field(k, val);
        }
    }

    Some(S3UploadInfo {
        upload_url,
        form_fields,
        redirect_url,
    })
}

fn is_safe_gateway_endpoint_stem(stem: &str) -> bool {
    !stem.is_empty()
        && stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn parse_s3_finalize_target(
    redirect_url: &str,
    room_id: u64,
    filename: &str,
) -> S3FinalizeTarget {
    let trimmed = redirect_url.trim();
    // Matches `pc(e)` in live Chatwork Web `index.js`: supports full URLs, `/gateway.php?...`,
    // `?cmd=...`, AND bare query strings `cmd=upload_file_done&file_id=...` without leading `?`.
    let parsed_url = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        url::Url::parse(trimmed).ok()
    } else if trimmed.starts_with('/') {
        url::Url::parse(&format!("https://www.chatwork.com{trimmed}")).ok()
    } else if trimmed.starts_with('?') {
        url::Url::parse(&format!("https://www.chatwork.com/gateway.php{trimmed}")).ok()
    } else if !trimmed.is_empty() && !trimmed.contains('?') && trimmed.contains('=') {
        url::Url::parse(&format!("https://www.chatwork.com/gateway.php?{trimmed}")).ok()
    } else if !trimmed.is_empty() {
        url::Url::parse(&format!("https://www.chatwork.com/{trimmed}")).ok()
    } else {
        None
    };

    let mut endpoint = "upload_file_complete.php".to_string();
    let mut query: Vec<(String, String)> = Vec::new();
    let mut with_message: Option<String> = None;
    let mut file_id: Option<u64> = None;

    if let Some(u) = parsed_url {
        let mut cmd_name: Option<String> = None;
        for (k, v) in u.query_pairs() {
            let ks = k.into_owned();
            let vs = v.into_owned();
            if ks == "cmd" && !vs.is_empty() {
                cmd_name = Some(vs);
                continue;
            }
            if ks == "with_message" {
                with_message = Some(vs);
                continue;
            }
            if ks == "filename" {
                continue;
            }
            if matches!(ks.as_str(), "myid" | "_v" | "_av" | "ln" | "_t") {
                continue;
            }
            if ks == "file_id" {
                if let Ok(fid) = vs.parse::<u64>() {
                    if fid > 0 {
                        file_id = Some(fid);
                    }
                }
            }
            query.push((ks, vs));
        }

        if let Some(cmd) = cmd_name {
            let clean_cmd = cmd.trim_end_matches(".php");
            if is_safe_gateway_endpoint_stem(clean_cmd) {
                endpoint = format!("{clean_cmd}.php");
            }
        } else if let Some(seg) = u.path().rsplit('/').next() {
            if let Some(stem) = seg.strip_suffix(".php") {
                if seg != "gateway.php" && is_safe_gateway_endpoint_stem(stem) {
                    endpoint = format!("{stem}.php");
                }
            }
        }
    }

    if !query.iter().any(|(k, _)| k == "room_id") {
        query.push(("room_id".to_string(), room_id.to_string()));
    }
    query.push(("filename".to_string(), filename.to_string()));

    S3FinalizeTarget {
        endpoint,
        query,
        with_message,
        file_id,
    }
}

fn temp_part_path(dest: &Path) -> std::path::PathBuf {
    let mut os = dest.as_os_str().to_os_string();
    let suffix = format!(
        ".part.{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    os.push(suffix);
    std::path::PathBuf::from(os)
}

/// Parse an uploaded `FileAttachment` from `/gateway/upload_file.php` response JSON.
pub fn parse_uploaded_file(
    raw: &Value,
    room_id: u64,
    my_id: u64,
    fallback_filename: &str,
    fallback_size: u64,
    base_url: &str,
) -> FileAttachment {
    let parsed = parse_files(raw, room_id, base_url, None);
    if let Some(first) = parsed.into_iter().next() {
        return first;
    }

    let result = raw.get("result").unwrap_or(raw);
    let obj = result
        .get("file")
        .and_then(Value::as_object)
        .or_else(|| result.as_object());

    let file_id = obj
        .and_then(|o| pick_u64(o, &["file_id", "fid", "id"]))
        .unwrap_or(0);
    let message_id = obj
        .map(|o| pick_str(o, &["message_id", "chat_id", "mid"]))
        .filter(|s| !s.is_empty() && s != "0");
    let filename = obj
        .map(|o| pick_str(o, &["filename", "file_name", "name", "fn"]))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_filename.to_string());
    let download_url = if file_id > 0 {
        build_download_url(base_url, file_id)
    } else {
        String::new()
    };

    FileAttachment {
        file_id,
        room_id,
        message_id,
        account_id: my_id,
        uploader_name: String::new(),
        filename: filename.clone(),
        mime_type: guess_mime_type(&filename).to_string(),
        filesize: fallback_size,
        upload_time: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0),
        download_url,
        preview_url: String::new(),
        thumbnail_url: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_download_urls_dedups_and_filters_untrusted_hosts() {
        let file = FileAttachment {
            file_id: 42,
            room_id: 5001,
            filename: "report.pdf".into(),
            download_url: "https://evil.example/steal.pdf".into(),
            preview_url: "https://appdata.chatwork.com/preview/42.pdf".into(),
            ..Default::default()
        };

        let urls = candidate_download_urls("https://www.chatwork.com", &file);
        assert_eq!(
            urls,
            vec![
                "https://www.chatwork.com/gateway/download_file.php?file_id=42&bin=1",
                "https://appdata.chatwork.com/preview/42.pdf",
            ]
        );
    }

    #[test]
    fn guess_mime_type_handles_common_extensions() {
        assert_eq!(guess_mime_type("screenshot.PNG"), "image/png");
        assert_eq!(
            guess_mime_type("spec.docx"),
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        );
        assert_eq!(
            guess_mime_type("budget.xlsx"),
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
        );
        assert_eq!(guess_mime_type("unknown.bin"), "application/octet-stream");
    }

    #[test]
    fn parse_uploaded_file_handles_scalar_and_file_dat_responses() {
        let simple = json!({
            "status": { "success": true },
            "result": { "file_id": "888", "message_id": "99999" }
        });
        let parsed = parse_uploaded_file(
            &simple,
            5001,
            1001,
            "paste.png",
            4096,
            "https://www.chatwork.com",
        );
        assert_eq!(parsed.file_id, 888);
        assert_eq!(parsed.message_id.as_deref(), Some("99999"));
        assert_eq!(parsed.filename, "paste.png");
        assert_eq!(parsed.filesize, 4096);
        assert_eq!(
            parsed.download_url,
            "https://www.chatwork.com/gateway/download_file.php?file_id=888&bin=1"
        );
    }

    #[tokio::test]
    async fn download_guards_reject_untrusted_urls_and_oversized_attachments() {
        let bundle = crate::session::SessionBundle::new(
            "https://www.chatwork.com",
            1001,
            "tok_12345678",
            "en",
            Vec::new(),
        );
        let client = ChatworkClient::from_session(&bundle).unwrap();

        let untrusted = client
            .download_file_bytes(
                "https://evil.example/file.png",
                MAX_MEDIA_PREVIEW_BYTES,
                true,
            )
            .await;
        assert!(matches!(untrusted, Err(ApiError::InvalidInput(_))));

        let oversized_file = FileAttachment {
            file_id: 9,
            room_id: 5001,
            filename: "huge.txt".into(),
            filesize: MAX_TEXT_PREVIEW_BYTES + 1,
            ..Default::default()
        };
        let too_big = client
            .download_attachment_bytes(&oversized_file, MAX_TEXT_PREVIEW_BYTES, false)
            .await;
        assert!(matches!(
            too_big,
            Err(ApiError::FileTooLarge { size, limit })
                if size == MAX_TEXT_PREVIEW_BYTES + 1 && limit == MAX_TEXT_PREVIEW_BYTES
        ));
    }

    #[test]
    fn s3_sigv4_upload_info_finalize_target_and_delete_file_match_live_chatwork() {
        let pdata = build_s3_upload_info_pdata("spec.pdf", 12345, "Please check");
        assert_eq!(
            pdata,
            json!({
                "list": [{
                    "key": 0,
                    "name": "spec.pdf",
                    "size": 12345,
                    "message": "Please check",
                }],
                "noredirect": true,
                "region": "tokyo",
            })
        );

        let info_resp = json!({
            "status": { "success": true },
            "result": {
                "upload_info": [{
                    "upload_url": "https://tky-chat-work-appdata.s3.amazonaws.com",
                    "key": "uploads/5001/abc",
                    "acl": "private",
                    "policy": "eyJleHBpcmF0aW9uIjoiIn0=",
                    "x-amz-algorithm": "AWS4-HMAC-SHA256",
                    "x-amz-date": "20261217T080000Z",
                    "x-amz-credential": "AKIA.../ap-northeast-1/s3/aws4_request",
                    "x-amz-signature": "deadbeef",
                    "x-amz-security-token": "sec-tok",
                    "redirect": "/gateway.php?cmd=upload_file_done&room_id=5001&file_key=abc&myid=1001"
                }]
            }
        });
        let parsed = parse_s3_upload_info(&info_resp, "spec.pdf").unwrap();
        assert_eq!(parsed.upload_url, DEFAULT_S3_UPLOAD_URL);
        assert!(is_trusted_s3_upload_url(&parsed.upload_url));
        assert!(!is_trusted_s3_upload_url("https://evil.example/upload"));
        assert!(parsed.form_fields.iter().any(|(k, v)| k == "key" && v == "uploads/5001/abc"));
        assert!(parsed
            .form_fields
            .iter()
            .any(|(k, v)| k == "x-amz-server-side-encryption" && v == "AES256"));
        assert!(parsed
            .form_fields
            .iter()
            .any(|(k, v)| k == "Content-Type" && v == "application/octet-stream"));
        assert!(parsed
            .form_fields
            .iter()
            .any(|(k, v)| k == "x-amz-security-token" && v == "sec-tok"));

        let finalize = parse_s3_finalize_target(
            parsed.redirect_url.as_deref().unwrap(),
            5001,
            "spec.pdf",
        );
        assert_eq!(finalize.endpoint, "upload_file_done.php");
        assert!(finalize.query.iter().any(|(k, v)| k == "room_id" && v == "5001"));
        assert!(finalize.query.iter().any(|(k, v)| k == "file_key" && v == "abc"));
        assert!(finalize.query.iter().any(|(k, v)| k == "filename" && v == "spec.pdf"));
        assert!(!finalize.query.iter().any(|(k, _)| k == "myid" || k == "cmd"));

        // Path-traversal / non-ASCII-identifier cmd or path segments must fall back safely.
        let trav_cmd = parse_s3_finalize_target(
            "/gateway.php?cmd=../admin/evil&room_id=5001",
            5001,
            "spec.pdf",
        );
        assert_eq!(trav_cmd.endpoint, "upload_file_complete.php");
        let trav_seg =
            parse_s3_finalize_target("/gateway/foo..bar.php?room_id=5001", 5001, "spec.pdf");
        assert_eq!(trav_seg.endpoint, "upload_file_complete.php");
        let good_seg = parse_s3_finalize_target(
            "https://www.chatwork.com/gateway/upload_file_done-v2.php?room_id=5001",
            5001,
            "spec.pdf",
        );
        assert_eq!(good_seg.endpoint, "upload_file_done-v2.php");

        assert_eq!(build_delete_file_pdata(777), json!({ "f": [777] }));
    }

    #[test]
    fn s3_sigv4_matches_exact_live_chatwork_web_short_keys_and_bare_redirect() {
        // Exact live Chatwork Web `get_upload_file_info_sig_v4.php` response shape from `index.js`:
        // `key` is batch index `0`, S3 object key is `uri`, and SigV4 fields use short names
        // (`algorithm`, `date`, `credential`, `signature`, `disposition`, `auth_token`).
        let live_resp = json!({
            "status": { "success": true },
            "result": {
                "upload_info": [{
                    "key": 0,
                    "uri": "2026/12/room5001/99887766_obj",
                    "acl": "private",
                    "policy": "eyJleHBpcmF0aW9uIjoiMjAyNi0xMi0xOFQxMjowMDowMFoifQ==",
                    "algorithm": "AWS4-HMAC-SHA256",
                    "date": "20261218T080000Z",
                    "credential": "ASIAEXAMPLE/20261218/ap-northeast-1/s3/aws4_request",
                    "signature": "0123456789abcdef",
                    "disposition": "attachment; filename*=UTF-8''bao%20cao.pdf",
                    "auth_token": "IQoJb3JpZ2luX2VjE...",
                    "redirect": "cmd=complete_upload_file&room_id=5001&file_id=99887766&with_message=Please%20review&_t=stale"
                }]
            }
        });

        let parsed = parse_s3_upload_info(&live_resp, "bao cao.pdf").unwrap();
        assert_eq!(parsed.upload_url, DEFAULT_S3_UPLOAD_URL);

        // Verify EXACT 11 S3 multipart fields in live Chatwork Web order, with ZERO bogus raw keys!
        let field_names: Vec<&str> = parsed.form_fields.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            field_names,
            vec![
                "key",
                "acl",
                "policy",
                "x-amz-algorithm",
                "x-amz-date",
                "x-amz-credential",
                "x-amz-signature",
                "Content-Type",
                "Content-Disposition",
                "x-amz-server-side-encryption",
                "x-amz-security-token",
            ]
        );
        assert_eq!(
            parsed.form_fields[0],
            ("key".into(), "2026/12/room5001/99887766_obj".into())
        );
        assert_eq!(
            parsed.form_fields[3],
            ("x-amz-algorithm".into(), "AWS4-HMAC-SHA256".into())
        );
        assert_eq!(
            parsed.form_fields[4],
            ("x-amz-date".into(), "20261218T080000Z".into())
        );
        assert_eq!(
            parsed.form_fields[5],
            (
                "x-amz-credential".into(),
                "ASIAEXAMPLE/20261218/ap-northeast-1/s3/aws4_request".into()
            )
        );
        assert_eq!(
            parsed.form_fields[6],
            ("x-amz-signature".into(), "0123456789abcdef".into())
        );
        assert_eq!(
            parsed.form_fields[8],
            (
                "Content-Disposition".into(),
                "attachment; filename*=UTF-8''bao%20cao.pdf".into()
            )
        );
        assert_eq!(
            parsed.form_fields[10],
            ("x-amz-security-token".into(), "IQoJb3JpZ2luX2VjE...".into())
        );

        // Bare batch index `key: 0` WITHOUT `uri` MUST return None (never upload to key "0").
        let bad_resp = json!({
            "result": {
                "upload_info": [{
                    "key": 0,
                    "policy": "abc",
                    "signature": "def"
                }]
            }
        });
        assert!(parse_s3_upload_info(&bad_resp, "bad.txt").is_none());

        // Verify bare-query redirect string (no leading `?` or `/`) parses `cmd`, `file_id`,
        // extracts `with_message` for `pdata`, and strips `cmd`/`with_message`/`_t` from query!
        let finalize = parse_s3_finalize_target(
            parsed.redirect_url.as_deref().unwrap(),
            5001,
            "bao cao.pdf",
        );
        assert_eq!(finalize.endpoint, "complete_upload_file.php");
        assert_eq!(finalize.file_id, Some(99887766));
        assert_eq!(finalize.with_message.as_deref(), Some("Please review"));
        assert!(finalize.query.iter().any(|(k, v)| k == "room_id" && v == "5001"));
        assert!(finalize.query.iter().any(|(k, v)| k == "file_id" && v == "99887766"));
        assert!(finalize.query.iter().any(|(k, v)| k == "filename" && v == "bao cao.pdf"));
        assert!(!finalize
            .query
            .iter()
            .any(|(k, _)| matches!(k.as_str(), "cmd" | "with_message" | "_t")));
    }

    #[test]
    fn build_preview_url_formats_chatwork_preview_endpoint_cleanly() {
        assert_eq!(
            build_preview_url("https://www.chatwork.com", 42),
            "https://www.chatwork.com/gateway/preview_file.php?bin=1&preview=1&file_id=42"
        );
        assert_eq!(
            build_preview_url("https://www.chatwork.com/", 987654),
            "https://www.chatwork.com/gateway/preview_file.php?bin=1&preview=1&file_id=987654"
        );
    }
}
