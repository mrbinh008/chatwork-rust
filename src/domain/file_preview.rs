//! Native Rust file manager classification, filtering, and in-app preview extractors
//! (100% parity with `src/files.js` & `src/file-preview.js`).
//!
//! Supported previews & strict size/security limits:
//! - Text / Code / CSV / JSON / Markdown: up to 2 MiB
//! - DOCX paragraphs (via `zip` + `quick-xml`, max 2,000 paragraphs): up to 25 MiB
//! - PPTX slides (via `zip` + `quick-xml`, max 50 slides sorted numerically): up to 25 MiB
//! - XLSX worksheets (via `zip` + `quick-xml`, max 200 rows x 50 cols per sheet): up to 25 MiB
//! - Images & PDF & Video: up to 64 MiB (validates `%PDF-` header within first 1 KiB)

use crate::domain::mention::normalize_search;
use quick_xml::events::Event;
use quick_xml::Reader as XmlReader;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use zip::ZipArchive;

pub const MIB: u64 = 1024 * 1024;
pub const MAX_TEXT_PREVIEW_BYTES: u64 = 2 * MIB;
pub const MAX_OFFICE_PREVIEW_BYTES: u64 = 25 * MIB;
pub const MAX_MEDIA_PDF_PREVIEW_BYTES: u64 = 64 * MIB;
pub const MAX_ZIP_ENTRY_BYTES: u64 = 4 * MIB;
pub const MAX_ZIP_ENTRIES: usize = 10_000;
pub const MAX_DOCX_PARAGRAPHS: usize = 2_000;
pub const MAX_PPTX_SLIDES: usize = 50;
pub const MAX_XLSX_ROWS: usize = 200;
pub const MAX_XLSX_COLS: usize = 50;

/// File category matching `src/files.js`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileCategory {
    Image,
    Document,
    Video,
    #[default]
    Other,
}

/// Filter chip selection in the THK File Manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileCategoryFilter {
    #[default]
    All,
    Image,
    Document,
    Video,
    Other,
}

impl FileCategoryFilter {
    pub const ALL: [FileCategoryFilter; 5] = [
        FileCategoryFilter::All,
        FileCategoryFilter::Image,
        FileCategoryFilter::Document,
        FileCategoryFilter::Video,
        FileCategoryFilter::Other,
    ];

    pub fn matches(self, category: FileCategory) -> bool {
        match self {
            Self::All => true,
            Self::Image => category == FileCategory::Image,
            Self::Document => category == FileCategory::Document,
            Self::Video => category == FileCategory::Video,
            Self::Other => category == FileCategory::Other,
        }
    }
}

/// Counts of files per category for File Manager filter chips.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryCounts {
    pub all: usize,
    pub image: usize,
    pub document: usize,
    pub video: usize,
    pub other: usize,
}

/// Specific preview handler type matching `src/file-preview.js`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreviewKind {
    Image,
    Video,
    Pdf,
    Docx,
    Xlsx,
    Pptx,
    Text,
    Unsupported,
}

impl PreviewKind {
    /// Maximum allowed file size in bytes for in-app preview.
    pub fn max_bytes(self) -> u64 {
        match self {
            Self::Text => MAX_TEXT_PREVIEW_BYTES,
            Self::Docx | Self::Xlsx | Self::Pptx => MAX_OFFICE_PREVIEW_BYTES,
            Self::Image | Self::Video | Self::Pdf => MAX_MEDIA_PDF_PREVIEW_BYTES,
            Self::Unsupported => 0,
        }
    }
}

/// Lightweight file metadata entry for filtering and display.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FileMetadata {
    pub file_id: u64,
    pub name: String,
    pub mime: String,
    pub category: FileCategory,
    pub size: u64,
    pub uploader_id: u64,
    pub uploader_name: String,
    pub uploaded_at: i64,
    pub download_url: String,
    pub preview_url: String,
    pub thumbnail_url: String,
}

/// Extracted PowerPoint slide content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PptxSlide {
    /// 1-based display slide number.
    pub index: usize,
    pub text: String,
}

/// Extracted Excel worksheet table (bounded to 200 rows x 50 cols).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XlsxSheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub truncated_rows: bool,
    pub truncated_cols: bool,
}

impl XlsxSheet {
    pub fn is_truncated(&self) -> bool {
        self.truncated_rows || self.truncated_cols
    }
}

/// Decoded in-app preview payload produced by the pure-Rust extractor engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PreviewData {
    Text {
        content: String,
        language_hint: Option<String>,
        line_count: usize,
    },
    Docx {
        paragraphs: Vec<String>,
        truncated: bool,
    },
    Pptx {
        slides: Vec<PptxSlide>,
        truncated: bool,
    },
    Xlsx {
        sheets: Vec<XlsxSheet>,
    },
    Image {
        bytes: Vec<u8>,
        mime: String,
        width: Option<u32>,
        height: Option<u32>,
    },
    Pdf {
        size: u64,
    },
    Video {
        size: u64,
        mime: String,
    },
}

/// Errors encountered while validating or extracting a file preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PreviewError {
    TooLarge { size: u64, limit: u64 },
    UnsupportedFormat,
    InvalidArchive(String),
    InvalidXml(String),
    InvalidPdf,
    SecurityRejected(String),
    ParseError(String),
}

