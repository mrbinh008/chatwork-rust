//! THK File Manager & In-App File Previewer modal (100% parity with
//! `src/files.js` & `src/file-preview.js`).
//!
//! Features:
//! - Category filter chips (All / Images / Documents / Videos / Other) with live counts
//! - Accent-insensitive search across filename & uploader name, plus Uploader & Month filters
//! - Refresh button & streaming download progress indicator
//! - Inline image thumbnails in the file list
//! - Back-to-list in-app Previewer supporting:
//!   - Image zoom (25%..400%) & 90° solid rotation
//!   - Text / Code monospace viewer with copy
//!   - DOCX paragraph reader
//!   - PPTX slide navigator (up to 50 slides)
//!   - XLSX sheet selector & scrollable grid (up to 200 rows × 50 cols)
//!   - PDF / Video / unsupported open-in-system + Save As download

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Local};
use iced::widget::{
    button, column, container, image, pick_list, progress_bar, row, rule, scrollable, space, text,
    text_input,
};
use iced::{Alignment, ContentFit, Element, Length, Padding, Radians, Rotation};

use crate::domain::i18n::{Language, Strings};
use crate::domain::mention::normalize_search;
use crate::ui::icons;
use crate::ui::modals::{
    format_date_short, format_filesize, modal_card, resolve_language, resolve_strings,
    thin_both_scrollbars, thin_horizontal_scrollbar,
};
use crate::ui::state::{
    FileCategory, FileItem, FileManagerState, FilePreviewContent, NativeAppState, UiMessage,
    XlsxSheetData,
};
use crate::ui::theme::{self, ChatworkPalette};

const MAX_PPTX_SLIDES: usize = 50;
const MAX_XLSX_ROWS: usize = 200;
const MAX_XLSX_COLS: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
struct UploaderChoice {
    account_id: Option<u64>,
    label: String,
}

impl std::fmt::Display for UploaderChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MonthChoice {
    month: Option<String>,
    label: String,
}

impl std::fmt::Display for MonthChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

