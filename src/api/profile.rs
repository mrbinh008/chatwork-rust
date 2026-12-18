//! Chatwork My Profile API (read, validate, update, avatar & cover upload).
//!
//! Verified 1:1 against live Chatwork Web `index.js` (`CLIENT_VER = "1.80a"`):
//! - Read full private profile + privacy scopes:
//!   `POST /gateway/get_detail_account_info.php?aid={my_id}&get_priv_setting=1` (`pdata: {}`)
//! - Read org-locked uneditable profile fields:
//!   `POST /gateway/get_uneditable_profile_items.php` (`pdata: {}`) -> `result.items`
//! - Read searchable profile setting (`allow_search`):
//!   `POST /gateway/get_setting.php` (`pdata: {}`) -> `result.setting_data.allow_search`
//! - Check Chatwork ID availability:
//!   `POST /gateway/check_chatwork_id.php` (`pdata: {"cwid": "..."}`) -> `result.used`
//! - Save / Update My Profile:
//!   `POST /gateway/send_profile_setting.php` (`pdata: { name, allow_search: "1"|"0", cwid, ... }`)
//! - Upload Avatar / Avatar Privacy:
//!   `POST /gateway/edit_profile_avatar_image.php?_f=1&myid={my_id}&_v=1.80a&_av=5&_t={token}`
//!   multipart: `__cwform_avatar_priv` (`"public"|"contact"`), `__cwform_avatar_upload_file` (JPEG/PNG/GIF <= 5 MB)
//! - Upload Cover / Cover Privacy:
//!   `POST /gateway/edit_profile_cover_image.php?_f=1&myid={my_id}&_v=1.80a&_av=5&_t={token}`
//!   multipart: `__cwform_cover_priv` (`"public"|"contact"`), `__cwform_cover_upload_file` (JPEG/PNG/GIF <= 5 MB)
//!
//! Note: Live Chatwork Web has NO delete-avatar or delete-cover endpoint; avatar/cover images
//! can only be replaced with a new upload or have their privacy scope updated.

#![allow(dead_code)]

use crate::api::models::{
    parse_account, pick_str, value_to_bool, value_to_string, Account,
};
use crate::api::{ApiError, ChatworkClient};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::fmt;
use tracing::{debug, warn};

/// Maximum character length for display name.
pub const MAX_PROFILE_NAME_CHARS: usize = 100;
/// Maximum character length for Chatwork ID (`cwid`, exact Chatwork Web limit).
pub const MAX_CHATWORK_ID_CHARS: usize = 50;
/// Maximum character length for organization name (`maxOrganizationNameLength` in Chatwork Web).
pub const MAX_ORGANIZATION_NAME_CHARS: usize = 100;
/// Safe upper character limit for standard single-line profile fields (department, title, etc.).
pub const MAX_PROFILE_FIELD_CHARS: usize = 255;
/// Maximum character length for bio / introduction textarea.
pub const MAX_PROFILE_INTRODUCTION_CHARS: usize = 1000;
/// Exact Chatwork Web avatar & cover upload limit: 5 MiB (`5_242_880` bytes).
pub const MAX_PROFILE_IMAGE_BYTES: usize = 5 * 1024 * 1024;
/// Exact Chatwork Web allowed avatar/cover file extensions.
pub const ALLOWED_PROFILE_IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif"];

/// Per-field visibility scope matching Chatwork Web (`"public"` or `"contact"`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProfilePrivacyScope {
    /// Visible to everyone ("Public" / "Công khai" / "公開").
    #[default]
    Public,
    /// Visible only to accepted contacts ("Your Contact Only" / "Chỉ cho danh bạ của bạn" / "コンタクトのみ").
    Contact,
}

impl ProfilePrivacyScope {
    pub const ALL: &'static [Self] = &[Self::Public, Self::Contact];

    pub fn as_api_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Contact => "contact",
        }
    }

    /// Match Chatwork Web's `yf(e)` helper: `"public"` -> `Public`, anything else -> `Contact`.
    pub fn from_api_str(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("public") {
            Self::Public
        } else {
            Self::Contact
        }
    }

    /// Parse an optional wire privacy value, defaulting to `Public` when absent/empty.
    pub fn from_api_str_opt(raw: Option<&str>) -> Self {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            Some(v) => Self::from_api_str(v),
            None => Self::Public,
        }
    }
}

impl fmt::Display for ProfilePrivacyScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_api_str())
    }
}

/// Complete set of per-field visibility scopes in Chatwork Web's Edit Profile dialog.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ProfilePrivacySettings {
    #[serde(default)]
    pub introduction: ProfilePrivacyScope,
    #[serde(default)]
    pub organization_name: ProfilePrivacyScope,
    #[serde(default)]
    pub department: ProfilePrivacyScope,
    #[serde(default)]
    pub title: ProfilePrivacyScope,
    #[serde(default)]
    pub address: ProfilePrivacyScope,
    #[serde(default)]
    pub url: ProfilePrivacyScope,
    #[serde(default)]
    pub mail: ProfilePrivacyScope,
    #[serde(default)]
    pub tel_organization: ProfilePrivacyScope,
    #[serde(default)]
    pub tel_extension: ProfilePrivacyScope,
    #[serde(default)]
    pub tel_mobile: ProfilePrivacyScope,
    #[serde(default)]
    pub facebook: ProfilePrivacyScope,
    #[serde(default)]
    pub twitter: ProfilePrivacyScope,
    #[serde(default)]
    pub skype: ProfilePrivacyScope,
    #[serde(default)]
    pub avatar: ProfilePrivacyScope,
    #[serde(default)]
    pub cover: ProfilePrivacyScope,
}

