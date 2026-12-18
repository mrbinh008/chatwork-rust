//! THK Multi-Level Folder Editor modal (100% parity with `src/room-folders.js`).
//!
//! Supports:
//! - `+ Thư mục con` (Create subfolder with name, parent, position, and room picker)
//! - Edit folder (name, parent, position, room membership, delete)
//! - `↳ Đổi thư mục cha` (Reparent with cycle protection + position & Up/Down sibling reorder)
//! - Full room & contact directory picker with filter pills (All / Groups / People / My Chat),
//!   accent-insensitive search, Select Filtered, Clear Selection, Reload, and pending contact notice.

use std::collections::HashSet;

use iced::widget::{
    button, checkbox, column, container, pick_list, row, rule, scrollable, space, text, text_input,
};
use iced::{Alignment, Element, Length, Padding};

use crate::domain::folders::{self, FolderNode};
use crate::domain::i18n::Strings;
use crate::domain::mention::normalize_search;
use crate::ui::icons;
use crate::ui::modals::{modal_card, resolve_strings};
use crate::ui::state::{
    FolderEditorMode, FolderEditorState, FolderRoomPickerFilter, NativeAppState, RoomType,
    UiMessage,
};
use crate::ui::theme::{self, ChatworkPalette};

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParentChoice {
    id: String,
    label: String,
}

impl std::fmt::Display for ParentChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

struct DirectoryEntry<'a> {
    room_id: Option<u64>,
    name: &'a str,
    kind: RoomType,
    available: bool,
}