impl std::fmt::Display for PreviewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { size, limit } => write!(
                f,
                "File quá lớn để xem trước trong app ({} > giới hạn {}). Vui lòng tải xuống để mở.",
                format_file_size(*size),
                format_file_size(*limit)
            ),
            Self::UnsupportedFormat => write!(
                f,
                "Chưa hỗ trợ xem trước định dạng này. Bạn có thể tải file để mở."
            ),
            Self::InvalidArchive(msg) => write!(f, "File lưu trữ không hợp lệ: {msg}"),
            Self::InvalidXml(msg) => write!(f, "Không thể phân tích nội dung XML: {msg}"),
            Self::InvalidPdf => write!(f, "File PDF không hợp lệ (thiếu chữ ký %PDF-)."),
            Self::SecurityRejected(msg) => write!(f, "Bị từ chối vì lý do bảo mật: {msg}"),
            Self::ParseError(msg) => write!(f, "Không thể đọc nội dung file: {msg}"),
        }
    }
}

impl std::error::Error for PreviewError {}

/// Extract lowercased file extension without leading dot (empty string if none).
pub fn file_extension(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match base.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < base.len() => base[dot + 1..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// Classify a file into `Image | Document | Video | Other` (1:1 parity with `src/files.js`).
pub fn classify_file(name: &str, mime: &str) -> FileCategory {
    let mime_lower = mime.trim().to_ascii_lowercase();
    if mime_lower.starts_with("image/") {
        return FileCategory::Image;
    }
    if mime_lower.starts_with("video/") {
        return FileCategory::Video;
    }
    if mime_lower.starts_with("text/")
        || mime_lower == "application/pdf"
        || mime_lower == "application/msword"
        || mime_lower.starts_with("application/vnd.openxmlformats")
        || mime_lower.starts_with("application/vnd.ms-")
        || mime_lower.starts_with("application/vnd.oasis")
    {
        return FileCategory::Document;
    }

    match file_extension(name).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "heic" | "heif" | "bmp" | "tif"
        | "tiff" | "svg" | "ico" => FileCategory::Image,
        "mp4" | "m4v" | "mov" | "avi" | "mkv" | "webm" | "wmv" | "flv" | "mpeg" | "mpg"
        | "3gp" | "ts" => FileCategory::Video,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "csv" | "md"
        | "rtf" | "odt" | "ods" | "odp" | "pages" | "numbers" | "key" => FileCategory::Document,
        _ => FileCategory::Other,
    }
}

/// Determine the preview extractor kind for a file (1:1 parity with `src/file-preview.js`).
pub fn detect_preview_kind(name: &str, mime: &str) -> PreviewKind {
    let ext = file_extension(name);
    let category = classify_file(name, mime);
    let mime_lower = mime.trim().to_ascii_lowercase();

    if category == FileCategory::Image {
        return PreviewKind::Image;
    }
    if category == FileCategory::Video {
        return PreviewKind::Video;
    }
    if ext == "pdf" || mime_lower == "application/pdf" {
        return PreviewKind::Pdf;
    }
    match ext.as_str() {
        "docx" => return PreviewKind::Docx,
        "xlsx" => return PreviewKind::Xlsx,
        "pptx" => return PreviewKind::Pptx,
        "txt" | "md" | "csv" | "json" | "log" | "xml" | "yaml" | "yml" | "htm" | "html"
        | "css" | "js" | "ts" | "jsx" | "tsx" | "rs" | "py" | "sql" | "ini" | "toml" | "sh"
        | "ps1" | "go" | "java" | "kt" | "swift" | "c" | "cpp" | "h" | "hpp" | "env" | "conf" => {
            return PreviewKind::Text;
        }
        _ => {}
    }
    if mime_lower.starts_with("text/") {
        return PreviewKind::Text;
    }
    PreviewKind::Unsupported
}

/// Validate file size against the per-format in-app preview limit.
pub fn check_size_limit(kind: PreviewKind, size: u64) -> Result<(), PreviewError> {
    if kind == PreviewKind::Unsupported {
        return Err(PreviewError::UnsupportedFormat);
    }
    let limit = kind.max_bytes();
    if size > limit {
        return Err(PreviewError::TooLarge { size, limit });
    }
    Ok(())
}

/// Check whether a file matches the selected category chip and accent-insensitive query
/// against filename + uploader name (1:1 parity with `filterFiles` in `src/files.js`).
pub fn matches_file_filter(
    name: &str,
    uploader_name: &str,
    category: FileCategory,
    filter: FileCategoryFilter,
    query: &str,
) -> bool {
    if !filter.matches(category) {
        return false;
    }
    let norm_query = normalize_search(query.trim());
    if norm_query.is_empty() {
        return true;
    }
    let haystack = normalize_search(&format!("{name} {uploader_name}"));
    norm_query
        .split_whitespace()
        .all(|token| haystack.contains(token))
}

/// Filter a slice of `FileMetadata` by category chip and accent-insensitive query.
pub fn filter_files<'a>(
    files: &'a [FileMetadata],
    filter: FileCategoryFilter,
    query: &str,
) -> Vec<&'a FileMetadata> {
    files
        .iter()
        .filter(|f| matches_file_filter(&f.name, &f.uploader_name, f.category, filter, query))
        .collect()
}

/// Compute counts for all 5 File Manager category chips.
pub fn count_categories(files: &[FileMetadata]) -> CategoryCounts {
    let mut counts = CategoryCounts {
        all: files.len(),
        ..Default::default()
    };
    for file in files {
        match file.category {
            FileCategory::Image => counts.image += 1,
            FileCategory::Document => counts.document += 1,
            FileCategory::Video => counts.video += 1,
            FileCategory::Other => counts.other += 1,
        }
    }
    counts
}