/// Complete live My Profile snapshot loaded for the Settings -> My Profile editor.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct MyProfileDetail {
    pub account: Account,
    /// Whether the user appears in Chatwork contact search results (`allow_search`).
    #[serde(default)]
    pub allow_search: bool,
    /// Per-field `"public"` / `"contact"` visibility scopes.
    #[serde(default)]
    pub privacy: ProfilePrivacySettings,
    /// Profile item keys locked by the user's organization administrator
    /// (e.g., `"name"`, `"orgname"`, `"department"`, `"title"`).
    #[serde(default)]
    pub uneditable_items: Vec<String>,
}

impl MyProfileDetail {
    /// Returns `true` if `item` (e.g. `"name"`, `"orgname"`, `"department"`, `"title"`)
    /// is NOT locked by the user's organization administrator.
    pub fn is_item_editable(&self, item: &str) -> bool {
        !self
            .uneditable_items
            .iter()
            .any(|locked| locked.eq_ignore_ascii_case(item))
    }

    /// Build an editable `UpdateMyProfileRequest` pre-populated with all current values & scopes.
    pub fn to_update_request(&self) -> UpdateMyProfileRequest {
        let mut req = UpdateMyProfileRequest::from_account(&self.account);
        req.allow_search = self.allow_search;
        req.privacy = self.privacy.clone();
        req
    }
}

/// Request payload for `ChatworkClient::update_my_profile` (`POST /gateway/send_profile_setting.php`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct UpdateMyProfileRequest {
    /// Display name (REQUIRED, non-empty, <= 100 chars).
    pub name: String,
    /// Allow account to appear in Chatwork contact search results (`allow_search`: `"1"` | `"0"`).
    #[serde(default)]
    pub allow_search: bool,
    /// Optional Chatwork ID (`cwid`, <= 50 chars, `^[-_a-zA-Z0-9]+$` when non-empty).
    #[serde(default)]
    pub chatwork_id: String,
    /// Bio / self-introduction (`introduction`, <= 1000 chars).
    #[serde(default)]
    pub introduction: String,
    /// Organization / company name (`orgname`, <= 100 chars).
    #[serde(default)]
    pub organization_name: String,
    /// Department / division (`department`, <= 255 chars).
    #[serde(default)]
    pub department: String,
    /// Job title (`title`, <= 255 chars).
    #[serde(default)]
    pub title: String,
    /// Address (`address`, <= 255 chars).
    #[serde(default)]
    pub address: String,
    /// Website URL (`url`, optional, must be `http://` or `https://` when non-empty).
    #[serde(default)]
    pub url: String,
    /// Public/contact email address (`email`, <= 255 chars).
    #[serde(default)]
    pub mail: String,
    /// Work phone (`tel_organization`, <= 255 chars).
    #[serde(default)]
    pub tel_organization: String,
    /// Extension phone (`tel_extension`, <= 255 chars).
    #[serde(default)]
    pub tel_extension: String,
    /// Mobile phone (`tel_mobile`, <= 255 chars).
    #[serde(default)]
    pub tel_mobile: String,
    /// Facebook username (`facebook`, <= 255 chars).
    #[serde(default)]
    pub facebook: String,
    /// Twitter / X handle (`twitter`, <= 255 chars).
    #[serde(default)]
    pub twitter: String,
    /// Skype ID (`skype`, <= 255 chars).
    #[serde(default)]
    pub skype: String,
    /// Per-field privacy scopes (`"public"` | `"contact"`).
    #[serde(default)]
    pub privacy: ProfilePrivacySettings,
    /// Optional enterprise organization shared-name flag (`"common"` vs `"individual"`).
    #[serde(default)]
    pub use_common_orgname: Option<bool>,
}

impl UpdateMyProfileRequest {
    /// Seed a profile update request from an existing `Account` snapshot.
    pub fn from_account(acc: &Account) -> Self {
        Self {
            name: acc.name.clone(),
            allow_search: false,
            chatwork_id: acc.chatwork_id.clone(),
            introduction: acc.introduction.clone(),
            organization_name: acc.organization_name.clone(),
            department: acc.department.clone(),
            title: acc.title.clone(),
            address: acc.address.clone(),
            url: acc.url.clone(),
            mail: acc.mail.clone(),
            tel_organization: acc.tel_organization.clone(),
            tel_extension: acc.tel_extension.clone(),
            tel_mobile: acc.tel_mobile.clone(),
            facebook: acc.facebook.clone(),
            twitter: acc.twitter.clone(),
            skype: acc.skype.clone(),
            privacy: ProfilePrivacySettings::default(),
            use_common_orgname: None,
        }
    }
}