pub fn view<'a>(
    state: &'a NativeAppState,
    modal: &'a FolderEditorState,
    palette: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let s = resolve_strings(state);
    let flat_tree = folders::flatten_tree(&state.folder_tree);

    let (title_icon, title_text, editing_folder_id) = match &modal.mode {
        FolderEditorMode::CreateSubfolder { parent_id } => {
            let title = if parent_id.is_empty() {
                s.add_folder.to_string()
            } else if let Some(parent) = flat_tree.iter().find(|n| n.id == *parent_id) {
                format!("{}: {}", s.add_subfolder, parent.name)
            } else {
                s.add_subfolder.to_string()
            };
            (icons::folder_plus(), title, None)
        }
        FolderEditorMode::EditFolder { folder_id } => {
            let folder_name = flat_tree
                .iter()
                .find(|n| n.id == *folder_id)
                .map(|n| n.name.as_str())
                .unwrap_or(&modal.name);
            (
                icons::folder_open(),
                format!("{}: {folder_name}", s.edit),
                Some(folder_id.as_str()),
            )
        }
        FolderEditorMode::Reparent { folder_id } => {
            let folder_name = flat_tree
                .iter()
                .find(|n| n.id == *folder_id)
                .map(|n| n.name.as_str())
                .unwrap_or(&modal.name);
            (
                icons::reparent(),
                format!("{}: {folder_name}", s.change_parent),
                Some(folder_id.as_str()),
            )
        }
    };

    let header_title = row![
        icons::icon(title_icon, 18.0, palette.accent_primary),
        text(title_text)
            .size(16)
            .font(theme::font_semibold())
            .color(palette.text_primary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut body = column![].spacing(10).width(Length::Fill).height(Length::Fill);

    if let Some(err) = &modal.error {
        body = body.push(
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

    // Folder Name input (shown for CreateSubfolder and EditFolder)
    let is_reparent = matches!(modal.mode, FolderEditorMode::Reparent { .. });
    if !is_reparent {
        body = body.push(
            column![
                text(s.folder_name)
                    .size(12)
                    .font(theme::font_semibold())
                    .color(palette.text_secondary)
                    .shaping(text::Shaping::Advanced),
                text_input(s.folder_name, &modal.name)
                    .on_input(UiMessage::FolderEditorNameChanged)
                    .padding([7, 10])
                    .size(13)
                    .width(Length::Fill)
                    .style(theme::form_input),
            ]
            .spacing(4)
            .width(Length::Fill),
        );
    }

    // Parent folder dropdown (cycle-safe!)
    let mut parent_choices = vec![ParentChoice {
        id: String::new(),
        label: s.root_folder.to_string(),
    }];
    for node in &flat_tree {
        let valid = match editing_folder_id {
            None => true,
            Some(fid) => folders::is_valid_parent(
                &state.categories,
                &state.config.folder_prefs.parents,
                fid,
                &node.id,
            ),
        };
        if valid {
            parent_choices.push(ParentChoice {
                id: node.id.clone(),
                label: node.path.clone(),
            });
        }
    }
    let selected_parent = parent_choices
        .iter()
        .find(|p| p.id == modal.parent_id)
        .cloned()
        .or_else(|| parent_choices.first().cloned());

    let parent_picker = pick_list(parent_choices, selected_parent, |choice| {
        UiMessage::FolderEditorParentChanged(choice.id)
    })
    .text_size(13)
    .padding([7, 10])
    .width(Length::Fill)
    .style(theme::chatwork_pick_list)
    .menu_style(theme::chatwork_menu);

    // Position (`pos`) + Up/Down controls
    let siblings = siblings_under(&state.folder_tree, &modal.parent_id);
    let already_in_siblings = editing_folder_id
        .map(|fid| siblings.iter().any(|s_node| s_node.id == fid))
        .unwrap_or(false);
    let max_pos = (siblings.len() + if already_in_siblings { 0 } else { 1 }).max(1);
    let current_pos = modal.position.clamp(1, max_pos);

    let mut pos_up_btn = button(text(s.folder_move_up).size(12).shaping(text::Shaping::Advanced))
        .padding([7, 10])
        .style(theme::secondary_button);
    if current_pos > 1 {
        pos_up_btn = pos_up_btn.on_press(UiMessage::FolderEditorPositionChanged(current_pos - 1));
    }

    let mut pos_down_btn =
        button(text(s.folder_move_down).size(12).shaping(text::Shaping::Advanced))
            .padding([7, 10])
            .style(theme::secondary_button);
    if current_pos < max_pos {
        pos_down_btn =
            pos_down_btn.on_press(UiMessage::FolderEditorPositionChanged(current_pos + 1));
    }

    let pos_input = text_input("1", &current_pos.to_string())
        .on_input(move |raw| {
            let parsed = raw
                .chars()
                .filter(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<usize>()
                .unwrap_or(1)
                .clamp(1, max_pos);
            UiMessage::FolderEditorPositionChanged(parsed)
        })
        .padding([7, 10])
        .size(13)
        .width(Length::Fixed(56.0))
        .style(theme::form_input);

    let parent_and_pos = row![
        column![
            text(s.parent_folder)
                .size(12)
                .font(theme::font_semibold())
                .color(palette.text_secondary)
                .shaping(text::Shaping::Advanced),
            parent_picker,
        ]
        .spacing(4)
        .width(Length::Fill),
        column![
            text(format!("{} (1–{max_pos})", s.folder_pos))
                .size(12)
                .font(theme::font_semibold())
                .color(palette.text_secondary)
                .shaping(text::Shaping::Advanced),
            row![pos_input, pos_up_btn, pos_down_btn]
                .spacing(6)
                .align_y(Alignment::Center),
        ]
        .spacing(4)
        .width(Length::Shrink),
    ]
    .spacing(12)
    .align_y(Alignment::End);

    body = body.push(parent_and_pos);

    // Sibling direct reorder list in Reparent mode (`Length::Fill` inside clamped height)
    if is_reparent {
        if !siblings.is_empty() {
            let mut sibling_col = column![].spacing(5).width(Length::Fill);
            let total = siblings.len();
            for (idx, sib) in siblings.iter().enumerate() {
                let is_target = editing_folder_id == Some(sib.id.as_str());
                let mut up_btn = button(text(s.folder_move_up).size(11))
                    .padding([4, 8])
                    .style(theme::secondary_button);
                if idx > 0 {
                    up_btn = up_btn.on_press(UiMessage::MoveFolderSibling {
                        folder_id: sib.id.clone(),
                        delta: -1,
                    });
                }
                let mut down_btn = button(text(s.folder_move_down).size(11))
                    .padding([4, 8])
                    .style(theme::secondary_button);
                if idx + 1 < total {
                    down_btn = down_btn.on_press(UiMessage::MoveFolderSibling {
                        folder_id: sib.id.clone(),
                        delta: 1,
                    });
                }

                let sib_row = container(
                    row![
                        container(
                            text(format!("#{}", idx + 1))
                                .size(11)
                                .font(theme::font_mono())
                                .color(palette.text_secondary),
                        )
                        .padding([2, 6])
                        .style(theme::muted_badge),
                        icons::icon(
                            icons::folder(),
                            14.0,
                            if is_target {
                                palette.accent_primary
                            } else {
                                palette.text_secondary
                            }
                        ),
                        container(
                            row![
                                text(&sib.name)
                                    .size(13)
                                    .font(if is_target {
                                        theme::font_bold()
                                    } else {
                                        theme::font_semibold()
                                    })
                                    .color(if is_target {
                                        palette.accent_primary
                                    } else {
                                        palette.text_primary
                                    })
                                    .wrapping(text::Wrapping::WordOrGlyph)
                                    .shaping(text::Shaping::Advanced),
                                text(format!("({} {})", sib.room_ids.len(), s.folder_rooms_unit))
                                    .size(11.5)
                                    .color(palette.text_muted),
                            ]
                            .spacing(6)
                            .align_y(Alignment::Center)
                            .wrap()
                            .vertical_spacing(2),
                        )
                        .width(Length::Fill),
                        row![up_btn, down_btn]
                            .spacing(4)
                            .align_y(Alignment::Center),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([7, 10])
                .style(if is_target {
                    theme::translation_box
                } else {
                    theme::card
                });

                sibling_col = sibling_col.push(sib_row);
            }

            body = body.push(
                column![
                    text(s.folder_reorder_hint)
                        .size(12)
                        .color(palette.text_secondary)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                    container(
                        scrollable(
                            container(sibling_col).width(Length::Fill).padding(Padding {
                                top: 6.0,
                                right: 10.0,
                                bottom: 6.0,
                                left: 6.0,
                            }),
                        )
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .direction(theme::thin_scrollbar())
                        .style(theme::thin_scrollable),
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(theme::subtle_card),
                ]
                .spacing(6)
                .width(Length::Fill)
                .height(Length::Fill),
            );
        } else {
            body = body.push(space::vertical());
        }
    } else {
        // Room & Contact Directory Picker (`Length::Fill` for CreateSubfolder and EditFolder)
        body = body.push(rule::horizontal(1).style(theme::subtle_rule));
        body = body.push(view_room_directory_picker(state, modal, palette, s));
    }

    // Local storage persistence hint
    body = body.push(
        text(s.folder_local_hint)
            .size(11.5)
            .color(palette.text_muted)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
    );

    // Footer: Delete (Edit mode) | Cancel + Save
    let mut footer = row![].spacing(8).align_y(Alignment::Center);

    if let FolderEditorMode::EditFolder { folder_id } = &modal.mode {
        footer = footer.push(
            button(
                row![
                    icons::icon(icons::trash(), 13.5, iced::Color::WHITE),
                    text(s.delete)
                        .size(12.5)
                        .font(theme::font_semibold())
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([7, 12])
            .style(theme::danger_button)
            .on_press(UiMessage::FolderEditorDelete(folder_id.clone())),
        );
    }

    let can_save = !modal.saving && (is_reparent || !modal.name.trim().is_empty());
    let mut save_btn = button(
        row![
            icons::icon(icons::check(), 14.0, palette.text_on_accent),
            text(if modal.saving { s.loading } else { s.save })
                .size(12.5)
                .font(theme::font_semibold())
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 16])
    .style(theme::primary_button);
    if can_save {
        save_btn = save_btn.on_press(UiMessage::FolderEditorSave);
    }

    footer = footer
        .push(space::horizontal())
        .push(
            button(text(s.cancel).size(12.5).shaping(text::Shaping::Advanced))
                .padding([7, 14])
                .style(theme::secondary_button)
                .on_press(UiMessage::CloseModal),
        )
        .push(save_btn);

    let target_h = if is_reparent { 520.0 } else { 680.0 };

    modal_card(
        state,
        palette,
        header_title.into(),
        body.into(),
        Some(footer.into()),
        680.0,
        target_h,
    )
}

fn view_room_directory_picker<'a>(
    state: &'a NativeAppState,
    modal: &'a FolderEditorState,
    palette: &ChatworkPalette,
    s: &'static Strings,
) -> Element<'a, UiMessage> {
    // Build directory: all loaded rooms + pending contacts without an existing direct room
    let mut existing_room_ids: HashSet<u64> = HashSet::with_capacity(state.rooms.len());
    let mut entries: Vec<DirectoryEntry<'a>> =
        Vec::with_capacity(state.rooms.len() + state.contacts.len());
    for room in &state.rooms {
        existing_room_ids.insert(room.room_id);
        entries.push(DirectoryEntry {
            room_id: Some(room.room_id),
            name: &room.name,
            kind: room.room_type,
            available: true,
        });
    }
    for contact in &state.contacts {
        if let Some(rid) = contact.room_id {
            if existing_room_ids.contains(&rid) {
                continue;
            }
            entries.push(DirectoryEntry {
                room_id: Some(rid),
                name: &contact.name,
                kind: RoomType::Direct,
                available: true,
            });
        } else {
            entries.push(DirectoryEntry {
                room_id: None,
                name: &contact.name,
                kind: RoomType::Direct,
                available: false,
            });
        }
    }

    let norm_query = normalize_search(modal.picker_search.trim());
    let filtered: Vec<&DirectoryEntry<'a>> = entries
        .iter()
        .filter(|entry| {
            let kind_ok = match modal.picker_filter {
                FolderRoomPickerFilter::All => true,
                FolderRoomPickerFilter::Groups => entry.kind == RoomType::Group,
                FolderRoomPickerFilter::People => entry.kind == RoomType::Direct,
                FolderRoomPickerFilter::MyChat => entry.kind == RoomType::My,
            };
            if !kind_ok {
                return false;
            }
            if !norm_query.is_empty() && !normalize_search(entry.name).contains(&norm_query) {
                return false;
            }
            true
        })
        .collect();

    // Wrapping filter pills + right-aligned Reload button
    let mut pills = row![].spacing(6).align_y(Alignment::Center);
    for &f in FolderRoomPickerFilter::ALL {
        let label = match f {
            FolderRoomPickerFilter::All => s.filter_all,
            FolderRoomPickerFilter::Groups => s.filter_group,
            FolderRoomPickerFilter::People => s.filter_direct,
            FolderRoomPickerFilter::MyChat => s.filter_mychat,
        };
        pills = pills.push(
            button(text(label).size(12).shaping(text::Shaping::Advanced))
                .padding([5, 10])
                .style(theme::filter_pill_button(modal.picker_filter == f))
                .on_press(UiMessage::FolderEditorFilterChanged(f)),
        );
    }

    let filter_bar = row![
        container(pills.wrap().vertical_spacing(6)).width(Length::Fill),
        button(
            row![
                icons::icon(icons::refresh(), 13.0, palette.text_primary),
                text(s.reload).size(12).shaping(text::Shaping::Advanced),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([5, 10])
        .style(theme::secondary_button)
        .on_press(UiMessage::FolderEditorReloadRooms),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // Search + bulk selection actions
    let search_input = text_input(s.search_rooms_placeholder, &modal.picker_search)
        .on_input(UiMessage::FolderEditorSearchChanged)
        .padding([7, 10])
        .size(13)
        .width(Length::Fill)
        .style(theme::search_input);

    let bulk_buttons = row![
        button(
            text(s.folder_select_filtered)
                .size(11.5)
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 9])
        .style(theme::secondary_button)
        .on_press(UiMessage::FolderEditorSelectFiltered),
        button(
            text(s.folder_clear_selection)
                .size(11.5)
                .shaping(text::Shaping::Advanced),
        )
        .padding([4, 9])
        .style(theme::secondary_button)
        .on_press(UiMessage::FolderEditorClearSelection),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(4);

    let summary_row = row![
        container(
            text(format!(
                "{}/{} {} · {} {}",
                filtered.len(),
                entries.len(),
                s.folder_items,
                modal.selected_room_ids.len(),
                s.folder_selected
            ))
            .size(12)
            .color(palette.text_secondary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill),
        bulk_buttons,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut picker_col = column![
        text(s.select_rooms)
            .size(12.5)
            .font(theme::font_semibold())
            .color(palette.text_primary)
            .shaping(text::Shaping::Advanced),
        filter_bar,
        search_input,
        summary_row,
    ]
    .spacing(7)
    .width(Length::Fill)
    .height(Length::Fill);

    if let Some(notice) = &modal.pending_contact_notice {
        picker_col = picker_col.push(
            container(
                row![
                    icons::icon(icons::alert(), 14.0, palette.warning),
                    text(notice)
                        .size(11.5)
                        .color(palette.text_secondary)
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([6, 10])
            .style(theme::edit_banner),
        );
    }

    // Room checklist (`Length::Fill` inside clamped modal height)
    let list_body: Element<'a, UiMessage> = if filtered.is_empty() {
        container(
            text(s.no_rooms_found)
                .size(12.5)
                .color(palette.text_secondary)
                .shaping(text::Shaping::Advanced),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into()
    } else {
        let mut rows = column![].spacing(4).width(Length::Fill);
        for entry in filtered {
            let is_checked = entry
                .room_id
                .map(|rid| modal.selected_room_ids.contains(&rid))
                .unwrap_or(false);

            let kind_icon = match entry.kind {
                RoomType::Group => icons::group(),
                RoomType::Direct => icons::user(),
                RoomType::My => icons::my_chat(),
            };
            let kind_sub = if !entry.available {
                s.folder_pending_contact
            } else {
                match entry.kind {
                    RoomType::Group => s.filter_group,
                    RoomType::Direct => s.filter_direct,
                    RoomType::My => s.filter_mychat,
                }
            };

            let cb = if let Some(rid) = entry.room_id.filter(|_| entry.available) {
                checkbox(is_checked)
                    .size(16.0)
                    .style(theme::chatwork_checkbox)
                    .on_toggle(move |_| UiMessage::FolderEditorToggleRoom(rid))
            } else {
                checkbox(false).size(16.0).style(theme::chatwork_checkbox)
            };

            let detail = column![
                row![
                    icons::icon(
                        kind_icon,
                        13.0,
                        if entry.available {
                            palette.text_secondary
                        } else {
                            palette.text_muted
                        }
                    ),
                    text(entry.name)
                        .size(13)
                        .color(if entry.available {
                            palette.text_primary
                        } else {
                            palette.text_muted
                        })
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .shaping(text::Shaping::Advanced),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                text(kind_sub)
                    .size(11)
                    .color(if entry.available {
                        palette.text_secondary
                    } else {
                        palette.warning
                    })
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .shaping(text::Shaping::Advanced),
            ]
            .spacing(2)
            .width(Length::Fill);

            let row_inner = container(
                row![cb, detail]
                    .spacing(10)
                    .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([7, 10])
            .style(if is_checked {
                theme::translation_box
            } else {
                theme::card
            });

            if let Some(rid) = entry.room_id.filter(|_| entry.available) {
                rows = rows.push(
                    button(row_inner)
                        .width(Length::Fill)
                        .padding(0)
                        .style(theme::ghost_button)
                        .on_press(UiMessage::FolderEditorToggleRoom(rid)),
                );
            } else {
                rows = rows.push(row_inner);
            }
        }
        scrollable(container(rows).width(Length::Fill).padding(Padding {
            top: 6.0,
            right: 10.0,
            bottom: 6.0,
            left: 6.0,
        }))
        .width(Length::Fill)
        .height(Length::Fill)
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .into()
    };

    picker_col = picker_col.push(
        container(list_body)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::subtle_card),
    );

    picker_col.into()
}

fn siblings_under<'a>(tree: &'a [FolderNode], parent_id: &str) -> &'a [FolderNode] {
    if parent_id.is_empty() {
        return tree;
    }
    fn find<'a>(nodes: &'a [FolderNode], target: &str) -> Option<&'a [FolderNode]> {
        for n in nodes {
            if n.id == target {
                return Some(&n.children);
            }
            if let Some(found) = find(&n.children, target) {
                return Some(found);
            }
        }
        None
    }
    find(tree, parent_id).unwrap_or(&[])
}