/// Format byte sizes cleanly (`B`, `KB`, `MB`, `GB`), matching `sizeLabel` in `src/files.js`.
pub fn format_file_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB_F: f64 = 1024.0 * 1024.0;
    const GIB_F: f64 = 1024.0 * 1024.0 * 1024.0;

    if bytes == 0 {
        return "0 B".to_string();
    }
    let b = bytes as f64;
    if b >= GIB_F {
        format!("{:.1} GB", (b / GIB_F * 10.0).round() / 10.0)
    } else if b >= MIB_F {
        format!("{:.1} MB", (b / MIB_F * 10.0).round() / 10.0)
    } else if b >= KIB {
        format!("{:.1} KB", (b / KIB * 10.0).round() / 10.0)
    } else {
        format!("{bytes} B")
    }
}

/// Verify that a file download/preview URL belongs to a trusted Chatwork / KDDI host
/// without embedded credentials (1:1 parity with `trustedUrl` in `src/files.js`).
pub fn is_trusted_chatwork_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    if !matches!(parsed.scheme(), "https" | "http") {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host_lower = host.to_ascii_lowercase();
    ["chatwork.com", "kcw.kddi.ne.jp", "kcw.kddi.com"]
        .iter()
        .any(|domain| host_lower == *domain || host_lower.ends_with(&format!(".{domain}")))
}

/// Dispatch native in-app preview extraction for `bytes` according to `filename` and `mime`.
pub fn extract_preview(
    filename: &str,
    mime: &str,
    bytes: &[u8],
) -> Result<PreviewData, PreviewError> {
    let kind = detect_preview_kind(filename, mime);
    check_size_limit(kind, bytes.len() as u64)?;
    match kind {
        PreviewKind::Text => extract_text(filename, bytes),
        PreviewKind::Docx => extract_docx(bytes),
        PreviewKind::Pptx => extract_pptx(bytes),
        PreviewKind::Xlsx => extract_xlsx(bytes),
        PreviewKind::Image => extract_image(filename, mime, bytes),
        PreviewKind::Pdf => validate_pdf(bytes),
        PreviewKind::Video => Ok(PreviewData::Video {
            size: bytes.len() as u64,
            mime: if mime.trim().is_empty() {
                "video/mp4".to_string()
            } else {
                mime.trim().to_string()
            },
        }),
        PreviewKind::Unsupported => Err(PreviewError::UnsupportedFormat),
    }
}

/// Decode plain text / source code preview (bounded to 2 MiB).
pub fn extract_text(filename: &str, bytes: &[u8]) -> Result<PreviewData, PreviewError> {
    check_size_limit(PreviewKind::Text, bytes.len() as u64)?;
    let raw = String::from_utf8_lossy(bytes);
    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let content = stripped.replace("\r\n", "\n");
    let line_count = if content.is_empty() {
        0
    } else {
        content.lines().count()
    };
    let ext = file_extension(filename);
    let language_hint = if ext.is_empty() { None } else { Some(ext) };
    Ok(PreviewData::Text {
        content,
        language_hint,
        line_count,
    })
}

/// Extract paragraphs from a DOCX archive (`word/document.xml`) using `zip` + `quick-xml`
/// (bounded to 25 MiB archive, 4 MiB XML entry, 2,000 paragraphs).
pub fn extract_docx(bytes: &[u8]) -> Result<PreviewData, PreviewError> {
    check_size_limit(PreviewKind::Docx, bytes.len() as u64)?;
    let mut archive = open_bounded_zip(bytes)?;
    let xml = read_bounded_zip_entry(&mut archive, "word/document.xml", MAX_ZIP_ENTRY_BYTES)?;
    reject_doctype(&xml)?;
    let (paragraphs, truncated) = extract_ooxml_paragraphs(&xml, MAX_DOCX_PARAGRAPHS)?;
    Ok(PreviewData::Docx {
        paragraphs,
        truncated,
    })
}

/// Extract slides from a PPTX archive (`ppt/slides/slideN.xml`) using `zip` + `quick-xml`
/// (bounded to 25 MiB archive, 4 MiB per slide XML, up to 50 numerically sorted slides).
pub fn extract_pptx(bytes: &[u8]) -> Result<PreviewData, PreviewError> {
    check_size_limit(PreviewKind::Pptx, bytes.len() as u64)?;
    let mut archive = open_bounded_zip(bytes)?;

    let mut slide_entries: Vec<(u32, String)> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index_raw(i) {
            let name = entry.name().to_string();
            if let Some(num) = parse_pptx_slide_number(&name) {
                slide_entries.push((num, name));
            }
        }
    }
    slide_entries.sort_by_key(|(num, _)| *num);

    let truncated = slide_entries.len() > MAX_PPTX_SLIDES;
    let mut slides = Vec::with_capacity(slide_entries.len().min(MAX_PPTX_SLIDES));

    for (idx, (_, entry_name)) in slide_entries.into_iter().take(MAX_PPTX_SLIDES).enumerate() {
        let xml = read_bounded_zip_entry(&mut archive, &entry_name, MAX_ZIP_ENTRY_BYTES)?;
        reject_doctype(&xml)?;
        let (paragraphs, _) = extract_ooxml_paragraphs(&xml, MAX_DOCX_PARAGRAPHS)?;
        slides.push(PptxSlide {
            index: idx + 1,
            text: paragraphs.join("\n"),
        });
    }

    Ok(PreviewData::Pptx { slides, truncated })
}