/// Validate a Chatwork ID (`cwid`) matching Chatwork Web's exact client rules:
/// empty is allowed; otherwise <= 50 chars matching `^[-_a-zA-Z0-9]+$`.
pub fn validate_chatwork_id(cwid: &str) -> Result<(), String> {
    let trimmed = cwid.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.chars().count() > MAX_CHATWORK_ID_CHARS {
        return Err(format!(
            "Chatwork ID must be at most {MAX_CHATWORK_ID_CHARS} characters"
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(
            "Chatwork ID may only contain ASCII letters, digits, hyphens (-), and underscores (_)"
                .to_string(),
        );
    }
    Ok(())
}

/// Validate all fields of `UpdateMyProfileRequest` against Chatwork Web rules.
pub fn validate_profile_request(req: &UpdateMyProfileRequest) -> Result<(), String> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err("Display name is required".to_string());
    }
    if name.chars().count() > MAX_PROFILE_NAME_CHARS {
        return Err(format!(
            "Display name must be at most {MAX_PROFILE_NAME_CHARS} characters"
        ));
    }

    validate_chatwork_id(&req.chatwork_id)?;

    if req.organization_name.trim().chars().count() > MAX_ORGANIZATION_NAME_CHARS {
        return Err(format!(
            "Organization name must be at most {MAX_ORGANIZATION_NAME_CHARS} characters"
        ));
    }
    if req.introduction.chars().count() > MAX_PROFILE_INTRODUCTION_CHARS {
        return Err(format!(
            "Bio must be at most {MAX_PROFILE_INTRODUCTION_CHARS} characters"
        ));
    }

    for (label, value) in [
        ("Department", req.department.trim()),
        ("Title", req.title.trim()),
        ("Address", req.address.trim()),
        ("URL", req.url.trim()),
        ("Email", req.mail.trim()),
        ("Work phone", req.tel_organization.trim()),
        ("Extension phone", req.tel_extension.trim()),
        ("Mobile phone", req.tel_mobile.trim()),
        ("Facebook ID", req.facebook.trim()),
        ("Twitter ID", req.twitter.trim()),
        ("Skype ID", req.skype.trim()),
    ] {
        if value.chars().count() > MAX_PROFILE_FIELD_CHARS {
            return Err(format!(
                "{label} must be at most {MAX_PROFILE_FIELD_CHARS} characters"
            ));
        }
    }

    let url_trimmed = req.url.trim();
    if !url_trimmed.is_empty() {
        let lower = url_trimmed.to_ascii_lowercase();
        if !lower.starts_with("https://") && !lower.starts_with("http://") {
            return Err("URL must start with https:// or http://".to_string());
        }
        let parsed = url::Url::parse(url_trimmed)
            .map_err(|_| "URL is not a valid web address".to_string())?;
        if parsed.host_str().map(str::is_empty).unwrap_or(true) {
            return Err("URL must include a valid host".to_string());
        }
    }

    let mail_trimmed = req.mail.trim();
    if !mail_trimmed.is_empty() {
        let mut parts = mail_trimmed.split('@');
        let local = parts.next().unwrap_or("");
        let domain = parts.next().unwrap_or("");
        let extra = parts.next();
        if local.is_empty()
            || domain.is_empty()
            || !domain.contains('.')
            || extra.is_some()
            || mail_trimmed.chars().any(char::is_whitespace)
        {
            return Err("Email address format is invalid".to_string());
        }
    }

    Ok(())
}

/// Validate avatar / cover image bytes & filename against Chatwork Web's exact limits:
/// JPEG / PNG / GIF only, non-empty, <= 5 MiB (`5_242_880` bytes), with magic-byte check.
pub fn validate_profile_image(filename: &str, bytes: &[u8]) -> Result<&'static str, ApiError> {
    if bytes.is_empty() {
        return Err(ApiError::InvalidInput("image file is empty".into()));
    }
    if bytes.len() > MAX_PROFILE_IMAGE_BYTES {
        return Err(ApiError::FileTooLarge {
            size: bytes.len() as u64,
            limit: MAX_PROFILE_IMAGE_BYTES as u64,
        });
    }

    let clean_name = sanitize_upload_filename(filename);
    let ext = clean_name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !ALLOWED_PROFILE_IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        return Err(ApiError::InvalidInput(
            "Only JPEG, PNG, and GIF images are supported".into(),
        ));
    }

    let detected_mime = detect_profile_image_mime(bytes).ok_or_else(|| {
        ApiError::InvalidInput(
            "Image bytes do not match a valid JPEG, PNG, or GIF header".into(),
        )
    })?;
    Ok(detected_mime)
}

fn detect_profile_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        Some("image/jpeg")
    } else if bytes.len() >= 8 && bytes[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        Some("image/png")
    } else if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        Some("image/gif")
    } else {
        None
    }
}

fn sanitize_upload_filename(raw: &str) -> String {
    let base = raw
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("avatar.png")
        .trim();
    if base.is_empty() {
        "avatar.png".to_string()
    } else {
        base.to_string()
    }
}

/// Build the exact `pdata` JSON object sent by Chatwork Web to `POST /gateway/send_profile_setting.php`.
///
/// Mirrors live `index.js`:
/// `this.apiClient.post("send_profile_setting", {}, { ...e, allow_search: String(e.allow_search) })`
pub fn build_send_profile_setting_pdata(req: &UpdateMyProfileRequest) -> Value {
    let mut map = Map::new();
    map.insert("name".into(), Value::String(req.name.trim().to_string()));
    map.insert(
        "allow_search".into(),
        Value::String(if req.allow_search { "1" } else { "0" }.to_string()),
    );
    map.insert(
        "cwid".into(),
        Value::String(req.chatwork_id.trim().to_string()),
    );

    map.insert(
        "introduction".into(),
        Value::String(req.introduction.clone()),
    );
    map.insert(
        "introduction_priv".into(),
        Value::String(req.privacy.introduction.as_api_str().to_string()),
    );

    map.insert(
        "facebook".into(),
        Value::String(req.facebook.trim().to_string()),
    );
    map.insert(
        "facebook_priv".into(),
        Value::String(req.privacy.facebook.as_api_str().to_string()),
    );

    map.insert(
        "twitter".into(),
        Value::String(req.twitter.trim().to_string()),
    );
    map.insert(
        "twitter_priv".into(),
        Value::String(req.privacy.twitter.as_api_str().to_string()),
    );

    map.insert("skype".into(), Value::String(req.skype.trim().to_string()));
    map.insert(
        "skype_priv".into(),
        Value::String(req.privacy.skype.as_api_str().to_string()),
    );

    map.insert(
        "orgname".into(),
        Value::String(req.organization_name.trim().to_string()),
    );
    map.insert(
        "orgname_priv".into(),
        Value::String(req.privacy.organization_name.as_api_str().to_string()),
    );

    map.insert(
        "department".into(),
        Value::String(req.department.trim().to_string()),
    );
    map.insert(
        "department_priv".into(),
        Value::String(req.privacy.department.as_api_str().to_string()),
    );

    map.insert("title".into(), Value::String(req.title.trim().to_string()));
    map.insert(
        "title_priv".into(),
        Value::String(req.privacy.title.as_api_str().to_string()),
    );

    map.insert(
        "address".into(),
        Value::String(req.address.trim().to_string()),
    );
    map.insert(
        "address_priv".into(),
        Value::String(req.privacy.address.as_api_str().to_string()),
    );

    map.insert("url".into(), Value::String(req.url.trim().to_string()));
    map.insert(
        "url_priv".into(),
        Value::String(req.privacy.url.as_api_str().to_string()),
    );

    map.insert("email".into(), Value::String(req.mail.trim().to_string()));
    map.insert(
        "email_priv".into(),
        Value::String(req.privacy.mail.as_api_str().to_string()),
    );

    map.insert(
        "tel_organization".into(),
        Value::String(req.tel_organization.trim().to_string()),
    );
    map.insert(
        "tel_organization_priv".into(),
        Value::String(req.privacy.tel_organization.as_api_str().to_string()),
    );

    map.insert(
        "tel_extension".into(),
        Value::String(req.tel_extension.trim().to_string()),
    );
    map.insert(
        "tel_extension_priv".into(),
        Value::String(req.privacy.tel_extension.as_api_str().to_string()),
    );

    map.insert(
        "tel_mobile".into(),
        Value::String(req.tel_mobile.trim().to_string()),
    );
    map.insert(
        "tel_mobile_priv".into(),
        Value::String(req.privacy.tel_mobile.as_api_str().to_string()),
    );

    if let Some(use_common) = req.use_common_orgname {
        map.insert(
            "orgname_type".into(),
            Value::String(if use_common { "common" } else { "individual" }.to_string()),
        );
    }

    Value::Object(map)
}

