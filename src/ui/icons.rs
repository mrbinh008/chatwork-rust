//! Inline SVG icon pack & embedded THK brand icons for Iced 0.14.
//!
//! All UI icons are crisp `24x24` stroke-based SVGs cached via [`LazyLock`] so
//! cloning handles is O(1). Brand icons keep their intrinsic multi-color palette.

use std::sync::LazyLock;

use iced::widget::svg;
use iced::{Color, ContentFit, Length};

use crate::ui::theme;

// =============================================================================
// Embedded THK Brand Icons (3 variants)
// =============================================================================

static BRAND_ORIGINAL: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(include_bytes!("../../assets/branding/icon.svg").as_slice())
});

static BRAND_SIGNATURE: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(include_bytes!("../../assets/branding/icon-signature.svg").as_slice())
});

static BRAND_DOG: LazyLock<svg::Handle> = LazyLock::new(|| {
    svg::Handle::from_memory(include_bytes!("../../assets/branding/icon-dog.svg").as_slice())
});

/// Original THK-Chat app icon.
pub fn brand_original() -> svg::Handle {
    BRAND_ORIGINAL.clone()
}

/// THK Signature app icon.
pub fn brand_signature() -> svg::Handle {
    BRAND_SIGNATURE.clone()
}

/// Dog variant app icon.
pub fn brand_dog() -> svg::Handle {
    BRAND_DOG.clone()
}

/// Resolves brand icon handle by variant key (`"original"`, `"signature"`, `"thk-signature"`, `"dog"`).
pub fn brand_handle(variant: &str) -> svg::Handle {
    match variant.trim().to_ascii_lowercase().as_str() {
        "signature" | "thk-signature" | "thk_signature" => brand_signature(),
        "dog" => brand_dog(),
        _ => brand_original(),
    }
}

/// Renders a multi-color brand icon widget at `size x size`.
pub fn brand_icon<'a>(variant: &str, size: f32) -> iced::widget::Svg<'a> {
    svg(brand_handle(variant))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .content_fit(ContentFit::Contain)
}

/// Renders a monochrome UI icon tinted with `color` at `size x size`.
pub fn icon<'a>(handle: svg::Handle, size: f32, color: Color) -> iced::widget::Svg<'a> {
    svg(handle)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .content_fit(ContentFit::Contain)
        .style(theme::svg_colored(color))
}

/// Renders a monochrome UI icon tinted with `color` at `size x size`, rotated by `rotation`.
pub fn icon_rotated<'a>(
    handle: svg::Handle,
    size: f32,
    color: Color,
    rotation: iced::Radians,
) -> iced::widget::Svg<'a> {
    icon(handle, size, color).rotation(rotation)
}

// =============================================================================
// Inline Monochrome SVG Icon Macro & Definitions
// =============================================================================

macro_rules! def_icon {
    ($fn_name:ident, $static_name:ident, $body:expr) => {
        #[allow(dead_code)]
        static $static_name: LazyLock<svg::Handle> = LazyLock::new(|| {
            svg::Handle::from_memory(
                concat!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"##,
                    $body,
                    r#"</svg>"#
                )
                .as_bytes(),
            )
        });

        #[allow(dead_code)]
        pub fn $fn_name() -> svg::Handle {
            $static_name.clone()
        }
    };
}