/// Extract worksheets from an XLSX workbook using `zip` + `quick-xml`
/// (1:1 port of `src/file-preview.js` lines 131-158: bounded to 25 MiB archive,
/// 4 MiB per XML entry, `<!DOCTYPE` rejected, up to 200 rows x 50 columns per worksheet).
pub fn extract_xlsx(bytes: &[u8]) -> Result<PreviewData, PreviewError> {
    check_size_limit(PreviewKind::Xlsx, bytes.len() as u64)?;
    let mut archive = open_bounded_zip(bytes)?;

    let workbook_xml = read_bounded_zip_entry(&mut archive, "xl/workbook.xml", MAX_ZIP_ENTRY_BYTES)?;
    reject_doctype(&workbook_xml)?;

    let rels_xml =
        read_bounded_zip_entry(&mut archive, "xl/_rels/workbook.xml.rels", MAX_ZIP_ENTRY_BYTES)?;
    reject_doctype(&rels_xml)?;

    let shared_strings =
        match read_bounded_zip_entry(&mut archive, "xl/sharedStrings.xml", MAX_ZIP_ENTRY_BYTES) {
            Ok(xml) => {
                reject_doctype(&xml)?;
                parse_xlsx_shared_strings(&xml)?
            }
            Err(PreviewError::InvalidArchive(_)) => Vec::new(),
            Err(err) => return Err(err),
        };

    let rels = parse_xlsx_relationships(&rels_xml)?;
    let sheet_defs = parse_xlsx_sheet_defs(&workbook_xml, &rels)?;
    let mut sheets = Vec::with_capacity(sheet_defs.len());

    for (name, target) in sheet_defs {
        let entry_path = resolve_xlsx_worksheet_path(&target)?;
        let sheet_xml = read_bounded_zip_entry(&mut archive, &entry_path, MAX_ZIP_ENTRY_BYTES)?;
        reject_doctype(&sheet_xml)?;
        let (rows, truncated_rows, truncated_cols) =
            parse_xlsx_worksheet(&sheet_xml, &shared_strings)?;
        sheets.push(XlsxSheet {
            name,
            rows,
            truncated_rows,
            truncated_cols,
        });
    }

    Ok(PreviewData::Xlsx { sheets })
}

/// Probe image dimensions and package bytes for native Iced image display (up to 64 MiB).
pub fn extract_image(
    filename: &str,
    mime: &str,
    bytes: &[u8],
) -> Result<PreviewData, PreviewError> {
    check_size_limit(PreviewKind::Image, bytes.len() as u64)?;
    let ext = file_extension(filename);
    let resolved_mime = if mime.trim().to_ascii_lowercase().starts_with("image/") {
        mime.trim().to_string()
    } else {
        match ext.as_str() {
            "svg" => "image/svg+xml".to_string(),
            "jpg" | "jpeg" => "image/jpeg".to_string(),
            "png" => "image/png".to_string(),
            "gif" => "image/gif".to_string(),
            "webp" => "image/webp".to_string(),
            "bmp" => "image/bmp".to_string(),
            "ico" => "image/x-icon".to_string(),
            _ => format!("image/{ext}"),
        }
    };

    let (width, height) = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.into_dimensions().ok())
        .map(|(w, h)| (Some(w), Some(h)))
        .unwrap_or((None, None));

    Ok(PreviewData::Image {
        bytes: bytes.to_vec(),
        mime: resolved_mime,
        width,
        height,
    })
}

/// Validate a PDF buffer (bounded to 64 MiB and requires `%PDF-` in first 1024 bytes).
pub fn validate_pdf(bytes: &[u8]) -> Result<PreviewData, PreviewError> {
    check_size_limit(PreviewKind::Pdf, bytes.len() as u64)?;
    let header_slice = &bytes[..bytes.len().min(1024)];
    let has_magic = header_slice.windows(5).any(|w| w == b"%PDF-");
    if !has_magic {
        return Err(PreviewError::InvalidPdf);
    }
    Ok(PreviewData::Pdf {
        size: bytes.len() as u64,
    })
}

fn open_bounded_zip(bytes: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>, PreviewError> {
    let archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| PreviewError::InvalidArchive(e.to_string()))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(PreviewError::SecurityRejected(format!(
            "Archive has {} entries (max {})",
            archive.len(),
            MAX_ZIP_ENTRIES
        )));
    }
    Ok(archive)
}