/// Unescape HTML entities & strip optional `<textarea>` wrappers returned by Chatwork's
/// legacy `_f=1` `CW.fileUpload` endpoints (`edit_profile_avatar_image.php`,
/// `edit_profile_cover_image.php`). Exact port of `index.js` module `50520.Uh`.
pub fn unescape_legacy_upload_response(raw: &str) -> String {
    let mut text = raw.trim();
    if let (Some(open), Some(close)) = (
        text.to_ascii_lowercase().find("<textarea"),
        text.to_ascii_lowercase().rfind("</textarea>"),
    ) {
        if let Some(gt_rel) = text[open..].find('>') {
            let inner_start = open + gt_rel + 1;
            if inner_start <= close {
                text = text[inner_start..close].trim();
            }
        }
    }
    text.replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Parse `get_detail_account_info.php?aid={my_id}&get_priv_setting=1` (or `get_account_info.php`)
/// into `(Account, ProfilePrivacySettings)`.
pub fn parse_detail_account_response(
    raw: &Value,
    my_id: u64,
    base_url: &str,
) -> Result<(Account, ProfilePrivacySettings), ApiError> {
    let result = raw.get("result").unwrap_or(raw);
    let account_dat = result.get("account_dat").unwrap_or(result);

    // `get_detail_account_info.php` returns `result.account_dat` directly as a single object,
    // while `get_account_info.php` wraps it under `result.account_dat["<my_id>"]`.
    let candidate = if let Some(obj) = account_dat.as_object() {
        let keyed_id = my_id.to_string();
        if obj.contains_key("aid") || obj.contains_key("account_id") || obj.contains_key("name") {
            account_dat
        } else if let Some(inner) = obj.get(&keyed_id) {
            inner
        } else {
            obj.values().next().unwrap_or(account_dat)
        }
    } else {
        account_dat
    };

    let account = parse_account(candidate, Some(my_id), base_url, false).ok_or_else(|| {
        ApiError::Parse("missing account object in get_detail_account_info response".into())
    })?;
    let privacy = candidate
        .as_object()
        .map(parse_privacy_settings_from_obj)
        .unwrap_or_default();

    Ok((account, privacy))
}

fn parse_privacy_settings_from_obj(obj: &Map<String, Value>) -> ProfilePrivacySettings {
    let pick_scope = |keys: &[&str]| -> ProfilePrivacyScope {
        let raw = pick_str(obj, keys);
        ProfilePrivacyScope::from_api_str_opt((!raw.is_empty()).then_some(raw.as_str()))
    };

    ProfilePrivacySettings {
        introduction: pick_scope(&["intro_priv", "introduction_priv"]),
        organization_name: pick_scope(&["onm_priv", "orgname_priv"]),
        department: pick_scope(&["dp_priv", "department_priv"]),
        title: pick_scope(&["tt_priv", "title_priv"]),
        address: pick_scope(&["ad_priv", "address_priv"]),
        url: pick_scope(&["url_priv"]),
        mail: pick_scope(&["mail_priv", "email_priv"]),
        tel_organization: pick_scope(&["otel_priv", "tel_organization_priv"]),
        tel_extension: pick_scope(&["etel_priv", "tel_extension_priv"]),
        tel_mobile: pick_scope(&["mtel_priv", "tel_mobile_priv"]),
        facebook: pick_scope(&["fb_priv", "facebook_priv"]),
        twitter: pick_scope(&["tw_priv", "twitter_priv"]),
        skype: pick_scope(&["sp_priv", "skype_priv"]),
        avatar: pick_scope(&["av_priv", "avatar_priv"]),
        cover: pick_scope(&["cv_priv", "cover_priv"]),
    }
}

/// Parse `POST /gateway/send_profile_setting.php` response into an updated `Account`.
pub fn parse_send_profile_response(
    raw: &Value,
    my_id: u64,
    req: &UpdateMyProfileRequest,
    base_url: &str,
) -> Result<Account, ApiError> {
    let result = raw.get("result").unwrap_or(raw);
    let mut acc = parse_account(result, Some(my_id), base_url, false).unwrap_or_else(|| Account {
        account_id: my_id,
        name: req.name.trim().to_string(),
        ..Default::default()
    });
    if acc.account_id == 0 {
        acc.account_id = my_id;
    }
    if acc.name.is_empty() {
        acc.name = req.name.trim().to_string();
    }
    // `send_profile_setting.php` does not always echo `cwid` in `result` (live `index.js` uses `s.chatworkId`).
    if acc.chatwork_id.is_empty() && !req.chatwork_id.trim().is_empty() {
        acc.chatwork_id = req.chatwork_id.trim().to_string();
    }
    Ok(acc)
}

/// Parse `POST /gateway/get_uneditable_profile_items.php` -> `result.items`.
pub fn parse_uneditable_profile_items(raw: &Value) -> Vec<String> {
    let result = raw.get("result").unwrap_or(raw);
    let Some(arr) = result.get("items").and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .map(value_to_string)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Parse `POST /gateway/get_setting.php` -> `result.setting_data.allow_search`.
pub fn parse_allow_search_setting(raw: &Value) -> Option<bool> {
    let result = raw.get("result").unwrap_or(raw);
    result
        .get("setting_data")
        .or_else(|| result.get("setting_dat"))
        .and_then(|s| s.get("allow_search"))
        .or_else(|| result.get("allow_search"))
        .and_then(value_to_bool)
}

impl ChatworkClient {
    /// Fetch the authenticated user's full private profile (`Account`).
    ///
    /// Primary: `POST /gateway/get_detail_account_info.php?aid={my_id}&get_priv_setting=1` (`pdata: {}`).
    /// Fallback: `POST /gateway/get_account_info.php?get_private_data=1` (`pdata: {"aid": [my_id]}`).
    pub async fn get_my_profile(&self) -> Result<Account, ApiError> {
        let my_id = self.my_id();
        if my_id == 0 {
            return Err(ApiError::InvalidInput("my_id must be non-zero".into()));
        }

        let detail_query = [
            ("aid", my_id.to_string()),
            ("get_priv_setting", "1".to_string()),
        ];
        match self
            .post_gateway("get_detail_account_info.php", &detail_query, json!({}))
            .await
        {
            Ok(val) => {
                let (acc, _) = parse_detail_account_response(&val, my_id, self.base_url())?;
                return Ok(acc);
            }
            Err(err @ (ApiError::SessionExpired(_) | ApiError::RateLimited { .. })) => {
                return Err(err);
            }
            Err(err) => {
                debug!(
                    "get_detail_account_info.php failed ({}); falling back to get_account_info.php",
                    err
                );
            }
        }

        let fallback_val = self
            .post_gateway(
                "get_account_info.php",
                &[("get_private_data", "1".to_string())],
                json!({ "aid": [my_id] }),
            )
            .await?;
        let (acc, _) = parse_detail_account_response(&fallback_val, my_id, self.base_url())?;
        Ok(acc)
    }

    /// Fetch the complete Chatwork Web My Profile editor snapshot:
    /// full `Account`, `allow_search`, all 15 per-field privacy scopes, and `uneditable_items`.
    pub async fn get_my_profile_detail(&self) -> Result<MyProfileDetail, ApiError> {
        let my_id = self.my_id();
        if my_id == 0 {
            return Err(ApiError::InvalidInput("my_id must be non-zero".into()));
        }

        let detail_query = [
            ("aid", my_id.to_string()),
            ("get_priv_setting", "1".to_string()),
        ];
        let (detail_res, uneditable_res, setting_res) = tokio::join!(
            self.post_gateway("get_detail_account_info.php", &detail_query, json!({})),
            self.post_gateway("get_uneditable_profile_items.php", &[], json!({})),
            self.post_gateway("get_setting.php", &[], json!({})),
        );

        let (account, privacy) = match detail_res {
            Ok(val) => parse_detail_account_response(&val, my_id, self.base_url())?,
            Err(err @ (ApiError::SessionExpired(_) | ApiError::RateLimited { .. })) => {
                return Err(err);
            }
            Err(err) => {
                warn!("get_detail_account_info.php failed: {err}; falling back to get_account_info.php");
                let fallback_val = self
                    .post_gateway(
                        "get_account_info.php",
                        &[("get_private_data", "1".to_string())],
                        json!({ "aid": [my_id] }),
                    )
                    .await?;
                parse_detail_account_response(&fallback_val, my_id, self.base_url())?
            }
        };

        let uneditable_items = match uneditable_res {
            Ok(val) => parse_uneditable_profile_items(&val),
            Err(err) => {
                debug!("get_uneditable_profile_items.php unavailable: {err}");
                Vec::new()
            }
        };

        let allow_search = match setting_res {
            Ok(val) => parse_allow_search_setting(&val).unwrap_or(false),
            Err(err) => {
                debug!("get_setting.php unavailable for allow_search: {err}");
                false
            }
        };

        Ok(MyProfileDetail {
            account,
            allow_search,
            privacy,
            uneditable_items,
        })
    }

    /// Check whether a candidate Chatwork ID (`cwid`) is available via
    /// `POST /gateway/check_chatwork_id.php` (`pdata: {"cwid": "..."}`).
    ///
    /// Returns `Ok(true)` if available (`used == false`), `Ok(false)` if already taken (`used == true`).
    pub async fn check_chatwork_id_available(&self, cwid: &str) -> Result<bool, ApiError> {
        let trimmed = cwid.trim();
        validate_chatwork_id(trimmed).map_err(ApiError::InvalidInput)?;
        if trimmed.is_empty() {
            return Ok(true);
        }
        let val = self
            .post_gateway("check_chatwork_id.php", &[], json!({ "cwid": trimmed }))
            .await?;
        let result = val.get("result").unwrap_or(&val);
        let used = result
            .get("used")
            .and_then(value_to_bool)
            .unwrap_or(false);
        Ok(!used)
    }

    /// Update the authenticated user's profile via Chatwork Web's exact endpoint:
    /// `POST /gateway/send_profile_setting.php`.
    ///
    /// Validates all fields locally before making a network call, then refreshes the full
    /// `Account` via `get_my_profile()` (falling back to the parsed save response if the
    /// follow-up read fails transiently).
    pub async fn update_my_profile(
        &self,
        req: &UpdateMyProfileRequest,
    ) -> Result<Account, ApiError> {
        validate_profile_request(req).map_err(ApiError::InvalidInput)?;

        let pdata = build_send_profile_setting_pdata(req);
        let raw = self
            .post_gateway("send_profile_setting.php", &[], pdata)
            .await?;
        let saved = parse_send_profile_response(&raw, self.my_id(), req, self.base_url())?;

        match self.get_my_profile().await {
            Ok(mut refreshed) => {
                if refreshed.name.is_empty() {
                    refreshed.name = saved.name;
                }
                Ok(refreshed)
            }
            Err(err) => {
                debug!(
                    "Profile saved cleanly but follow-up get_my_profile failed ({}); using save response",
                    err
                );
                Ok(saved)
            }
        }
    }

    /// Upload a new profile avatar image (JPEG, PNG, or GIF, <= 5 MiB) with default `Public`
    /// visibility scope via `POST /gateway/edit_profile_avatar_image.php?_f=1&...`.
    pub async fn upload_my_avatar(
        &self,
        filename: &str,
        bytes: Vec<u8>,
    ) -> Result<Account, ApiError> {
        self.upload_my_avatar_with_privacy(filename, bytes, ProfilePrivacyScope::Public)
            .await
    }

    /// Upload a new profile avatar image with an explicit `"public"` / `"contact"` privacy scope.
    pub async fn upload_my_avatar_with_privacy(
        &self,
        filename: &str,
        bytes: Vec<u8>,
        privacy: ProfilePrivacyScope,
    ) -> Result<Account, ApiError> {
        let mime = validate_profile_image(filename, &bytes)?;
        let clean_name = sanitize_upload_filename(filename);

        self.post_gateway_legacy_file_upload("edit_profile_avatar_image.php", || {
            let part = reqwest::multipart::Part::bytes(bytes.clone())
                .file_name(clean_name.clone())
                .mime_str(mime)
                .map_err(|e| ApiError::InvalidInput(format!("invalid avatar MIME '{mime}': {e}")))?;
            Ok(reqwest::multipart::Form::new()
                .text("__cwform_avatar_priv", privacy.as_api_str().to_string())
                .part("__cwform_avatar_upload_file", part))
        })
        .await?;

        self.get_my_profile().await
    }

    /// Update only the profile avatar visibility scope (`"public"` | `"contact"`) without uploading
    /// a new image (supported directly by Chatwork Web's `edit_profile_avatar_image.php`).
    pub async fn update_my_avatar_privacy(
        &self,
        privacy: ProfilePrivacyScope,
    ) -> Result<Account, ApiError> {
        self.post_gateway_legacy_file_upload("edit_profile_avatar_image.php", || {
            Ok(reqwest::multipart::Form::new()
                .text("__cwform_avatar_priv", privacy.as_api_str().to_string()))
        })
        .await?;

        self.get_my_profile().await
    }

    /// Upload a new profile cover image (JPEG, PNG, or GIF, <= 5 MiB; recommended 800×250 px)
    /// via `POST /gateway/edit_profile_cover_image.php?_f=1&...`.
    pub async fn upload_my_cover(
        &self,
        filename: &str,
        bytes: Vec<u8>,
        privacy: ProfilePrivacyScope,
    ) -> Result<Account, ApiError> {
        let mime = validate_profile_image(filename, &bytes)?;
        let clean_name = sanitize_upload_filename(filename);

        self.post_gateway_legacy_file_upload("edit_profile_cover_image.php", || {
            let part = reqwest::multipart::Part::bytes(bytes.clone())
                .file_name(clean_name.clone())
                .mime_str(mime)
                .map_err(|e| ApiError::InvalidInput(format!("invalid cover MIME '{mime}': {e}")))?;
            Ok(reqwest::multipart::Form::new()
                .text("__cwform_cover_priv", privacy.as_api_str().to_string())
                .part("__cwform_cover_upload_file", part))
        })
        .await?;

        self.get_my_profile().await
    }

    /// Update only the profile cover visibility scope (`"public"` | `"contact"`).
    pub async fn update_my_cover_privacy(
        &self,
        privacy: ProfilePrivacyScope,
    ) -> Result<Account, ApiError> {
        self.post_gateway_legacy_file_upload("edit_profile_cover_image.php", || {
            Ok(reqwest::multipart::Form::new()
                .text("__cwform_cover_priv", privacy.as_api_str().to_string()))
        })
        .await?;

        self.get_my_profile().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_request() -> UpdateMyProfileRequest {
        UpdateMyProfileRequest {
            name: "Minh Tran".into(),
            allow_search: true,
            chatwork_id: "minh_thk-01".into(),
            introduction: "Rust desktop engineer".into(),
            organization_name: "THK Holdings".into(),
            department: "Core Platform".into(),
            title: "Staff Engineer".into(),
            address: "Hanoi, Vietnam".into(),
            url: "https://thk.example.com".into(),
            mail: "minh@example.com".into(),
            tel_organization: "+84-24-1111-2222".into(),
            tel_extension: "1042".into(),
            tel_mobile: "+84-90-333-4444".into(),
            facebook: "minh.fb".into(),
            twitter: "minh_rs".into(),
            skype: "minh.skype".into(),
            privacy: ProfilePrivacySettings {
                introduction: ProfilePrivacyScope::Public,
                organization_name: ProfilePrivacyScope::Public,
                department: ProfilePrivacyScope::Contact,
                title: ProfilePrivacyScope::Contact,
                address: ProfilePrivacyScope::Contact,
                url: ProfilePrivacyScope::Public,
                mail: ProfilePrivacyScope::Contact,
                tel_organization: ProfilePrivacyScope::Contact,
                tel_extension: ProfilePrivacyScope::Contact,
                tel_mobile: ProfilePrivacyScope::Contact,
                facebook: ProfilePrivacyScope::Public,
                twitter: ProfilePrivacyScope::Public,
                skype: ProfilePrivacyScope::Contact,
                avatar: ProfilePrivacyScope::Public,
                cover: ProfilePrivacyScope::Contact,
            },
            use_common_orgname: None,
        }
    }

    #[test]
    fn build_send_profile_setting_pdata_matches_live_chatwork_web_1_to_1() {
        let mut req = sample_request();
        let pdata = build_send_profile_setting_pdata(&req);

        assert_eq!(pdata["name"], "Minh Tran");
        // Live `index.js` explicitly serializes `allow_search` as string `"1"` / `"0"`!
        assert_eq!(pdata["allow_search"], "1");
        assert_eq!(pdata["cwid"], "minh_thk-01");
        assert_eq!(pdata["introduction"], "Rust desktop engineer");
        assert_eq!(pdata["introduction_priv"], "public");
        assert_eq!(pdata["orgname"], "THK Holdings");
        assert_eq!(pdata["orgname_priv"], "public");
        assert_eq!(pdata["department"], "Core Platform");
        assert_eq!(pdata["department_priv"], "contact");
        assert_eq!(pdata["title"], "Staff Engineer");
        assert_eq!(pdata["title_priv"], "contact");
        assert_eq!(pdata["address"], "Hanoi, Vietnam");
        assert_eq!(pdata["address_priv"], "contact");
        assert_eq!(pdata["url"], "https://thk.example.com");
        assert_eq!(pdata["url_priv"], "public");
        assert_eq!(pdata["email"], "minh@example.com");
        assert_eq!(pdata["email_priv"], "contact");
        assert_eq!(pdata["tel_organization"], "+84-24-1111-2222");
        assert_eq!(pdata["tel_organization_priv"], "contact");
        assert_eq!(pdata["tel_extension"], "1042");
        assert_eq!(pdata["tel_extension_priv"], "contact");
        assert_eq!(pdata["tel_mobile"], "+84-90-333-4444");
        assert_eq!(pdata["tel_mobile_priv"], "contact");
        assert_eq!(pdata["facebook"], "minh.fb");
        assert_eq!(pdata["facebook_priv"], "public");
        assert_eq!(pdata["twitter"], "minh_rs");
        assert_eq!(pdata["twitter_priv"], "public");
        assert_eq!(pdata["skype"], "minh.skype");
        assert_eq!(pdata["skype_priv"], "contact");
        assert!(pdata.get("orgname_type").is_none());

        req.allow_search = false;
        req.use_common_orgname = Some(true);
        let pdata2 = build_send_profile_setting_pdata(&req);
        assert_eq!(pdata2["allow_search"], "0");
        assert_eq!(pdata2["orgname_type"], "common");
    }

    #[test]
    fn validate_profile_request_and_chatwork_id_enforce_chatwork_web_rules() {
        assert!(validate_profile_request(&sample_request()).is_ok());

        // Blank display name rejected
        let mut bad = sample_request();
        bad.name = "   ".into();
        assert!(validate_profile_request(&bad).is_err());

        // Chatwork ID rules: empty ok, <=50 alphanumeric/_/- ok, >50 or special chars rejected
        assert!(validate_chatwork_id("").is_ok());
        assert!(validate_chatwork_id("valid_ID-2026").is_ok());
        assert!(validate_chatwork_id(&"a".repeat(50)).is_ok());
        assert!(validate_chatwork_id(&"a".repeat(51)).is_err());
        assert!(validate_chatwork_id("bad id with spaces").is_err());
        assert!(validate_chatwork_id("bad@id.com").is_err());

        // Organization name max 100 chars
        let mut long_org = sample_request();
        long_org.organization_name = "X".repeat(101);
        assert!(validate_profile_request(&long_org).is_err());

        // URL scheme guard rejects javascript: and malformed URLs
        let mut bad_url = sample_request();
        bad_url.url = "javascript:alert(1)".into();
        assert!(validate_profile_request(&bad_url).is_err());
        bad_url.url = "ftp://example.com".into();
        assert!(validate_profile_request(&bad_url).is_err());
        bad_url.url = "".into();
        assert!(validate_profile_request(&bad_url).is_ok());

        // Email format guard
        let mut bad_mail = sample_request();
        bad_mail.mail = "not-an-email".into();
        assert!(validate_profile_request(&bad_mail).is_err());
        bad_mail.mail = "".into();
        assert!(validate_profile_request(&bad_mail).is_ok());
    }

    #[test]
    fn validate_profile_image_enforces_5mb_limit_extensions_and_magic_bytes() {
        let valid_png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00];
        let valid_jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        let valid_gif = b"GIF89a\x01\x00\x01\x00".to_vec();

        assert_eq!(
            validate_profile_image("C:\\Users\\test\\avatar.PNG", &valid_png).unwrap(),
            "image/png"
        );
        assert_eq!(
            validate_profile_image("photo.jpeg", &valid_jpg).unwrap(),
            "image/jpeg"
        );
        assert_eq!(
            validate_profile_image("anim.gif", &valid_gif).unwrap(),
            "image/gif"
        );

        // Reject unsupported extension, empty bytes, mismatched magic bytes, and > 5 MiB
        assert!(matches!(
            validate_profile_image("avatar.webp", &valid_png),
            Err(ApiError::InvalidInput(_))
        ));
        assert!(matches!(
            validate_profile_image("avatar.png", &[]),
            Err(ApiError::InvalidInput(_))
        ));
        assert!(matches!(
            validate_profile_image("fake.png", b"not-a-real-image-header"),
            Err(ApiError::InvalidInput(_))
        ));

        let mut oversized = valid_png;
        oversized.resize(MAX_PROFILE_IMAGE_BYTES + 1, 0);
        assert!(matches!(
            validate_profile_image("big.png", &oversized),
            Err(ApiError::FileTooLarge { .. })
        ));
    }

    #[test]
    fn parse_detail_profile_uneditable_settings_and_legacy_upload_response() {
        let detail_json = json!({
            "status": { "success": true },
            "result": {
                "account_dat": {
                    "aid": 55001,
                    "gid": 120,
                    "name": "Lan Pham",
                    "nm": "Lan Pham",
                    "cwid": "lan_thk",
                    "onm": "THK Holdings",
                    "onm_priv": "public",
                    "dp": "Engineering",
                    "dp_priv": "contact",
                    "tt": "Tech Lead",
                    "tt_priv": "public",
                    "ad": "Hanoi",
                    "ad_priv": "contact",
                    "url": "https://example.com",
                    "url_priv": "public",
                    "mail": "lan@example.com",
                    "mail_priv": "contact",
                    "otel": "024-1111",
                    "otel_priv": "contact",
                    "etel": "101",
                    "etel_priv": "contact",
                    "mtel": "090-2222",
                    "mtel_priv": "contact",
                    "intro": "Hello world",
                    "intro_priv": "public",
                    "fb": "lan.fb",
                    "fb_priv": "contact",
                    "tw": "lan_tw",
                    "tw_priv": "public",
                    "sp": "lan.sp",
                    "sp_priv": "contact",
                    "av": "55001.rsz.jpg",
                    "av_priv": "public",
                    "cv": "55001_cover.jpg",
                    "cv_priv": "contact",
                    "is_deleted": false
                }
            }
        });

        let (acc, privs) =
            parse_detail_account_response(&detail_json, 55001, "https://www.chatwork.com")
                .expect("detail response should parse");
        assert_eq!(acc.account_id, 55001);
        assert_eq!(acc.name, "Lan Pham");
        assert_eq!(acc.title, "Tech Lead");
        assert_eq!(acc.address, "Hanoi");
        assert_eq!(acc.tel_organization, "024-1111");
        assert_eq!(acc.tel_extension, "101");
        assert_eq!(acc.tel_mobile, "090-2222");
        assert_eq!(acc.facebook, "lan.fb");
        assert_eq!(acc.twitter, "lan_tw");
        assert_eq!(acc.skype, "lan.sp");
        assert_eq!(
            acc.cover_image_url,
            "https://appdata.chatwork.com/cover/55001_cover.jpg"
        );
        assert_eq!(privs.department, ProfilePrivacyScope::Contact);
        assert_eq!(privs.title, ProfilePrivacyScope::Public);
        assert_eq!(privs.avatar, ProfilePrivacyScope::Public);
        assert_eq!(privs.cover, ProfilePrivacyScope::Contact);

        // Uneditable items & allow_search setting
        let uneditable = parse_uneditable_profile_items(&json!({
            "status": { "success": true },
            "result": { "items": ["name", "orgname"] }
        }));
        let detail = MyProfileDetail {
            account: acc,
            allow_search: true,
            privacy: privs,
            uneditable_items: uneditable,
        };
        assert!(!detail.is_item_editable("name"));
        assert!(!detail.is_item_editable("orgname"));
        assert!(detail.is_item_editable("department"));
        assert!(detail.is_item_editable("title"));

        let req = detail.to_update_request();
        assert_eq!(req.name, "Lan Pham");
        assert!(req.allow_search);
        assert_eq!(req.privacy.department, ProfilePrivacyScope::Contact);

        assert_eq!(
            parse_allow_search_setting(&json!({
                "status": { "success": true },
                "result": { "setting_data": { "allow_search": "1" } }
            })),
            Some(true)
        );
        assert_eq!(
            parse_allow_search_setting(&json!({
                "status": { "success": true },
                "result": { "setting_data": { "allow_search": "0" } }
            })),
            Some(false)
        );

        // Legacy `_f=1` HTML-entity-escaped `<textarea>` JSON unwrapping
        let escaped = r#"<textarea>{&quot;status&quot;:{&quot;success&quot;:true},&quot;result&quot;:{}}</textarea>"#;
        let unescaped = unescape_legacy_upload_response(escaped);
        let parsed: Value = serde_json::from_str(&unescaped).expect("unescaped JSON must parse");
        assert_eq!(parsed["status"]["success"], true);

        // `send_profile_setting.php` response parsing
        let save_resp = json!({
            "status": { "success": true },
            "result": {
                "name": "Lan Pham Updated",
                "allow_search": 1,
                "orgname": "THK Holdings",
                "department": "Desktop",
                "title": "Principal Engineer",
                "address": "Tokyo",
                "url": "https://example.com",
                "email": "lan@example.com",
                "tel_organization": "03-1111",
                "tel_extension": "202",
                "tel_mobile": "090-9999",
                "introduction": "Updated bio",
                "facebook": "lan.fb",
                "twitter": "lan_tw",
                "skype": "lan.sp"
            }
        });
        let updated =
            parse_send_profile_response(&save_resp, 55001, &req, "https://www.chatwork.com")
                .expect("save response should parse");
        assert_eq!(updated.name, "Lan Pham Updated");
        assert_eq!(updated.chatwork_id, "lan_thk");
        assert_eq!(updated.department, "Desktop");
        assert_eq!(updated.tel_mobile, "090-9999");
    }
}