pub fn view<'a>(
    state: &'a NativeAppState,
    modal: &'a FileManagerState,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let s = resolve_strings(state);
    let lang = resolve_language(state);

    let room_badge_text = if !modal.room_name.trim().is_empty() {
        modal.room_name.clone()
    } else if let Some(room) = state.rooms.iter().find(|r| r.room_id == modal.room_id) {
        room.name.clone()
    } else {
        format!("Room #{}", modal.room_id)
    };

    let header_title = row![
        icons::icon(icons::files(), 18.0, palette.accent_primary),
        text(s.files_title)
            .size(16)
            .font(theme::font_semibold())
            .color(palette.text_primary)
            .shaping(text::Shaping::Advanced),
        container(
            text(truncate_str(&room_badge_text, 34))
                .size(11.5)
                .color(palette.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .padding([2, 8])
        .style(theme::muted_badge),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let body = if let Some(preview_file) = &modal.previewing_file {
        view_preview_pane(modal, preview_file, palette, s, lang)
    } else {
        view_list_pane(state, modal, palette, s, lang)
    };

    let footer_left: Element<'a, UiMessage> = if let Some(dl_id) = modal.downloading_file_id {
        let pct = (modal.download_progress * 100.0).clamp(0.0, 100.0);
        let dl_name = modal
            .files
            .iter()
            .find(|f| f.file_id == dl_id)
            .map(|f| f.filename.as_str())
            .unwrap_or("file");
        row![
            text(format!(
                "{}: {} ({:.0}%)",
                s.download,
                truncate_str(dl_name, 26),
                pct
            ))
            .size(11.5)
            .color(palette.text_secondary)
            .shaping(text::Shaping::Advanced),
            progress_bar(0.0..=100.0, pct)
                .girth(7.0)
                .length(Length::Fixed(120.0))
                .style(theme::chatwork_progress_bar),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    } else {
        text(format!("{} {}", modal.files.len(), s.files_returned))
            .size(11.5)
            .color(palette.text_muted)
            .shaping(text::Shaping::Advanced)
            .into()
    };

    let footer = row![
        container(footer_left).width(Length::Fill),
        button(text(s.close).size(12.5).shaping(text::Shaping::Advanced))
            .padding([7, 16])
            .style(theme::secondary_button)
            .on_press(UiMessage::CloseModal),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    modal_card(
        state,
        palette,
        header_title.into(),
        body,
        Some(footer.into()),
        860.0,
        680.0,
    )
}

fn view_list_pane<'a>(
    state: &'a NativeAppState,
    modal: &'a FileManagerState,
    palette: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    // Build dynamic uploader & month filter choices
    let mut uploader_map: HashMap<u64, String> = HashMap::new();
    let mut months: BTreeSet<String> = BTreeSet::new();
    for f in &modal.files {
        if f.account_id > 0 {
            let name = if f.uploader_name.trim().is_empty() {
                state.resolve_account_name(f.account_id)
            } else {
                f.uploader_name.clone()
            };
            uploader_map.entry(f.account_id).or_insert(name);
        }
        if let Some(ym) = file_year_month(f.upload_time) {
            months.insert(ym);
        }
    }

    let all_uploaders_label = match lang {
        Language::Vi => "Mọi người tải lên",
        Language::Ja => "すべてのアップロード者",
        Language::En => "All uploaders",
    };
    let mut uploader_choices = vec![UploaderChoice {
        account_id: None,
        label: all_uploaders_label.to_string(),
    }];
    let mut sorted_uploaders: Vec<(u64, String)> = uploader_map.into_iter().collect();
    sorted_uploaders.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    for (aid, name) in sorted_uploaders {
        uploader_choices.push(UploaderChoice {
            account_id: Some(aid),
            label: truncate_str(&name, 22),
        });
    }
    let selected_uploader = uploader_choices
        .iter()
        .find(|u| u.account_id == modal.uploader_filter)
        .cloned()
        .or_else(|| uploader_choices.first().cloned());

    let all_months_label = match lang {
        Language::Vi => "Mọi thời gian",
        Language::Ja => "すべての期間",
        Language::En => "All dates",
    };
    let mut month_choices = vec![MonthChoice {
        month: None,
        label: all_months_label.to_string(),
    }];
    for ym in months.into_iter().rev() {
        month_choices.push(MonthChoice {
            month: Some(ym.clone()),
            label: ym,
        });
    }
    let selected_month = month_choices
        .iter()
        .find(|m| m.month == modal.month_filter)
        .cloned()
        .or_else(|| month_choices.first().cloned());

    let mut refresh_btn = button(
        row![
            icons::icon(icons::refresh(), 14.0, palette.text_primary),
            text(s.refresh).size(12.5).shaping(text::Shaping::Advanced),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 12])
    .style(theme::secondary_button);
    if !modal.loading {
        refresh_btn = refresh_btn.on_press(UiMessage::FileManagerRefresh);
    }

    // Row 1: full-width search input + Refresh button (never cramped at 125%-150% zoom)
    let search_row = row![
        text_input(s.files_search_placeholder, &modal.search_query)
            .on_input(UiMessage::FileManagerSearchChanged)
            .padding([7, 10])
            .size(13)
            .width(Length::Fill)
            .style(theme::search_input),
        refresh_btn,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // Row 2: wrapping category filter chips + Uploader/Month dropdowns
    let mut chips_row = row![].spacing(6).align_y(Alignment::Center);
    for &cat in FileCategory::ALL {
        let count = if cat == FileCategory::All {
            modal.files.len()
        } else {
            modal.files.iter().filter(|f| f.category == cat).count()
        };
        let label = format!("{} ({count})", category_label(cat, s));
        let active = modal.category == cat;
        chips_row = chips_row.push(
            button(text(label).size(12).shaping(text::Shaping::Advanced))
                .padding([5, 10])
                .style(theme::filter_pill_button(active))
                .on_press(UiMessage::FileManagerCategoryChanged(cat)),
        );
    }

    let dropdowns = row![
        pick_list(uploader_choices, selected_uploader, |c| {
            UiMessage::FileManagerUploaderChanged(c.account_id)
        })
        .text_size(12)
        .padding([5, 9])
        .width(Length::Fixed(156.0))
        .style(theme::chatwork_pick_list)
        .menu_style(theme::chatwork_menu),
        pick_list(month_choices, selected_month, |c| {
            UiMessage::FileManagerMonthChanged(c.month)
        })
        .text_size(12)
        .padding([5, 9])
        .width(Length::Fixed(118.0))
        .style(theme::chatwork_pick_list)
        .menu_style(theme::chatwork_menu),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let filters_bar = row![
        container(chips_row.wrap().vertical_spacing(6)).width(Length::Fill),
        dropdowns,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // Accent-insensitive filtering
    let norm_query = normalize_search(modal.search_query.trim());
    let visible_files: Vec<&FileItem> = modal
        .files
        .iter()
        .filter(|file| {
            if modal.category != FileCategory::All && file.category != modal.category {
                return false;
            }
            if let Some(uid) = modal.uploader_filter {
                if file.account_id != uid {
                    return false;
                }
            }
            if let Some(ref month_key) = modal.month_filter {
                if file_year_month(file.upload_time).as_deref() != Some(month_key.as_str()) {
                    return false;
                }
            }
            if !norm_query.is_empty() {
                let haystack =
                    normalize_search(&format!("{} {}", file.filename, file.uploader_name));
                if !haystack.contains(&norm_query) {
                    return false;
                }
            }
            true
        })
        .collect();

    let summary_text = if modal.loading {
        s.files_loading.to_string()
    } else {
        format!(
            "{} / {} {}.",
            visible_files.len(),
            modal.files.len(),
            s.files_returned
        )
    };

    let mut content = column![
        search_row,
        filters_bar,
        text(summary_text)
            .size(12)
            .color(palette.text_secondary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(9)
    .width(Length::Fill)
    .height(Length::Fill);

    if let Some(err) = &modal.error {
        content = content.push(
            container(
                row![
                    icons::icon(icons::alert(), 15.0, palette.danger),
                    text(err)
                        .size(12.5)
                        .color(palette.danger)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([8, 12])
            .style(theme::danger_banner),
        );
    }

    content = content.push(rule::horizontal(1).style(theme::subtle_rule));

    let list_view: Element<'_, UiMessage> = if modal.loading && modal.files.is_empty() {
        container(
            column![
                icons::icon(icons::files(), 26.0, palette.accent_primary),
                text(s.files_loading)
                    .size(13)
                    .color(palette.text_secondary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into()
    } else if visible_files.is_empty() {
        container(
            column![
                icons::icon(icons::files(), 28.0, palette.text_muted),
                text(s.files_empty)
                    .size(13)
                    .color(palette.text_secondary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into()
    } else {
        let mut rows = column![].spacing(8).width(Length::Fill);
        for file in visible_files {
            rows = rows.push(render_file_row(state, modal, file, palette, s));
        }
        scrollable(container(rows).width(Length::Fill).padding(Padding {
            top: 2.0,
            right: 10.0,
            bottom: 4.0,
            left: 0.0,
        }))
        .width(Length::Fill)
        .height(Length::Fill)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .into()
    };

    content = content.push(
        container(list_view)
            .width(Length::Fill)
            .height(Length::Fill),
    );

    content.into()
}

fn render_file_row<'a>(
    state: &'a NativeAppState,
    modal: &'a FileManagerState,
    file: &'a FileItem,
    palette: &ChatworkPalette,
    s: &'static Strings,
) -> Element<'a, UiMessage> {
    let kind_icon = match file.category {
        FileCategory::Images => icons::image_file(),
        FileCategory::Videos => icons::video(),
        FileCategory::Documents => icons::files(),
        _ => icons::attach(),
    };

    let icon_badge = container(icons::icon(kind_icon, 18.0, palette.accent_primary))
        .width(Length::Fixed(36.0))
        .height(Length::Fixed(36.0))
        .center_x(Length::Fixed(36.0))
        .center_y(Length::Fixed(36.0))
        .style(theme::subtle_card);

    let uploader = if file.uploader_name.trim().is_empty() {
        if file.account_id > 0 {
            state.resolve_account_name(file.account_id)
        } else {
            s.files_unknown_uploader.to_string()
        }
    } else {
        file.uploader_name.clone()
    };

    let mut meta_parts = vec![category_label(file.category, s).to_string()];
    if file.filesize > 0 {
        meta_parts.push(format_filesize(file.filesize));
    }
    meta_parts.push(uploader);
    if file.upload_time > 0 {
        meta_parts.push(format_date_short(file.upload_time));
    }
    let meta_str = meta_parts.join(" · ");

    let name_btn = button(
        text(&file.filename)
            .size(13)
            .font(theme::font_semibold())
            .color(palette.accent_primary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    )
    .padding(0)
    .style(theme::link_button)
    .on_press(UiMessage::FileManagerSelectPreview(file.clone()));

    let mut details_col = column![
        name_btn,
        text(meta_str)
            .size(11.5)
            .color(palette.text_secondary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(3)
    .width(Length::Fill);

    // Inline image thumbnail (100% parity with src/files.js lines 127-137)
    if file.category == FileCategory::Images {
        let cached_thumb = state
            .file_preview_handle(file.file_id, file.room_id)
            .or_else(|| {
                file.thumbnail_url
                    .as_deref()
                    .and_then(|u| state.avatar_handle(u))
            })
            .or_else(|| {
                file.download_url
                    .as_deref()
                    .and_then(|u| state.avatar_handle(u))
            })
            .or_else(|| state.avatar_handle(&format!("file_thumb:{}", file.file_id)));

        if let Some(handle) = cached_thumb {
            let thumb_btn = button(
                container(
                    image(handle.clone())
                        .width(Length::Fixed(200.0))
                        .height(Length::Fixed(116.0))
                        .content_fit(ContentFit::Cover)
                        .border_radius(5.0),
                )
                .padding(2)
                .style(theme::subtle_card),
            )
            .padding(0)
            .style(theme::ghost_button)
            .on_press(UiMessage::FileManagerSelectPreview(file.clone()));
            details_col = details_col.push(thumb_btn);
        }
    }

    let is_downloading = modal.downloading_file_id == Some(file.file_id);
    if is_downloading {
        let pct = (modal.download_progress * 100.0).clamp(0.0, 100.0);
        details_col = details_col.push(
            progress_bar(0.0..=100.0, pct)
                .girth(5.0)
                .length(Length::Fixed(200.0))
                .style(theme::chatwork_progress_bar),
        );
    }

    let preview_btn = button(
        row![
            icons::icon(icons::preview(), 13.5, palette.text_primary),
            text(s.file_preview_title)
                .size(12)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 10])
    .style(theme::secondary_button)
    .on_press(UiMessage::FileManagerSelectPreview(file.clone()));

    let download_btn = button(
        row![
            icons::icon(icons::download(), 13.5, palette.text_primary),
            text(s.download).size(12).shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 10])
    .style(theme::secondary_button)
    .on_press(UiMessage::DownloadFile {
        room_id: file.room_id,
        file_id: file.file_id,
        filename: file.filename.clone(),
    });

    container(
        row![
            icon_badge,
            details_col,
            row![preview_btn, download_btn]
                .spacing(6)
                .align_y(Alignment::Center),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10, 12])
    .style(theme::card)
    .into()
}

fn view_preview_pane<'a>(
    modal: &'a FileManagerState,
    file: &'a FileItem,
    palette: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let right_actions = row![
        button(
            row![
                icons::icon(icons::external_link(), 13.5, palette.text_primary),
                text(s.file_open_external)
                    .size(12)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 11])
        .style(theme::secondary_button)
        .on_press(UiMessage::FileOpenInSystem(file.clone())),
        button(
            row![
                icons::icon(icons::download(), 13.5, palette.text_on_accent),
                text(s.download)
                    .size(12)
                    .font(theme::font_semibold())
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 13])
        .style(theme::primary_button)
        .on_press(UiMessage::DownloadFile {
            room_id: file.room_id,
            file_id: file.file_id,
            filename: file.filename.clone(),
        }),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let top_actions = row![
        button(
            row![
                icons::icon(icons::chevron_left(), 14.0, palette.text_primary),
                text(s.file_preview_back)
                    .size(12.5)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([6, 11])
        .style(theme::secondary_button)
        .on_press(UiMessage::FileManagerBackToList),
        space::horizontal(),
        right_actions,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut meta_parts = Vec::new();
    if file.filesize > 0 {
        meta_parts.push(format_filesize(file.filesize));
    }
    if !file.mime_type.trim().is_empty() {
        meta_parts.push(file.mime_type.clone());
    }
    if !file.uploader_name.trim().is_empty() {
        meta_parts.push(file.uploader_name.clone());
    }
    if file.upload_time > 0 {
        meta_parts.push(format_date_short(file.upload_time));
    }

    let title_block = column![
        text(&file.filename)
            .size(14)
            .font(theme::font_semibold())
            .color(palette.text_primary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
        text(meta_parts.join(" · "))
            .size(11.5)
            .color(palette.text_secondary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(3)
    .width(Length::Fill);

    let preview_body: Element<'a, UiMessage> = match &modal.preview_content {
        None | Some(FilePreviewContent::Loading) => container(
            column![
                icons::icon(icons::preview(), 28.0, palette.accent_primary),
                text(s.file_preview_loading)
                    .size(13)
                    .color(palette.text_secondary)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::subtle_card)
        .into(),

        Some(FilePreviewContent::Image {
            handle,
            width,
            height,
            zoom,
            rotation_deg,
        }) => view_image_preview(handle, *width, *height, *zoom, *rotation_deg, palette, s),

        Some(FilePreviewContent::Text {
            text: body_text,
            line_count,
            truncated,
        }) => view_text_preview(body_text, *line_count, *truncated, palette, s, lang),

        Some(FilePreviewContent::Docx { paragraphs }) => {
            view_docx_preview(paragraphs, palette, s)
        }

        Some(FilePreviewContent::Pptx {
            slides,
            current_slide,
        }) => view_pptx_preview(slides, *current_slide, palette, s),

        Some(FilePreviewContent::Xlsx {
            sheets,
            active_sheet,
        }) => view_xlsx_preview(sheets, *active_sheet, palette, s),

        Some(FilePreviewContent::ExternalOnly { kind_label, note }) => {
            view_external_only(file, kind_label, note, palette, s)
        }

        Some(FilePreviewContent::Error(err)) => container(
            column![
                icons::icon(icons::alert(), 30.0, palette.danger),
                text(err)
                    .size(13)
                    .color(palette.danger)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
                row![
                    button(
                        row![
                            icons::icon(icons::external_link(), 13.5, palette.text_primary),
                            text(s.file_open_external)
                                .size(12.5)
                                .shaping(text::Shaping::Advanced),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding([7, 14])
                    .style(theme::secondary_button)
                    .on_press(UiMessage::FileOpenInSystem(file.clone())),
                    button(
                        row![
                            icons::icon(icons::download(), 13.5, palette.text_on_accent),
                            text(s.download)
                                .size(12.5)
                                .font(theme::font_semibold())
                                .shaping(text::Shaping::Advanced),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding([7, 14])
                    .style(theme::primary_button)
                    .on_press(UiMessage::DownloadFile {
                        room_id: file.room_id,
                        file_id: file.file_id,
                        filename: file.filename.clone(),
                    }),
                ]
                .spacing(10)
                .wrap()
                .vertical_spacing(6),
            ]
            .spacing(12)
            .align_x(Alignment::Center)
            .max_width(520.0),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(24)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::danger_banner)
        .into(),
    };

    column![
        top_actions,
        rule::horizontal(1).style(theme::subtle_rule),
        title_block,
        container(preview_body)
            .width(Length::Fill)
            .height(Length::Fill),
    ]
    .spacing(10)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn view_image_preview<'a>(
    handle: &'a image::Handle,
    width: u32,
    height: u32,
    zoom: f32,
    rotation_deg: u16,
    palette: &ChatworkPalette,
    s: &'static Strings,
) -> Element<'a, UiMessage> {
    let clamped_zoom = zoom.clamp(0.25, 4.0);
    let zoom_out = (clamped_zoom - 0.25).max(0.25);
    let zoom_in = (clamped_zoom + 0.25).min(4.0);

    let (base_w, base_h) = if width > 0 && height > 0 {
        let w = width as f32;
        let h = height as f32;
        let fit_scale = (720.0 / w).min(360.0 / h).min(1.0);
        (w * fit_scale, h * fit_scale)
    } else {
        (540.0, 340.0)
    };
    let display_w = (base_w * clamped_zoom).max(48.0);
    let display_h = (base_h * clamped_zoom).max(48.0);

    let dims_label = if width > 0 && height > 0 {
        format!("{width} × {height} px")
    } else {
        String::new()
    };

    let zoom_buttons = row![
        button(
            row![
                icons::icon(icons::zoom_out(), 14.0, palette.text_primary),
                text(s.file_zoom_out).size(12).shaping(text::Shaping::Advanced),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([5, 9])
        .style(theme::secondary_button)
        .on_press(UiMessage::FilePreviewZoom(zoom_out)),
        button(text(format!("{}%", (clamped_zoom * 100.0).round() as u32)).size(12))
            .padding([5, 10])
            .style(theme::secondary_button)
            .on_press(UiMessage::FilePreviewZoom(1.0)),
        button(
            row![
                icons::icon(icons::zoom_in(), 14.0, palette.text_primary),
                text(s.file_zoom_in).size(12).shaping(text::Shaping::Advanced),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([5, 9])
        .style(theme::secondary_button)
        .on_press(UiMessage::FilePreviewZoom(zoom_in)),
        button(
            row![
                icons::icon(icons::refresh(), 13.5, palette.text_primary),
                text(if rotation_deg > 0 {
                    format!("{rotation_deg}°")
                } else {
                    "90°".to_string()
                })
                .size(12),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([5, 9])
        .style(theme::secondary_button)
        .on_press(UiMessage::FilePreviewRotate),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(4);

    let controls = row![
        container(zoom_buttons).width(Length::Fill),
        text(dims_label).size(11.5).color(palette.text_secondary),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let img_widget = image(handle.clone())
        .width(Length::Fixed(display_w))
        .height(Length::Fixed(display_h))
        .content_fit(ContentFit::Contain)
        .rotation(Rotation::Solid(Radians((rotation_deg as f32).to_radians())));

    let canvas = container(
        scrollable(
            container(img_widget)
                .padding(12)
                .center_x(Length::Shrink)
                .center_y(Length::Shrink),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .direction(thin_both_scrollbars())
        .style(theme::thin_scrollable),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::subtle_card);

    column![controls, canvas]
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_text_preview<'a>(
    body_text: &'a str,
    line_count: usize,
    truncated: bool,
    palette: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let lines_label = match lang {
        Language::Vi => format!("{line_count} dòng"),
        Language::Ja => format!("{line_count}行"),
        Language::En => format!("{line_count} lines"),
    };
    let trunc_label = match lang {
        Language::Vi => "Đã cắt bớt để xem nhanh",
        Language::Ja => "プレビュー用に一部省略されました",
        Language::En => "Truncated for preview",
    };

    let mut header = row![text(lines_label)
        .size(12)
        .color(palette.text_secondary)
        .shaping(text::Shaping::Advanced)]
    .spacing(8)
    .align_y(Alignment::Center);

    if truncated {
        header = header.push(
            container(
                text(trunc_label)
                    .size(11)
                    .color(palette.warning)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([2, 7])
            .style(theme::muted_badge),
        );
    }

    header = header.push(space::horizontal()).push(
        button(
            row![
                icons::icon(icons::copy(), 13.0, palette.text_primary),
                text(s.copy).size(12).shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([4, 10])
        .style(theme::secondary_button)
        .on_press(UiMessage::CopyPlainText(body_text.to_string())),
    );

    let display = if body_text.is_empty() {
        s.file_preview_empty_text
    } else {
        body_text
    };

    let code_area = container(
        scrollable(
            container(
                text(display)
                    .size(12.5)
                    .font(theme::font_mono())
                    .color(palette.text_primary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding(12),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .direction(thin_both_scrollbars())
        .style(theme::thin_scrollable),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::code_block);

    column![header, code_area]
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_docx_preview<'a>(
    paragraphs: &'a [String],
    palette: &ChatworkPalette,
    s: &'static Strings,
) -> Element<'a, UiMessage> {
    let header = row![
        container(
            text(s.file_preview_basic_office)
                .size(11.5)
                .color(palette.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill),
        button(
            row![
                icons::icon(icons::copy(), 13.0, palette.text_primary),
                text(s.copy).size(12).shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([4, 10])
        .style(theme::secondary_button)
        .on_press(UiMessage::CopyPlainText(paragraphs.join("\n"))),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let doc_body: Element<'a, UiMessage> = if paragraphs.is_empty() {
        container(
            text(s.file_preview_empty_text)
                .size(13)
                .color(palette.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .padding(20)
        .into()
    } else {
        let mut col = column![].spacing(8).width(Length::Fill).padding(Padding {
            top: 14.0,
            right: 16.0,
            bottom: 14.0,
            left: 14.0,
        });
        for para in paragraphs {
            col = col.push(
                text(para)
                    .size(13)
                    .color(palette.text_primary)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            );
        }
        col.into()
    };

    let box_view = container(
        scrollable(doc_body)
            .width(Length::Fill)
            .height(Length::Fill)
            .direction(theme::thin_scrollbar())
            .style(theme::thin_scrollable),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::card);

    column![header, box_view]
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_pptx_preview<'a>(
    slides: &'a [(usize, String)],
    current_slide: usize,
    palette: &ChatworkPalette,
    s: &'static Strings,
) -> Element<'a, UiMessage> {
    let capped_len = slides.len().min(MAX_PPTX_SLIDES);
    let capped = &slides[..capped_len];

    if capped.is_empty() {
        return container(
            text(s.file_preview_empty_text)
                .size(13)
                .color(palette.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::subtle_card)
        .into();
    }

    let idx = current_slide.min(capped.len().saturating_sub(1));
    let (slide_no, ref slide_text) = capped[idx];

    let mut prev_btn = button(icons::icon(icons::chevron_left(), 14.0, palette.text_primary))
        .padding([5, 9])
        .style(theme::secondary_button);
    if idx > 0 {
        prev_btn = prev_btn.on_press(UiMessage::FilePreviewPptxSlide(idx - 1));
    }

    let mut next_btn = button(icons::icon(icons::chevron_right(), 14.0, palette.text_primary))
        .padding([5, 9])
        .style(theme::secondary_button);
    if idx + 1 < capped.len() {
        next_btn = next_btn.on_press(UiMessage::FilePreviewPptxSlide(idx + 1));
    }

    let nav_row = row![
        prev_btn,
        text(format!(
            "{} {} / {}",
            s.file_preview_slide,
            slide_no,
            capped.len()
        ))
        .size(12.5)
        .font(theme::font_semibold()),
        next_btn,
        space::horizontal(),
        button(
            row![
                icons::icon(icons::copy(), 13.0, palette.text_primary),
                text(s.copy).size(12).shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([4, 9])
        .style(theme::secondary_button)
        .on_press(UiMessage::CopyPlainText(slide_text.clone())),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // Quick slide selector strip (up to 50 slides)
    let mut strip = row![].spacing(4).padding([2, 2]);
    for (i, (num, _)) in capped.iter().enumerate() {
        strip = strip.push(
            button(text(format!("{num}")).size(11.5))
                .padding([3, 8])
                .style(theme::filter_pill_button(i == idx))
                .on_press(UiMessage::FilePreviewPptxSlide(i)),
        );
    }

    let strip_scroll = scrollable(strip)
        .width(Length::Fill)
        .direction(thin_horizontal_scrollbar())
        .style(theme::thin_scrollable);

    let slide_display = if slide_text.trim().is_empty() {
        s.file_preview_empty_text
    } else {
        slide_text.as_str()
    };

    let slide_card = container(
        scrollable(
            container(
                column![
                    text(format!("{} {slide_no}", s.file_preview_slide))
                        .size(13)
                        .font(theme::font_bold())
                        .color(palette.accent_primary)
                        .shaping(text::Shaping::Advanced),
                    rule::horizontal(1).style(theme::subtle_rule),
                    text(slide_display)
                        .size(13)
                        .color(palette.text_primary)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(10)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding(Padding {
                top: 14.0,
                right: 16.0,
                bottom: 14.0,
                left: 14.0,
            }),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::card);

    column![nav_row, strip_scroll, slide_card]
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_xlsx_preview<'a>(
    sheets: &'a [XlsxSheetData],
    active_sheet: usize,
    palette: &ChatworkPalette,
    s: &'static Strings,
) -> Element<'a, UiMessage> {
    if sheets.is_empty() {
        return container(
            text(s.file_preview_empty_text)
                .size(13)
                .color(palette.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(theme::subtle_card)
        .into();
    }

    let idx = active_sheet.min(sheets.len().saturating_sub(1));
    let sheet = &sheets[idx];

    // Sheet selector tabs
    let mut tabs_row = row![].spacing(6).padding([2, 2]);
    for (i, sh) in sheets.iter().enumerate() {
        let label = if sh.name.trim().is_empty() {
            format!("{} {}", s.file_preview_sheet, i + 1)
        } else {
            sh.name.clone()
        };
        tabs_row = tabs_row.push(
            button(text(label).size(12).shaping(text::Shaping::Advanced))
                .padding([5, 11])
                .style(theme::filter_pill_button(i == idx))
                .on_press(UiMessage::FilePreviewXlsxSheet(i)),
        );
    }

    let tabs_scroll = scrollable(tabs_row)
        .width(Length::Fill)
        .direction(thin_horizontal_scrollbar())
        .style(theme::thin_scrollable);

    let hint_line = text(format!(
        "{} {}",
        s.file_preview_basic_office, s.file_preview_xlsx_limit
    ))
    .size(11.5)
    .color(palette.text_secondary)
    .wrapping(text::Wrapping::WordOrGlyph)
    .shaping(text::Shaping::Advanced);

    let capped_rows = &sheet.rows[..sheet.rows.len().min(MAX_XLSX_ROWS)];
    let col_count = capped_rows
        .iter()
        .map(|r| r.len())
        .max()
        .unwrap_or(0)
        .min(MAX_XLSX_COLS);

    let grid_content: Element<'a, UiMessage> = if capped_rows.is_empty() || col_count == 0 {
        container(
            text(s.file_preview_empty_text)
                .size(13)
                .color(palette.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .padding(20)
        .into()
    } else {
        let mut table = column![].spacing(0);

        // Header row: #, A, B, C...
        let mut hdr = row![
            container(
                text("#")
                    .size(11)
                    .font(theme::font_bold())
                    .color(palette.text_secondary),
            )
            .width(Length::Fixed(42.0))
            .padding([5, 6])
            .center_x(Length::Fixed(42.0))
            .style(theme::subtle_card)
        ]
        .spacing(0);

        for c in 0..col_count {
            hdr = hdr.push(
                container(
                    text(excel_col_name(c))
                        .size(11)
                        .font(theme::font_bold())
                        .color(palette.text_secondary),
                )
                .width(Length::Fixed(120.0))
                .padding([5, 8])
                .style(theme::subtle_card),
            );
        }
        table = table.push(hdr);

        for (r_idx, r) in capped_rows.iter().enumerate() {
            let mut row_w = row![
                container(
                    text(format!("{}", r_idx + 1))
                        .size(11)
                        .color(palette.text_muted),
                )
                .width(Length::Fixed(42.0))
                .padding([5, 6])
                .center_x(Length::Fixed(42.0))
                .style(theme::subtle_card)
            ]
            .spacing(0);

            for c in 0..col_count {
                let val = r.get(c).map(String::as_str).unwrap_or("");
                row_w = row_w.push(
                    container(
                        text(val)
                            .size(12)
                            .color(palette.text_primary)
                            .shaping(text::Shaping::Advanced),
                    )
                    .width(Length::Fixed(120.0))
                    .padding([5, 8])
                    .clip(true)
                    .style(theme::card),
                );
            }
            table = table.push(row_w);
        }
        table.into()
    };

    let grid_scroll = container(
        scrollable(grid_content)
            .width(Length::Fill)
            .height(Length::Fill)
            .direction(thin_both_scrollbars())
            .style(theme::thin_scrollable),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::subtle_card);

    column![tabs_scroll, hint_line, grid_scroll]
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_external_only<'a>(
    file: &'a FileItem,
    kind_label: &'a str,
    note: &'a str,
    palette: &ChatworkPalette,
    s: &'static Strings,
) -> Element<'a, UiMessage> {
    let icon_handle = match file.category {
        FileCategory::Videos => icons::video(),
        FileCategory::Documents => icons::files(),
        FileCategory::Images => icons::image_file(),
        _ => icons::attach(),
    };

    let display_note = if note.trim().is_empty() {
        s.file_preview_unsupported
    } else {
        note
    };

    container(
        column![
            icons::icon(icon_handle, 40.0, palette.accent_primary),
            container(
                text(kind_label)
                    .size(12)
                    .font(theme::font_semibold())
                    .color(palette.accent_primary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([3, 10])
            .style(theme::reply_pill),
            text(display_note)
                .size(13)
                .color(palette.text_secondary)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
            row![
                button(
                    row![
                        icons::icon(icons::external_link(), 14.0, palette.text_on_accent),
                        text(s.file_open_external)
                            .size(13)
                            .font(theme::font_semibold())
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([9, 16])
                .style(theme::primary_button)
                .on_press(UiMessage::FileOpenInSystem(file.clone())),
                button(
                    row![
                        icons::icon(icons::download(), 14.0, palette.text_primary),
                        text(s.download).size(13).shaping(text::Shaping::Advanced),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([9, 16])
                .style(theme::secondary_button)
                .on_press(UiMessage::DownloadFile {
                    room_id: file.room_id,
                    file_id: file.file_id,
                    filename: file.filename.clone(),
                }),
            ]
            .spacing(10)
            .wrap()
            .vertical_spacing(6),
        ]
        .spacing(12)
        .align_x(Alignment::Center)
        .max_width(520.0),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(24)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .style(theme::subtle_card)
    .into()
}

fn category_label(cat: FileCategory, s: &'static Strings) -> &'static str {
    match cat {
        FileCategory::All => s.files_all,
        FileCategory::Images => s.files_image,
        FileCategory::Documents => s.files_document,
        FileCategory::Videos => s.files_video,
        FileCategory::Other => s.files_other,
    }
}

fn file_year_month(raw_ts: i64) -> Option<String> {
    if raw_ts <= 0 {
        return None;
    }
    let secs = if raw_ts > 1_000_000_000_000 {
        raw_ts / 1000
    } else {
        raw_ts
    };
    DateTime::from_timestamp(secs, 0)
        .map(|dt| dt.with_timezone(&Local).format("%Y-%m").to_string())
}

fn excel_col_name(mut col: usize) -> String {
    let mut out = String::new();
    loop {
        let rem = col % 26;
        out.insert(0, (b'A' + rem as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    out
}

fn truncate_str(input: &str, max_chars: usize) -> String {
    let mut chars = input.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}