fn read_bounded_zip_entry(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    entry_name: &str,
    max_bytes: u64,
) -> Result<String, PreviewError> {
    let file = archive
        .by_name(entry_name)
        .map_err(|e| PreviewError::InvalidArchive(format!("{entry_name}: {e}")))?;

    if file.size() > max_bytes {
        return Err(PreviewError::TooLarge {
            size: file.size(),
            limit: max_bytes,
        });
    }

    let mut limited = file.take(max_bytes + 1);
    let mut buf = Vec::new();
    limited
        .read_to_end(&mut buf)
        .map_err(|e| PreviewError::InvalidArchive(e.to_string()))?;

    if buf.len() as u64 > max_bytes {
        return Err(PreviewError::TooLarge {
            size: buf.len() as u64,
            limit: max_bytes,
        });
    }

    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn reject_doctype(xml: &str) -> Result<(), PreviewError> {
    if xml.to_ascii_uppercase().contains("<!DOCTYPE") {
        return Err(PreviewError::SecurityRejected(
            "DOCTYPE declarations are rejected in Office XML".to_string(),
        ));
    }
    Ok(())
}

fn parse_pptx_slide_number(entry_name: &str) -> Option<u32> {
    let rest = entry_name.strip_prefix("ppt/slides/slide")?;
    let digits = rest.strip_suffix(".xml")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u32>().ok()
}

/// Extract `<*:p>` paragraphs collecting inner `<*:t>` text nodes, `<*:tab/>`, and `<*:br/>`.
fn extract_ooxml_paragraphs(
    xml: &str,
    max_paragraphs: usize,
) -> Result<(Vec<String>, bool), PreviewError> {
    let mut reader = XmlReader::from_str(xml);
    let mut paragraphs: Vec<String> = Vec::new();
    let mut truncated = false;
    let mut p_depth: usize = 0;
    let mut in_text = false;
    let mut current_para = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                match e.local_name().as_ref() {
                    b"p" => {
                        if p_depth == 0 {
                            current_para.clear();
                        }
                        p_depth += 1;
                    }
                    b"t" if p_depth > 0 => {
                        in_text = true;
                    }
                    b"tab" if p_depth > 0 => {
                        current_para.push('\t');
                    }
                    b"br" | b"cr" if p_depth > 0 => {
                        current_para.push('\n');
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                if p_depth > 0 {
                    match e.local_name().as_ref() {
                        b"tab" => current_para.push('\t'),
                        b"br" | b"cr" => current_para.push('\n'),
                        _ => {}
                    }
                } else if e.local_name().as_ref() == b"p" {
                    if paragraphs.len() < max_paragraphs {
                        paragraphs.push(String::new());
                    } else {
                        truncated = true;
                        break;
                    }
                }
            }
            Ok(Event::Text(e)) if in_text && p_depth > 0 => {
                let decoded = e
                    .unescape()
                    .map_err(|err| PreviewError::InvalidXml(err.to_string()))?;
                current_para.push_str(&decoded);
            }
            Ok(Event::CData(e)) if in_text && p_depth > 0 => {
                current_para.push_str(&String::from_utf8_lossy(e.as_ref()));
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => {
                    in_text = false;
                }
                b"p" if p_depth > 0 => {
                    p_depth -= 1;
                    if p_depth == 0 {
                        if paragraphs.len() < max_paragraphs {
                            paragraphs.push(std::mem::take(&mut current_para));
                        } else {
                            truncated = true;
                            break;
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(err) => return Err(PreviewError::InvalidXml(err.to_string())),
            _ => {}
        }
    }

    Ok((paragraphs, truncated))
}

fn parse_xlsx_relationships(xml: &str) -> Result<HashMap<String, String>, PreviewError> {
    let mut reader = XmlReader::from_str(xml);
    let mut map = HashMap::new();

    loop {
        match reader.read_event() {
            Ok(Event::Empty(e)) | Ok(Event::Start(e))
                if e.local_name().as_ref() == b"Relationship" =>
            {
                let mut id = None;
                let mut target = None;
                let mut external = false;
                for attr in e.attributes().flatten() {
                    let val = attr
                        .unescape_value()
                        .map_err(|err| PreviewError::InvalidXml(err.to_string()))?
                        .into_owned();
                    match attr.key.local_name().as_ref() {
                        b"Id" => id = Some(val),
                        b"Target" => target = Some(val),
                        b"TargetMode" if val.eq_ignore_ascii_case("External") => external = true,
                        _ => {}
                    }
                }
                if !external {
                    if let (Some(k), Some(v)) = (id, target) {
                        map.insert(k, v);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(PreviewError::InvalidXml(err.to_string())),
            _ => {}
        }
    }

    Ok(map)
}

fn parse_xlsx_sheet_defs(
    xml: &str,
    rels: &HashMap<String, String>,
) -> Result<Vec<(String, String)>, PreviewError> {
    let mut reader = XmlReader::from_str(xml);
    let mut sheets = Vec::new();

    loop {
        match reader.read_event() {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) if e.local_name().as_ref() == b"sheet" => {
                let mut name = None;
                let mut rel_id = None;
                for attr in e.attributes().flatten() {
                    let val = attr
                        .unescape_value()
                        .map_err(|err| PreviewError::InvalidXml(err.to_string()))?
                        .into_owned();
                    match attr.key.local_name().as_ref() {
                        b"name" => name = Some(val),
                        b"id" => rel_id = Some(val),
                        _ => {}
                    }
                }
                if let (Some(sheet_name), Some(rid)) = (name, rel_id) {
                    if let Some(target) = rels.get(&rid) {
                        sheets.push((sheet_name, target.clone()));
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(PreviewError::InvalidXml(err.to_string())),
            _ => {}
        }
    }

    Ok(sheets)
}

fn resolve_xlsx_worksheet_path(target: &str) -> Result<String, PreviewError> {
    let normalized = if let Some(stripped) = target.strip_prefix('/') {
        stripped.to_string()
    } else {
        format!("xl/{}", target.trim_start_matches("./"))
    };
    let valid = normalized
        .strip_prefix("xl/worksheets/")
        .and_then(|rest| rest.strip_suffix(".xml"))
        .map(|stem| {
            !stem.is_empty()
                && stem
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                && !stem.contains("..")
        })
        .unwrap_or(false);
    if !valid {
        return Err(PreviewError::UnsupportedFormat);
    }
    Ok(normalized)
}

fn parse_xlsx_shared_strings(xml: &str) -> Result<Vec<String>, PreviewError> {
    let mut reader = XmlReader::from_str(xml);
    let mut strings = Vec::new();
    let mut in_si = false;
    let mut in_t = false;
    let mut current = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"si" => {
                    in_si = true;
                    current.clear();
                }
                b"t" if in_si => {
                    in_t = true;
                }
                _ => {}
            },
            Ok(Event::Empty(e)) if e.local_name().as_ref() == b"si" => {
                strings.push(String::new());
            }
            Ok(Event::Text(e)) if in_si && in_t => {
                let decoded = e
                    .unescape()
                    .map_err(|err| PreviewError::InvalidXml(err.to_string()))?;
                current.push_str(&decoded);
            }
            Ok(Event::CData(e)) if in_si && in_t => {
                current.push_str(&String::from_utf8_lossy(e.as_ref()));
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_t = false,
                b"si" if in_si => {
                    in_si = false;
                    strings.push(std::mem::take(&mut current));
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(err) => return Err(PreviewError::InvalidXml(err.to_string())),
            _ => {}
        }
    }

    Ok(strings)
}

fn parse_xlsx_col_index(cell_ref: &str) -> Option<usize> {
    let mut idx: usize = 0;
    let mut saw_letter = false;
    for b in cell_ref.bytes() {
        if b.is_ascii_uppercase() {
            saw_letter = true;
            idx = idx.checked_mul(26)?.checked_add((b - b'A') as usize + 1)?;
        } else {
            break;
        }
    }
    if saw_letter && idx > 0 {
        Some(idx - 1)
    } else {
        None
    }
}

fn parse_xlsx_worksheet(
    xml: &str,
    shared_strings: &[String],
) -> Result<(Vec<Vec<String>>, bool, bool), PreviewError> {
    let mut reader = XmlReader::from_str(xml);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut truncated_rows = false;
    let mut truncated_cols = false;

    let mut in_row = false;
    let mut current_row: Vec<String> = Vec::new();
    let mut in_cell = false;
    let mut cell_type = String::new();
    let mut cell_col_idx: Option<usize> = None;
    let mut in_v = false;
    let mut in_t = false;
    let mut raw_v = String::new();
    let mut inline_t = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"row" => {
                    if rows.len() >= MAX_XLSX_ROWS {
                        truncated_rows = true;
                        break;
                    }
                    in_row = true;
                    current_row.clear();
                }
                b"c" if in_row => {
                    in_cell = true;
                    cell_type.clear();
                    cell_col_idx = None;
                    raw_v.clear();
                    inline_t.clear();
                    for attr in e.attributes().flatten() {
                        let val = attr
                            .unescape_value()
                            .map_err(|err| PreviewError::InvalidXml(err.to_string()))?;
                        match attr.key.local_name().as_ref() {
                            b"r" => cell_col_idx = parse_xlsx_col_index(&val),
                            b"t" => cell_type = val.into_owned(),
                            _ => {}
                        }
                    }
                }
                b"v" if in_cell => in_v = true,
                b"t" if in_cell => in_t = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                b"row" => {
                    if rows.len() >= MAX_XLSX_ROWS {
                        truncated_rows = true;
                        break;
                    }
                    rows.push(Vec::new());
                }
                b"c" if in_row => {
                    let mut col = None;
                    for attr in e.attributes().flatten() {
                        if attr.key.local_name().as_ref() == b"r" {
                            if let Ok(val) = attr.unescape_value() {
                                col = parse_xlsx_col_index(&val);
                            }
                        }
                    }
                    let target_col = col.unwrap_or(current_row.len());
                    if target_col >= MAX_XLSX_COLS {
                        truncated_cols = true;
                    } else {
                        while current_row.len() <= target_col {
                            current_row.push(String::new());
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Text(e)) if in_cell => {
                let decoded = e
                    .unescape()
                    .map_err(|err| PreviewError::InvalidXml(err.to_string()))?;
                if in_v {
                    raw_v.push_str(&decoded);
                } else if in_t {
                    inline_t.push_str(&decoded);
                }
            }
            Ok(Event::CData(e)) if in_cell => {
                let text = String::from_utf8_lossy(e.as_ref());
                if in_v {
                    raw_v.push_str(&text);
                } else if in_t {
                    inline_t.push_str(&text);
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"v" => in_v = false,
                b"t" => in_t = false,
                b"c" if in_cell => {
                    in_cell = false;
                    in_v = false;
                    in_t = false;
                    let target_col = cell_col_idx.unwrap_or(current_row.len());
                    if target_col >= MAX_XLSX_COLS {
                        truncated_cols = true;
                    } else {
                        while current_row.len() < target_col {
                            current_row.push(String::new());
                        }
                        let text = match cell_type.as_str() {
                            "s" => raw_v
                                .trim()
                                .parse::<usize>()
                                .ok()
                                .and_then(|i| shared_strings.get(i))
                                .cloned()
                                .unwrap_or_default(),
                            "inlineStr" => std::mem::take(&mut inline_t),
                            "b" => if raw_v.trim() == "1" { "TRUE" } else { "FALSE" }.to_string(),
                            _ => std::mem::take(&mut raw_v),
                        };
                        if current_row.len() == target_col {
                            current_row.push(text);
                        } else {
                            current_row[target_col] = text;
                        }
                    }
                }
                b"row" if in_row => {
                    in_row = false;
                    rows.push(std::mem::take(&mut current_row));
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(err) => return Err(PreviewError::InvalidXml(err.to_string())),
            _ => {}
        }
    }

    Ok((rows, truncated_rows, truncated_cols))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut cursor);
            let options = SimpleFileOptions::default();
            for (name, data) in entries {
                writer.start_file(*name, options).unwrap();
                writer.write_all(data).unwrap();
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn classifies_files_and_preview_kinds_matching_js_regressions() {
        // From examples/files-regression.cjs
        assert_eq!(classify_file("PHOTO.JPG", ""), FileCategory::Image);
        assert_eq!(classify_file("report.docx", ""), FileCategory::Document);
        assert_eq!(classify_file("recording.MOV", ""), FileCategory::Video);
        assert_eq!(classify_file("backup.zip", ""), FileCategory::Other);
        assert_eq!(classify_file("stream", "video/mp4"), FileCategory::Video);

        // From examples/file-preview-regression.cjs
        assert_eq!(detect_preview_kind("a.PNG", ""), PreviewKind::Image);
        assert_eq!(detect_preview_kind("demo.mp4", ""), PreviewKind::Video);
        assert_eq!(detect_preview_kind("spec.PDF", ""), PreviewKind::Pdf);
        assert_eq!(detect_preview_kind("a.docx", ""), PreviewKind::Docx);
        assert_eq!(detect_preview_kind("a.xlsx", ""), PreviewKind::Xlsx);
        assert_eq!(detect_preview_kind("a.pptx", ""), PreviewKind::Pptx);
        assert_eq!(detect_preview_kind("sample.html", ""), PreviewKind::Text);
        assert_eq!(
            detect_preview_kind("backup.zip", ""),
            PreviewKind::Unsupported
        );
    }

    #[test]
    fn filters_accent_insensitively_and_validates_trusted_urls() {
        let files = vec![
            FileMetadata {
                file_id: 1,
                name: "Spec.pdf".into(),
                category: FileCategory::Document,
                uploader_name: "Nguyễn Văn Đức".into(),
                ..Default::default()
            },
            FileMetadata {
                file_id: 2,
                name: "clip.mp4".into(),
                category: FileCategory::Video,
                uploader_name: "Tanaka".into(),
                ..Default::default()
            },
        ];
        let matched = filter_files(&files, FileCategoryFilter::Document, "nguyen duc");
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].file_id, 1);

        assert_eq!(
            filter_files(&files, FileCategoryFilter::Video, "CLIP").len(),
            1
        );
        assert_eq!(
            filter_files(&files, FileCategoryFilter::Image, "spec").len(),
            0
        );

        assert!(is_trusted_chatwork_url(
            "https://appdata.chatwork.com/gateway/download_file.php?file_id=102"
        ));
        assert!(is_trusted_chatwork_url(
            "https://kcw.kddi.ne.jp/gateway/download_file.php?file_id=1"
        ));
        assert!(!is_trusted_chatwork_url("javascript:alert(1)"));
        assert!(!is_trusted_chatwork_url(
            "https://chatwork.com.evil.test/download"
        ));
        assert!(!is_trusted_chatwork_url(
            "https://user:pass@www.chatwork.com/file"
        ));
    }

    #[test]
    fn enforces_2mb_25mb_64mb_size_limits() {
        assert!(check_size_limit(PreviewKind::Text, MAX_TEXT_PREVIEW_BYTES).is_ok());
        assert!(matches!(
            check_size_limit(PreviewKind::Text, MAX_TEXT_PREVIEW_BYTES + 1),
            Err(PreviewError::TooLarge { .. })
        ));
        assert!(check_size_limit(PreviewKind::Docx, MAX_OFFICE_PREVIEW_BYTES).is_ok());
        assert!(matches!(
            check_size_limit(PreviewKind::Xlsx, MAX_OFFICE_PREVIEW_BYTES + 1),
            Err(PreviewError::TooLarge { .. })
        ));
        assert!(check_size_limit(PreviewKind::Pdf, MAX_MEDIA_PDF_PREVIEW_BYTES).is_ok());
        assert!(matches!(
            check_size_limit(PreviewKind::Image, MAX_MEDIA_PDF_PREVIEW_BYTES + 1),
            Err(PreviewError::TooLarge { .. })
        ));
    }

    #[test]
    fn extracts_docx_paragraphs_and_rejects_doctype() {
        let doc_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
            <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
              <w:body>
                <w:p><w:r><w:t>Hello </w:t><w:t>THK &amp; Chatwork</w:t></w:r></w:p>
                <w:p><w:r><w:t>Line 2</w:t></w:r></w:p>
              </w:body>
            </w:document>"#;
        let zip_bytes = build_zip(&[("word/document.xml", doc_xml)]);
        let PreviewData::Docx {
            paragraphs,
            truncated,
        } = extract_docx(&zip_bytes).unwrap()
        else {
            panic!("Expected Docx preview");
        };
        assert!(!truncated);
        assert_eq!(paragraphs, vec!["Hello THK & Chatwork", "Line 2"]);

        let evil_xml = br#"<?xml version="1.0"?><!DOCTYPE foo><w:document/>"#;
        let evil_zip = build_zip(&[("word/document.xml", evil_xml)]);
        assert!(matches!(
            extract_docx(&evil_zip),
            Err(PreviewError::SecurityRejected(_))
        ));
    }

    #[test]
    fn extracts_pptx_slides_numerically_and_caps_at_50() {
        let mut owned: Vec<(String, Vec<u8>)> = Vec::new();
        for n in [10u32, 2, 1, 51, 52] {
            owned.push((
                format!("ppt/slides/slide{n}.xml"),
                format!(
                    r#"<?xml version="1.0"?><p:sld xmlns:p="urn:p" xmlns:a="urn:a"><a:p><a:r><a:t>Slide #{n}</a:t></a:r></a:p></p:sld>"#
                )
                .into_bytes(),
            ));
        }
        // Add 50 more slides so total > 50
        for n in 3..=50 {
            if n == 10 {
                continue;
            }
            owned.push((
                format!("ppt/slides/slide{n}.xml"),
                format!(r#"<p:sld xmlns:p="urn:p" xmlns:a="urn:a"><a:p><a:t>S{n}</a:t></a:p></p:sld>"#)
                    .into_bytes(),
            ));
        }
        let refs: Vec<(&str, &[u8])> = owned
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        let zip_bytes = build_zip(&refs);
        let PreviewData::Pptx { slides, truncated } = extract_pptx(&zip_bytes).unwrap() else {
            panic!("Expected Pptx preview");
        };
        assert!(truncated);
        assert_eq!(slides.len(), MAX_PPTX_SLIDES);
        assert_eq!(slides[0].index, 1);
        assert_eq!(slides[0].text, "Slide #1");
        assert_eq!(slides[1].index, 2);
        assert_eq!(slides[1].text, "Slide #2");
        assert_eq!(slides[9].index, 10);
        assert_eq!(slides[9].text, "Slide #10");
    }

    #[test]
    fn extracts_xlsx_sheet_table_and_enforces_200x50_cap() {
        let workbook_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
            <workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"
                      xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
              <sheets>
                <sheet name="Summary" sheetId="1" r:id="rId1"/>
                <sheet name="Large" sheetId="2" r:id="rId2"/>
              </sheets>
            </workbook>"#;
        let rels_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
            <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
              <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
              <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
            </Relationships>"#;
        let shared_strings_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
            <sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="2" uniqueCount="2">
              <si><t>Task</t></si>
              <si><t>Done</t></si>
            </sst>"#;
        let sheet1_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
            <worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
              <sheetData>
                <row r="1">
                  <c r="A1" t="s"><v>0</v></c>
                  <c r="C1" t="s"><v>1</v></c>
                </row>
                <row r="2">
                  <c r="A2" t="inlineStr"><is><t>Build Native UI</t></is></c>
                  <c r="B2" t="b"><v>1</v></c>
                  <c r="C2"><v>42</v></c>
                </row>
              </sheetData>
            </worksheet>"#;
        let mut sheet2_xml = String::from(
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#,
        );
        for r in 1..=205 {
            sheet2_xml.push_str(&format!(
                r#"<row r="{r}"><c r="A{r}"><v>{r}</v></c><c r="AZ{r}"><v>overflow</v></c></row>"#
            ));
        }
        sheet2_xml.push_str("</sheetData></worksheet>");

        let xlsx_bytes = build_zip(&[
            ("xl/workbook.xml", workbook_xml),
            ("xl/_rels/workbook.xml.rels", rels_xml),
            ("xl/sharedStrings.xml", shared_strings_xml),
            ("xl/worksheets/sheet1.xml", sheet1_xml),
            ("xl/worksheets/sheet2.xml", sheet2_xml.as_bytes()),
        ]);

        let PreviewData::Xlsx { sheets } = extract_xlsx(&xlsx_bytes).unwrap() else {
            panic!("Expected Xlsx preview");
        };
        assert_eq!(sheets.len(), 2);
        assert_eq!(sheets[0].name, "Summary");
        assert!(!sheets[0].is_truncated());
        assert_eq!(sheets[0].rows[0], vec!["Task", "", "Done"]);
        assert_eq!(sheets[0].rows[1], vec!["Build Native UI", "TRUE", "42"]);

        assert_eq!(sheets[1].name, "Large");
        assert!(sheets[1].truncated_rows);
        assert!(sheets[1].truncated_cols);
        assert_eq!(sheets[1].rows.len(), MAX_XLSX_ROWS);
        assert_eq!(sheets[1].rows[0].len(), 1);
    }

    #[test]
    fn validates_pdf_header_and_rejects_non_zip_office() {
        assert!(validate_pdf(b"%PDF-1.7\nhello").is_ok());
        assert!(matches!(
            validate_pdf(b"<html>not a pdf</html>"),
            Err(PreviewError::InvalidPdf)
        ));
        assert!(matches!(
            extract_docx(b"not a zip"),
            Err(PreviewError::InvalidArchive(_))
        ));
    }

    #[test]
    fn extracts_text_with_bom_and_line_count() {
        let PreviewData::Text {
            content,
            language_hint,
            line_count,
        } = extract_text("main.rs", "\u{feff}fn main() {\r\n    println!(\"hi\");\r\n}".as_bytes())
            .unwrap()
        else {
            panic!("Expected Text preview");
        };
        assert_eq!(language_hint.as_deref(), Some("rs"));
        assert_eq!(line_count, 3);
        assert!(content.starts_with("fn main()"));
    }
}