// Navigation & Global Header
def_icon!(
    search,
    ICON_SEARCH,
    r#"<circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/>"#
);
def_icon!(
    plus,
    ICON_PLUS,
    r#"<line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/>"#
);
def_icon!(
    plus_circle,
    ICON_PLUS_CIRCLE,
    r#"<circle cx="12" cy="12" r="10"/><line x1="12" y1="8" x2="12" y2="16"/><line x1="8" y1="12" x2="16" y2="12"/>"#
);
def_icon!(
    tasks,
    ICON_TASKS,
    r#"<path d="M9 11l3 3L22 4"/><path d="M21 12v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11"/>"#
);
def_icon!(
    contacts,
    ICON_CONTACTS,
    r#"<path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M23 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/>"#
);
def_icon!(
    bell,
    ICON_BELL,
    r#"<path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/>"#
);
def_icon!(
    bell_off,
    ICON_BELL_OFF,
    r#"<path d="M13.73 21a2 2 0 0 1-3.46 0"/><path d="M18.63 13A17.89 17.89 0 0 1 18 8"/><path d="M6.26 6.26A5.86 5.86 0 0 0 6 8c0 7-3 9-3 9h14"/><path d="M18 8a6 6 0 0 0-9.33-5"/><line x1="1" y1="1" x2="23" y2="23"/>"#
);
def_icon!(
    bookmark,
    ICON_BOOKMARK,
    r#"<path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"/>"#
);
def_icon!(
    bookmark_filled,
    ICON_BOOKMARK_FILLED,
    r##"<path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z" fill="#000"/>"##
);
def_icon!(
    settings,
    ICON_SETTINGS,
    r#"<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"/>"#
);
def_icon!(
    sun,
    ICON_SUN,
    r#"<circle cx="12" cy="12" r="5"/><line x1="12" y1="1" x2="12" y2="3"/><line x1="12" y1="21" x2="12" y2="23"/><line x1="4.22" y1="4.22" x2="5.64" y2="5.64"/><line x1="18.36" y1="18.36" x2="19.78" y2="19.78"/><line x1="1" y1="12" x2="3" y2="12"/><line x1="21" y1="12" x2="23" y2="12"/><line x1="4.22" y1="19.78" x2="5.64" y2="18.36"/><line x1="18.36" y1="5.64" x2="19.78" y2="4.22"/>"#
);
def_icon!(
    moon,
    ICON_MOON,
    r#"<path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/>"#
);
def_icon!(
    logout,
    ICON_LOGOUT,
    r#"<path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/><polyline points="16 17 21 12 16 7"/><line x1="21" y1="12" x2="9" y2="12"/>"#
);
def_icon!(
    refresh,
    ICON_REFRESH,
    r#"<polyline points="23 4 23 10 17 10"/><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"/>"#
);
def_icon!(
    close,
    ICON_CLOSE,
    r#"<line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/>"#
);
def_icon!(check, ICON_CHECK, r#"<polyline points="20 6 9 17 4 12"/>"#);

// Sidebar & Folders
def_icon!(
    folder,
    ICON_FOLDER,
    r#"<path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/>"#
);
def_icon!(
    folder_open,
    ICON_FOLDER_OPEN,
    r#"<path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/><line x1="2" y1="10" x2="22" y2="10"/>"#
);
def_icon!(
    folder_plus,
    ICON_FOLDER_PLUS,
    r#"<path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/><line x1="12" y1="11" x2="12" y2="17"/><line x1="9" y1="14" x2="15" y2="14"/>"#
);
def_icon!(
    reparent,
    ICON_REPARENT,
    r#"<polyline points="15 10 20 15 15 20"/><path d="M4 4v7a4 4 0 0 0 4 4h12"/>"#
);
def_icon!(
    chevron_right,
    ICON_CHEVRON_RIGHT,
    r#"<polyline points="9 18 15 12 9 6"/>"#
);
def_icon!(
    chevron_down,
    ICON_CHEVRON_DOWN,
    r#"<polyline points="6 9 12 15 18 9"/>"#
);
def_icon!(
    chevron_up,
    ICON_CHEVRON_UP,
    r#"<polyline points="18 15 12 9 6 15"/>"#
);
def_icon!(
    chevron_left,
    ICON_CHEVRON_LEFT,
    r#"<polyline points="15 18 9 12 15 6"/>"#
);
def_icon!(
    pin,
    ICON_PIN,
    r#"<path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16h14v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1h1V4H7v2h1a1 1 0 0 1 1 1z"/>"#
);
def_icon!(
    pin_filled,
    ICON_PIN_FILLED,
    r##"<path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16h14v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1h1V4H7v2h1a1 1 0 0 1 1 1z" fill="#000"/>"##
);
def_icon!(
    group,
    ICON_GROUP,
    r#"<path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M23 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/>"#
);
def_icon!(
    user,
    ICON_USER,
    r#"<path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/>"#
);
def_icon!(
    my_chat,
    ICON_MY_CHAT,
    r#"<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>"#
);
def_icon!(
    lock,
    ICON_LOCK,
    r#"<rect x="3" y="11" width="18" height="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>"#
);
def_icon!(
    more_horizontal,
    ICON_MORE_H,
    r##"<circle cx="12" cy="12" r="1.5" fill="#000"/><circle cx="19" cy="12" r="1.5" fill="#000"/><circle cx="5" cy="12" r="1.5" fill="#000"/>"##
);

// Room Header & Timeline
def_icon!(
    video,
    ICON_VIDEO,
    r#"<polygon points="23 7 16 12 23 17 23 7"/><rect x="1" y="5" width="15" height="14" rx="2" ry="2"/>"#
);
def_icon!(
    info_panel,
    ICON_INFO_PANEL,
    r#"<rect x="3" y="3" width="18" height="18" rx="2" ry="2"/><line x1="15" y1="3" x2="15" y2="21"/>"#
);
def_icon!(
    arrow_down,
    ICON_ARROW_DOWN,
    r#"<line x1="12" y1="5" x2="12" y2="19"/><polyline points="19 12 12 19 5 12"/>"#
);
def_icon!(
    arrow_up,
    ICON_ARROW_UP,
    r#"<line x1="12" y1="19" x2="12" y2="5"/><polyline points="5 12 12 5 19 12"/>"#
);
def_icon!(
    alert,
    ICON_ALERT,
    r#"<circle cx="12" cy="12" r="10"/><line x1="12" y1="8" x2="12" y2="12"/><line x1="12" y1="16" x2="12.01" y2="16"/>"#
);

// Message Actions
def_icon!(
    smile,
    ICON_SMILE,
    r#"<circle cx="12" cy="12" r="10"/><path d="M8 14s1.5 2 4 2 4-2 4-2"/><line x1="9" y1="9" x2="9.01" y2="9"/><line x1="15" y1="9" x2="15.01" y2="9"/>"#
);
def_icon!(
    reply,
    ICON_REPLY,
    r#"<polyline points="9 17 4 12 9 7"/><path d="M20 18v-2a4 4 0 0 0-4-4H4"/>"#
);
def_icon!(
    quote,
    ICON_QUOTE,
    r#"<path d="M3 21c3 0 7-1 7-8V5c0-1.25-.756-2.017-2-2H4c-1.25 0-2 .75-2 1.972V11c0 1.25.75 2 2 2 1 0 1 0 1 1v1c0 1-1 2-2 2s-1 .008-1 1.031V20c0 1 0 1 1 1z"/><path d="M15 21c3 0 7-1 7-8V5c0-1.25-.757-2.017-2-2h-4c-1.25 0-2 .75-2 1.972V11c0 1.25.75 2 2 2h.75c0 2.25.25 4-2.75 4v3c0 1 0 1 1 1z"/>"#
);
def_icon!(
    edit,
    ICON_EDIT,
    r#"<path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/><path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"/>"#
);
def_icon!(
    trash,
    ICON_TRASH,
    r#"<polyline points="3 6 5 6 21 6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>"#
);
def_icon!(
    link,
    ICON_LINK,
    r#"<path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>"#
);
def_icon!(
    copy,
    ICON_COPY,
    r#"<rect x="9" y="9" width="13" height="13" rx="2" ry="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>"#
);
def_icon!(
    download,
    ICON_DOWNLOAD,
    r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/>"#
);
def_icon!(
    external_link,
    ICON_EXTERNAL_LINK,
    r#"<path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/><polyline points="15 3 21 3 21 9"/><line x1="10" y1="14" x2="21" y2="3"/>"#
);

// Composer & THK Toolkit
def_icon!(
    attach,
    ICON_ATTACH,
    r#"<path d="M21.44 11.05l-9.19 9.19a6 6 0 0 1-8.49-8.49l9.19-9.19a4 4 0 0 1 5.66 5.66l-9.2 9.19a2 2 0 0 1-2.83-2.83l8.49-8.48"/>"#
);
def_icon!(
    send,
    ICON_SEND,
    r#"<line x1="22" y1="2" x2="11" y2="13"/><polygon points="22 2 15 22 11 13 2 9 22 2"/>"#
);
def_icon!(
    at_sign,
    ICON_AT_SIGN,
    r#"<circle cx="12" cy="12" r="4"/><path d="M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-3.92 7.94"/>"#
);
def_icon!(
    translate,
    ICON_TRANSLATE,
    r#"<circle cx="12" cy="12" r="10"/><line x1="2" y1="12" x2="22" y2="12"/><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/>"#
);
def_icon!(
    info_box,
    ICON_INFO_BOX,
    r#"<rect x="3" y="4" width="18" height="16" rx="2"/><line x1="12" y1="11" x2="12" y2="16"/><line x1="12" y1="8" x2="12.01" y2="8"/>"#
);
def_icon!(
    title_tag,
    ICON_TITLE_TAG,
    r#"<polyline points="4 7 4 4 20 4 20 7"/><line x1="9" y1="20" x2="15" y2="20"/><line x1="12" y1="4" x2="12" y2="20"/>"#
);
def_icon!(
    code,
    ICON_CODE,
    r#"<polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/>"#
);
def_icon!(
    hr_line,
    ICON_HR_LINE,
    r#"<line x1="3" y1="12" x2="21" y2="12"/>"#
);
def_icon!(
    preview,
    ICON_PREVIEW,
    r#"<path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z"/><circle cx="12" cy="12" r="3"/>"#
);
def_icon!(
    pull_request,
    ICON_PR,
    r#"<circle cx="18" cy="18" r="3"/><circle cx="6" cy="6" r="3"/><path d="M13 6h3a2 2 0 0 1 2 2v7"/><line x1="6" y1="9" x2="6" y2="21"/>"#
);
def_icon!(
    files,
    ICON_FILES,
    r#"<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><polyline points="14 2 14 8 20 8"/>"#
);
def_icon!(
    leave,
    ICON_LEAVE,
    r#"<rect x="3" y="4" width="18" height="18" rx="2" ry="2"/><line x1="16" y1="2" x2="16" y2="6"/><line x1="8" y1="2" x2="8" y2="6"/><line x1="3" y1="10" x2="21" y2="10"/>"#
);
def_icon!(
    image_file,
    ICON_IMAGE_FILE,
    r#"<rect x="3" y="3" width="18" height="18" rx="2" ry="2"/><circle cx="8.5" cy="8.5" r="1.5"/><polyline points="21 15 16 10 5 21"/>"#
);
def_icon!(
    upload,
    ICON_UPLOAD,
    r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="17 8 12 3 7 8"/><line x1="12" y1="3" x2="12" y2="15"/>"#
);
def_icon!(
    keyboard,
    ICON_KEYBOARD,
    r#"<rect x="2" y="4" width="20" height="16" rx="2" ry="2"/><line x1="6" y1="8" x2="6.01" y2="8"/><line x1="10" y1="8" x2="10.01" y2="8"/><line x1="14" y1="8" x2="14.01" y2="8"/><line x1="18" y1="8" x2="18.01" y2="8"/><line x1="8" y1="16" x2="16" y2="16"/>"#
);
def_icon!(
    zoom_in,
    ICON_ZOOM_IN,
    r#"<circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/><line x1="11" y1="8" x2="11" y2="14"/><line x1="8" y1="11" x2="14" y2="11"/>"#
);
def_icon!(
    zoom_out,
    ICON_ZOOM_OUT,
    r#"<circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/><line x1="8" y1="11" x2="14" y2="11"/>"#
);
def_icon!(
    expand,
    ICON_EXPAND,
    r#"<polyline points="15 3 21 3 21 9"/><polyline points="9 21 3 21 3 15"/><line x1="21" y1="3" x2="14" y2="10"/><line x1="3" y1="21" x2="10" y2="14"/>"#
);
def_icon!(
    collapse,
    ICON_COLLAPSE,
    r#"<polyline points="4 14 10 14 10 20"/><polyline points="20 10 14 10 14 4"/><line x1="14" y1="10" x2="21" y2="3"/><line x1="3" y1="21" x2="10" y2="14"/>"#
);

// AI Assistant, Scheduled Messages & Calendar View
def_icon!(
    sparkles,
    ICON_SPARKLES,
    r#"<path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9L12 3z"/><path d="M19 3v3"/><path d="M17.5 4.5h3"/><path d="M5 17v3"/><path d="M3.5 18.5h3"/>"#
);
def_icon!(
    clock,
    ICON_CLOCK,
    r#"<circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/>"#
);
def_icon!(
    calendar,
    ICON_CALENDAR,
    r#"<rect x="3" y="4" width="18" height="18" rx="2" ry="2"/><line x1="16" y1="2" x2="16" y2="6"/><line x1="8" y1="2" x2="8" y2="6"/><line x1="3" y1="10" x2="21" y2="10"/><line x1="8" y1="14" x2="8.01" y2="14"/><line x1="12" y1="14" x2="12.01" y2="14"/><line x1="16" y1="14" x2="16.01" y2="14"/><line x1="8" y1="18" x2="8.01" y2="18"/><line x1="12" y1="18" x2="12.01" y2="18"/><line x1="16" y1="18" x2="16.01" y2="18"/>"#
);
def_icon!(
    list,
    ICON_LIST,
    r#"<line x1="8" y1="6" x2="21" y2="6"/><line x1="8" y1="12" x2="21" y2="12"/><line x1="8" y1="18" x2="21" y2="18"/><line x1="3" y1="6" x2="3.01" y2="6"/><line x1="3" y1="12" x2="3.01" y2="12"/><line x1="3" y1="18" x2="3.01" y2="18"/>"#
);
def_icon!(
    edit_pencil,
    ICON_EDIT_PENCIL,
    r#"<path d="M17 3a2.828 2.828 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5L17 3z"/>"#
);
def_icon!(
    key,
    ICON_KEY,
    r#"<path d="M21 2l-2 2m-7.61 7.61a5.5 5.5 0 1 1-7.778 7.778 5.5 5.5 0 0 1 7.777-7.777zm0 0L15.5 7.5m0 0l3 3L22 7l-3-3m-3.5 3.5L19 4"/>"#
);
def_icon!(
    terminal,
    ICON_TERMINAL,
    r#"<polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/>"#
);
def_icon!(
    plug,
    ICON_PLUG,
    r#"<path d="M12 22v-5"/><path d="M9 8V2"/><path d="M15 8V2"/><path d="M18 8v5a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V8Z"/>"#
);
