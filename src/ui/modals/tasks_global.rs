//! Global My Tasks, Bookmarks, and Create/Edit Task modals (Iced 0.14).
//!
//! Covers both `ActiveModal::TasksAndBookmarks` (`view`) and
//! `ActiveModal::TaskEditor` (`view_task_editor`) matching 100% Web Chatwork.

use std::collections::{HashMap, HashSet};

use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone};
use iced::widget::{
    button, checkbox, column, container, image, row, rule, scrollable, space, text, text_editor,
    text_input, tooltip, Row,
};
use iced::{Alignment, Background, Border, ContentFit, Element, Length, Padding, Shadow};

use crate::domain::bbcode;
use crate::domain::i18n::{self, Language, LanguageSetting, Strings};
use crate::domain::mention;
use crate::ui::icons;
use crate::ui::message_card;
use crate::ui::state::{
    BookmarkItem, NativeAppState, TaskEditorModalState, TaskItem, TaskLimitType, TaskStatus,
    TasksGlobalModalState, TasksGlobalTab, TasksGlobalViewMode, UiMessage,
};
use crate::ui::theme::{self, ChatworkPalette};

/// Render `ActiveModal::TasksAndBookmarks` (Assigned to me / Created by me / Done / Bookmarks).
pub fn view<'a>(
    state: &'a NativeAppState,
    modal: &'a TasksGlobalModalState,
) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let lang = resolve_language(state);
    let s = i18n::strings(lang);
    let my_id = state.my_account_id();

    let all_tasks = collect_tasks(state, modal);
    let all_bookmarks = collect_bookmarks(state, modal);

    let assigned_count = all_tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Open && (my_id == 0 || t.assignee_account_id == my_id))
        .count();
    let created_count = all_tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Open && my_id != 0 && t.assigned_by_account_id == my_id)
        .count();
    let done_count = all_tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Done)
        .count();
    let bookmark_count = all_bookmarks.len();

    // Header (switches icon, title & badge dynamically when viewing Bookmarks)
    let is_bookmarks_tab = modal.active_tab == TasksGlobalTab::Bookmarks;
    let is_calendar_view = !is_bookmarks_tab && modal.view_mode == TasksGlobalViewMode::Calendar;

    let default_room_id = state
        .active_room_id
        .or_else(|| state.rooms.first().map(|r| r.room_id));

    let header_icon = if is_bookmarks_tab {
        icons::icon(icons::bookmark(), 18.0, p.accent_primary)
    } else {
        icons::icon(icons::tasks(), 18.0, p.accent_primary)
    };
    let header_title_str = if is_bookmarks_tab {
        bookmarks_modal_title(lang)
    } else {
        s.my_tasks
    };
    let header_badge_count = if is_bookmarks_tab {
        bookmark_count
    } else {
        assigned_count
    };

    let mut header_row = row![
        header_icon,
        text(header_title_str)
            .size(16)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if header_badge_count > 0 {
        header_row = header_row.push(
            container(
                text(header_badge_count.to_string())
                    .size(11)
                    .font(theme::font_bold()),
            )
            .padding([2, 7])
            .style(theme::unread_badge),
        );
    }

    header_row = header_row.push(space::horizontal());

    if !is_bookmarks_tab {
        if let Some(rid) = default_room_id {
            header_row = header_row.push(
                button(
                    row![
                        icons::icon(icons::plus(), 13.0, p.text_on_accent),
                        text(s.create_task)
                            .size(12)
                            .font(theme::font_semibold())
                            .shaping(text::Shaping::Advanced),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding([6, 11])
                .style(theme::primary_button)
                .on_press(UiMessage::OpenCreateTaskModal(rid)),
            );
        }
    }

    header_row = header_row
        .push(
            tooltip(
                button(icons::icon(icons::refresh(), 15.0, p.text_secondary))
                    .padding(6)
                    .style(theme::ghost_button)
                    .on_press(UiMessage::OpenTasksGlobalModal(modal.active_tab)),
                container(text(s.refresh).size(11))
                    .padding([4, 8])
                    .style(theme::tooltip_box),
                tooltip::Position::Bottom,
            ),
        )
        .push(close_icon_button(&p, s.close));

    let header = container(header_row)
        .width(Length::Fill)
        .padding([12, 18]);

    // Wrapping tabs bar + segmented List/Calendar toggle (shown on all Task tabs)
    let tabs = Row::with_children(vec![
        tab_pill(
            s.task_assigned_to_me,
            assigned_count,
            modal.active_tab == TasksGlobalTab::AssignedToMe,
            TasksGlobalTab::AssignedToMe,
        ),
        tab_pill(
            s.task_created_by_me,
            created_count,
            modal.active_tab == TasksGlobalTab::CreatedByMe,
            TasksGlobalTab::CreatedByMe,
        ),
        tab_pill(
            s.task_done,
            done_count,
            modal.active_tab == TasksGlobalTab::Completed,
            TasksGlobalTab::Completed,
        ),
        tab_pill(
            s.bookmarks,
            bookmark_count,
            modal.active_tab == TasksGlobalTab::Bookmarks,
            TasksGlobalTab::Bookmarks,
        ),
    ])
    .spacing(6)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let tabs_bar: Element<'a, UiMessage> = if is_bookmarks_tab {
        tabs.into()
    } else {
        let view_toggle = container(
            row![
                view_mode_segment(
                    icons::list(),
                    list_view_label(lang),
                    modal.view_mode == TasksGlobalViewMode::List,
                    TasksGlobalViewMode::List,
                    &p,
                ),
                view_mode_segment(
                    icons::calendar(),
                    calendar_view_label(lang),
                    modal.view_mode == TasksGlobalViewMode::Calendar,
                    TasksGlobalViewMode::Calendar,
                    &p,
                ),
            ]
            .spacing(2)
            .align_y(Alignment::Center),
        )
        .padding(2)
        .style(theme::subtle_card);

        row![container(tabs).width(Length::Fill), view_toggle]
            .spacing(10)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
    };

    // Search bar
    let search_bar = row![
        icons::icon(icons::search(), 14.0, p.text_muted),
        text_input(s.search, &modal.search_query)
            .on_input(UiMessage::TasksGlobalSearchChanged)
            .padding([6, 10])
            .size(13)
            .width(Length::Fill)
            .style(theme::search_input),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut top_controls = column![tabs_bar, search_bar]
        .spacing(10)
        .width(Length::Fill);

    if let Some(err) = &modal.error {
        top_controls = top_controls.push(error_banner(err, &p));
    }

    let query_norm = normalize_search(&modal.search_query);

    // Main body (Bookmarks list / Tasks list / Interactive Monthly Calendar)
    let (body_content, shown_count): (Element<'a, UiMessage>, usize) = if modal.loading
        && all_tasks.is_empty()
        && all_bookmarks.is_empty()
    {
        (loading_box(s.loading, &p), 0)
    } else if is_bookmarks_tab {
        let filtered: Vec<&BookmarkItem> = all_bookmarks
            .into_iter()
            .filter(|b| {
                if query_norm.is_empty() {
                    true
                } else {
                    normalize_search(&b.body).contains(&query_norm)
                        || normalize_search(&b.room_name).contains(&query_norm)
                        || normalize_search(&b.sender_name).contains(&query_norm)
                }
            })
            .collect();
        let count = filtered.len();
        if filtered.is_empty() {
            (
                empty_box(icons::bookmark(), empty_bookmarks_label(lang), &p),
                0,
            )
        } else {
            let mut list = column![].spacing(8).width(Length::Fill);
            for bm in filtered {
                list = list.push(bookmark_card(state, bm, &p, s, lang));
            }
            (list.into(), count)
        }
    } else {
        let mut filtered: Vec<&TaskItem> = all_tasks
            .into_iter()
            .filter(|t| match modal.active_tab {
                TasksGlobalTab::AssignedToMe => {
                    t.status == TaskStatus::Open && (my_id == 0 || t.assignee_account_id == my_id)
                }
                TasksGlobalTab::CreatedByMe => {
                    t.status == TaskStatus::Open
                        && my_id != 0
                        && t.assigned_by_account_id == my_id
                }
                TasksGlobalTab::Completed => t.status == TaskStatus::Done,
                TasksGlobalTab::Bookmarks => false,
            })
            .filter(|t| {
                if query_norm.is_empty() {
                    true
                } else {
                    normalize_search(&t.body).contains(&query_norm)
                        || normalize_search(&t.room_name).contains(&query_norm)
                        || normalize_search(&t.assignee_name).contains(&query_norm)
                        || normalize_search(&t.assigned_by_name).contains(&query_norm)
                }
            })
            .collect();

        // Sort open tasks with deadlines first (earliest/overdue on top)
        filtered.sort_by_key(|t| (t.limit_time.is_none(), t.limit_time.unwrap_or(i64::MAX)));

        let count = filtered.len();
        if is_calendar_view {
            (
                render_tasks_calendar_view(
                    state,
                    modal,
                    &filtered,
                    default_room_id,
                    &p,
                    s,
                    lang,
                ),
                count,
            )
        } else if filtered.is_empty() {
            (empty_box(icons::tasks(), s.no_tasks, &p), 0)
        } else {
            let now_ts = Local::now().timestamp();
            let mut list = column![].spacing(8).width(Length::Fill);
            for task in filtered {
                list = list.push(task_card(state, task, now_ts, &p, s, lang));
            }
            (list.into(), count)
        }
    };

    let scrollable_list = scrollable(
        container(body_content)
            .width(Length::Fill)
            .padding(Padding {
                top: 2.0,
                right: 8.0,
                bottom: 4.0,
                left: 0.0,
            }),
    )
    .direction(theme::thin_scrollbar())
    .style(theme::thin_scrollable)
    .width(Length::Fill)
    .height(Length::Fill);

    let body = container(
        column![top_controls, scrollable_list]
            .spacing(12)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .padding([14, 18])
    .width(Length::Fill)
    .height(Length::Fill);

    // Footer
    let footer_label = if modal.loading {
        s.loading.to_string()
    } else {
        format!("{shown_count} {}", s.folder_items)
    };
    let footer = container(
        row![
            text(footer_label).size(12).color(p.text_secondary),
            space::horizontal(),
            button(text(s.close).size(13))
                .padding([7, 16])
                .style(theme::secondary_button)
                .on_press(UiMessage::CloseModal),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10, 18]);

    let (target_w, target_h) = if is_calendar_view {
        (880.0, 690.0)
    } else {
        (700.0, 620.0)
    };
    let (card_w, card_h) = clamp_modal_bounds(state, target_w, target_h);

    container(
        column![
            header,
            rule::horizontal(1).style(theme::subtle_rule),
            body,
            rule::horizontal(1).style(theme::subtle_rule),
            footer,
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fixed(card_w))
    .height(Length::Fixed(card_h))
    .clip(true)
    .style(theme::modal_card)
    .into()
}

/// Render `ActiveModal::TaskEditor` (Create / Edit Task modal with multi-select assignees & due date/time).
pub fn view_task_editor<'a>(
    state: &'a NativeAppState,
    modal: &'a TaskEditorModalState,
) -> Element<'a, UiMessage> {
    let p = theme::palette(state.is_dark());
    let lang = resolve_language(state);
    let s = i18n::strings(lang);

    let room_name = state
        .rooms
        .iter()
        .find(|r| r.room_id == modal.room_id)
        .map(|r| r.name.as_str())
        .unwrap_or("Room");

    let modal_title = if modal.task_id.is_some() {
        edit_task_label(lang)
    } else {
        s.create_task
    };

    // Header
    let header = container(
        row![
            icons::icon(icons::tasks(), 18.0, p.accent_primary),
            text(modal_title)
                .size(16)
                .font(theme::font_semibold())
                .color(p.text_primary),
            container(
                text(truncate_chars(room_name, 28))
                    .size(11)
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced)
            )
            .padding([2, 8])
            .style(theme::muted_badge),
            space::horizontal(),
            close_icon_button(&p, s.close),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([12, 18]);

    // Task Body editor
    let editor = text_editor(&modal.body)
        .id(super::super::task_editor_body_id())
        .font(theme::active_ui_font())
        .key_binding(move |key_press| {
            if state.ime_composing {
                return None;
            }
            crate::ui::composer::editor_text_binding(key_press, UiMessage::TaskEditorBodyAction)
        })
        .placeholder(s.task_body_placeholder)
        .on_action(UiMessage::TaskEditorBodyAction)
        .height(Length::Fixed(96.0))
        .padding(10)
        .size(13)
        .style(theme::composer_editor);
    #[cfg(target_os = "macos")]
    let editor = super::super::macos_input::editor(
        editor,
        &modal.body,
        super::super::macos_input::Editor::Task,
    );
    let body_section = column![
        text(task_content_label(lang))
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_secondary),
        editor,
    ]
    .spacing(6)
    .width(Length::Fill);

    // Multi-select Assignees with live accent-insensitive search & selected chips
    let candidates = collect_assignee_candidates(state, modal.room_id);
    let total_candidates = candidates.len();
    let selected_count = modal.assignee_ids.len();
    let search_trimmed = modal.assignee_search.trim();
    let is_searching = !search_trimmed.is_empty();
    let filtered_candidates = filter_assignee_candidates(&candidates, search_trimmed, &modal.assignee_ids);
    let matched_count = filtered_candidates.len();

    let mut assignees_header = row![
        text(s.task_assignees)
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_secondary),
        container(
            text(selected_assignees_badge(lang, selected_count))
                .size(11)
                .font(theme::font_semibold())
                .color(if selected_count > 0 {
                    p.accent_primary
                } else {
                    p.text_muted
                })
        )
        .padding([2, 8])
        .style(theme::muted_badge),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if is_searching && total_candidates > 0 {
        assignees_header = assignees_header.push(space::horizontal()).push(
            text(format!("{matched_count} / {total_candidates}"))
                .size(11)
                .color(p.text_muted),
        );
    }

    // Removable chips strip for currently selected assignees (preserved across searches)
    let selected_chips: Option<Element<'a, UiMessage>> = if modal.assignee_ids.is_empty() {
        None
    } else {
        let mut selected_list: Vec<(u64, String, String)> = modal
            .assignee_ids
            .iter()
            .map(|&aid| {
                if let Some(c) = candidates.iter().find(|c| c.account_id == aid) {
                    (aid, c.name.clone(), c.avatar_url.clone())
                } else {
                    (aid, state.resolve_account_name(aid), String::new())
                }
            })
            .collect();
        selected_list.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));

        let mut chips: Vec<Element<'a, UiMessage>> = Vec::with_capacity(selected_list.len());
        let chip_bg = p.accent_soft;
        let chip_border = p.accent_primary;
        let chip_text = p.text_primary;
        let chip_close = p.text_secondary;
        for (aid, name, avatar_url) in selected_list {
            chips.push(
                container(
                    row![
                        avatar_widget(state, aid, &name, &avatar_url, 18.0),
                        text(name).size(11.5).font(theme::font_semibold()).color(chip_text),
                        button(icons::icon(icons::close(), 11.0, chip_close))
                            .padding(2)
                            .style(theme::ghost_button)
                            .on_press(UiMessage::TaskEditorToggleAssignee(aid)),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding([3, 7])
                .style(move |_theme: &iced::Theme| container::Style {
                    background: Some(Background::Color(chip_bg)),
                    text_color: Some(chip_text),
                    border: Border {
                        color: chip_border,
                        width: 1.0,
                        radius: 14.0.into(),
                    },
                    ..Default::default()
                })
                .into(),
            );
        }

        Some(
            container(
                scrollable(
                    container(
                        Row::with_children(chips)
                            .spacing(6)
                            .align_y(Alignment::Center)
                            .wrap()
                            .vertical_spacing(6),
                    )
                    .width(Length::Fill),
                )
                .direction(theme::thin_scrollbar())
                .style(theme::thin_scrollable)
                .width(Length::Fill)
                .height(Length::Shrink),
            )
            .max_height(76.0)
            .width(Length::Fill)
            .into(),
        )
    };

    // Search input above assignee list
    let mut assignee_search_bar = row![
        icons::icon(icons::search(), 14.0, p.text_muted),
        text_input(assignee_search_placeholder(lang), &modal.assignee_search)
            .on_input(UiMessage::TaskEditorAssigneeSearchChanged)
            .padding([6, 10])
            .size(12.5)
            .width(Length::Fill)
            .style(theme::search_input),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if is_searching {
        assignee_search_bar = assignee_search_bar.push(
            tooltip(
                button(icons::icon(icons::close(), 13.0, p.text_secondary))
                    .padding(5)
                    .style(theme::ghost_button)
                    .on_press(UiMessage::TaskEditorAssigneeSearchChanged(String::new())),
                container(text(s.clear).size(11))
                    .padding([4, 8])
                    .style(theme::tooltip_box),
                tooltip::Position::Top,
            ),
        );
    }

    let assignees_list: Element<'a, UiMessage> = if candidates.is_empty() {
        container(
            text(s.no_contacts)
                .size(12)
                .color(p.text_muted),
        )
        .padding(12)
        .width(Length::Fill)
        .style(theme::subtle_card)
        .into()
    } else if filtered_candidates.is_empty() {
        container(
            column![
                text(assignee_no_match_label(lang, search_trimmed))
                    .size(12)
                    .color(p.text_muted),
                button(text(clear_search_label(lang)).size(11.5))
                    .padding([4, 10])
                    .style(theme::secondary_button)
                    .on_press(UiMessage::TaskEditorAssigneeSearchChanged(String::new())),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .center_x(Length::Fill)
        .padding(16)
        .width(Length::Fill)
        .style(theme::subtle_card)
        .into()
    } else {
        let mut rows_col = column![].spacing(4).width(Length::Fill);
        for cand in filtered_candidates {
            let is_selected = modal.assignee_ids.contains(&cand.account_id);
            let aid = cand.account_id;
            let mut label_col = column![text(cand.name.clone()).size(13).color(p.text_primary)]
                .spacing(1)
                .width(Length::Fill);

            let sub = format_candidate_sub(&cand.chatwork_id, &cand.org);
            if !sub.is_empty() {
                label_col = label_col.push(text(sub).size(10.5).color(p.text_muted));
            }

            let mut row_items = row![
                checkbox(is_selected)
                    .on_toggle(move |_| UiMessage::TaskEditorToggleAssignee(aid))
                    .size(16)
                    .style(theme::chatwork_checkbox),
                avatar_widget(state, aid, &cand.name, &cand.avatar_url, 24.0),
                label_col,
            ]
            .spacing(8)
            .align_y(Alignment::Center);

            if let Some(badge) = cand.role_label {
                row_items = row_items.push(
                    container(text(badge).size(10).color(p.text_secondary))
                        .padding([2, 6])
                        .style(theme::muted_badge),
                );
            }

            rows_col = rows_col.push(
                button(row_items)
                    .width(Length::Fill)
                    .padding([6, 8])
                    .style(theme::mention_item_button(is_selected))
                    .on_press(UiMessage::TaskEditorToggleAssignee(aid)),
            );
        }

        container(
            scrollable(rows_col)
                .direction(theme::thin_scrollbar())
                .style(theme::thin_scrollable)
                .width(Length::Fill)
                .height(Length::Shrink),
        )
        .max_height(185.0)
        .padding(6)
        .width(Length::Fill)
        .style(theme::subtle_card)
        .into()
    };

    let mut assignees_section = column![assignees_header].spacing(8).width(Length::Fill);
    if let Some(chips_el) = selected_chips {
        assignees_section = assignees_section.push(chips_el);
    }
    assignees_section = assignees_section
        .push(assignee_search_bar)
        .push(assignees_list);

    // Due Date / Limit Type section
    let limit_pills = Row::with_children(vec![
        limit_type_pill(
            s.task_no_due,
            TaskLimitType::None,
            modal.limit_type == TaskLimitType::None,
        ),
        limit_type_pill(
            limit_date_only_label(lang),
            TaskLimitType::Date,
            modal.limit_type == TaskLimitType::Date,
        ),
        limit_type_pill(
            limit_date_time_label(lang),
            TaskLimitType::Time,
            modal.limit_type == TaskLimitType::Time,
        ),
    ])
    .spacing(6)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let mut due_col = column![
        text(s.task_due_date)
            .size(12)
            .font(theme::font_semibold())
            .color(p.text_secondary),
        limit_pills,
    ]
    .spacing(8)
    .width(Length::Fill);

    if modal.limit_type != TaskLimitType::None {
        let now = Local::now();
        let today_str = now.format("%Y-%m-%d").to_string();
        let tomorrow_str = (now + Duration::days(1)).format("%Y-%m-%d").to_string();
        let next_week_str = (now + Duration::days(7)).format("%Y-%m-%d").to_string();

        let date_input = column![
            text("YYYY-MM-DD").size(11).color(p.text_muted),
            text_input("2026-12-31", &modal.limit_date)
                .on_input(UiMessage::TaskEditorLimitDateChanged)
                .padding([6, 10])
                .size(13)
                .style(theme::form_input),
        ]
        .spacing(4)
        .width(Length::FillPortion(2));

        let mut date_time_row = row![date_input].spacing(10).width(Length::Fill);

        if modal.limit_type == TaskLimitType::Time {
            let time_input = column![
                text("HH:MM").size(11).color(p.text_muted),
                text_input("17:30", &modal.limit_time_hm)
                    .on_input(UiMessage::TaskEditorLimitTimeChanged)
                    .padding([6, 10])
                    .size(13)
                    .style(theme::form_input),
            ]
            .spacing(4)
            .width(Length::FillPortion(1));
            date_time_row = date_time_row.push(time_input);
        }

        let mut preset_items: Vec<Element<'a, UiMessage>> = vec![
            quick_chip(
                s.today,
                modal.limit_date == today_str,
                UiMessage::TaskEditorLimitDateChanged(today_str),
            ),
            quick_chip(
                tomorrow_label(lang),
                modal.limit_date == tomorrow_str,
                UiMessage::TaskEditorLimitDateChanged(tomorrow_str),
            ),
            quick_chip(
                "+7d",
                modal.limit_date == next_week_str,
                UiMessage::TaskEditorLimitDateChanged(next_week_str),
            ),
        ];

        if modal.limit_type == TaskLimitType::Time {
            preset_items.push(quick_chip(
                "12:00",
                modal.limit_time_hm == "12:00",
                UiMessage::TaskEditorLimitTimeChanged("12:00".to_string()),
            ));
            preset_items.push(quick_chip(
                "17:30",
                modal.limit_time_hm == "17:30",
                UiMessage::TaskEditorLimitTimeChanged("17:30".to_string()),
            ));
            preset_items.push(quick_chip(
                "18:00",
                modal.limit_time_hm == "18:00",
                UiMessage::TaskEditorLimitTimeChanged("18:00".to_string()),
            ));
        }

        let presets = Row::with_children(preset_items)
            .spacing(6)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(6);

        due_col = due_col.push(date_time_row).push(presets);
    }

    let mut form_col = column![body_section, assignees_section, due_col]
        .spacing(12)
        .width(Length::Fill);

    if let Some(err) = &modal.error {
        form_col = form_col.push(error_banner(err, &p));
    }

    let body = container(
        scrollable(
            container(form_col)
                .width(Length::Fill)
                .padding(Padding {
                    top: 0.0,
                    right: 8.0,
                    bottom: 6.0,
                    left: 0.0,
                }),
        )
        .direction(theme::thin_scrollbar())
        .style(theme::thin_scrollable)
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .padding([14, 18])
    .width(Length::Fill)
    .height(Length::Fill);

    // Footer (always pinned at bottom inside bounded card height)
    let can_submit = !modal.saving
        && !modal.body.text().trim().is_empty()
        && !modal.assignee_ids.is_empty();

    let submit_label = if modal.saving {
        s.loading
    } else if modal.task_id.is_some() {
        match lang {
            Language::Vi => "Lưu thay đổi",
            Language::Ja => "変更を保存",
            Language::En => s.save,
        }
    } else {
        s.create_task
    };

    let mut submit_btn = button(
        row![
            icons::icon(icons::check(), 14.0, p.text_on_accent),
            text(submit_label).size(13).font(theme::font_semibold()),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([7, 16])
    .style(theme::primary_button);

    if can_submit {
        submit_btn = submit_btn.on_press(UiMessage::TaskEditorSubmit);
    }

    let footer_hint = if modal.assignee_ids.is_empty() {
        task_editor_need_assignee_hint(lang)
    } else {
        ""
    };

    let mut footer_row = row![].spacing(8).align_y(Alignment::Center);
    if !footer_hint.is_empty() {
        footer_row = footer_row.push(text(footer_hint).size(11.5).color(p.text_muted));
    }
    footer_row = footer_row
        .push(space::horizontal())
        .push(
            button(text(s.cancel).size(13))
                .padding([7, 14])
                .style(theme::secondary_button)
                .on_press(UiMessage::CloseModal),
        )
        .push(submit_btn);

    let footer = container(footer_row)
        .width(Length::Fill)
        .padding([10, 18]);

    let (card_w, card_h) = clamp_modal_bounds(state, 580.0, 630.0);

    container(
        column![
            header,
            rule::horizontal(1).style(theme::subtle_rule),
            body,
            rule::horizontal(1).style(theme::subtle_rule),
            footer,
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fixed(card_w))
    .height(Length::Fixed(card_h))
    .clip(true)
    .style(theme::modal_card)
    .into()
}

// =============================================================================
// Internal Components & Helpers
// =============================================================================

fn resolve_language(state: &NativeAppState) -> Language {
    let setting = LanguageSetting::from_code(state.config.language.code());
    Language::resolve(setting, state.config.local_language.as_deref())
}

fn task_belongs_to_user(task: &TaskItem, my_id: u64) -> bool {
    my_id == 0 || task.assignee_account_id == my_id || task.assigned_by_account_id == my_id
}

fn collect_tasks<'a>(
    state: &'a NativeAppState,
    modal: &'a TasksGlobalModalState,
) -> Vec<&'a TaskItem> {
    let my_id = state.my_account_id();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for task in &modal.my_tasks {
        if task_belongs_to_user(task, my_id) && seen.insert(task.task_id) {
            out.push(task);
        }
    }
    for tasks in state.tasks_by_room.values() {
        for task in tasks {
            if task_belongs_to_user(task, my_id) && seen.insert(task.task_id) {
                out.push(task);
            }
        }
    }
    out
}

fn collect_bookmarks<'a>(
    state: &'a NativeAppState,
    modal: &'a TasksGlobalModalState,
) -> Vec<&'a BookmarkItem> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for bm in &modal.bookmarks {
        let key = format!("{}-{}", bm.room_id, bm.message_id);
        if seen.insert(key) {
            out.push(bm);
        }
    }
    for bm in &state.bookmarks {
        let key = format!("{}-{}", bm.room_id, bm.message_id);
        if seen.insert(key) {
            out.push(bm);
        }
    }
    out
}

#[derive(Debug, Clone)]
struct AssigneeCandidate {
    account_id: u64,
    name: String,
    chatwork_id: String,
    org: String,
    avatar_url: String,
    role_label: Option<&'static str>,
}

fn collect_assignee_candidates(state: &NativeAppState, room_id: u64) -> Vec<AssigneeCandidate> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for m in state.members_for_room(room_id) {
        if seen.insert(m.account_id) {
            out.push(AssigneeCandidate {
                account_id: m.account_id,
                name: if m.name.is_empty() {
                    state.resolve_account_name(m.account_id)
                } else {
                    m.name.clone()
                },
                chatwork_id: m.chatwork_id.clone(),
                org: join_org_dept(&m.organization_name, &m.department),
                avatar_url: m.avatar_url.clone(),
                role_label: Some(m.role.label()),
            });
        }
    }

    // If full RoomMembers haven't finished fetching, hydrate from room.member_ids / direct_partner_id
    if out.is_empty() {
        if let Some(room) = state.rooms.iter().find(|r| r.room_id == room_id) {
            let mut ids: Vec<u64> = room.member_ids.clone();
            if let Some(pid) = room.direct_partner_id {
                ids.push(pid);
                if let Some(me) = &state.my_profile {
                    ids.push(me.account_id);
                }
            }
            for aid in ids {
                if aid == 0 || !seen.insert(aid) {
                    continue;
                }
                if let Some(me) = state.my_profile.as_ref().filter(|p| p.account_id == aid) {
                    out.push(AssigneeCandidate {
                        account_id: aid,
                        name: me.name.clone(),
                        chatwork_id: me.chatwork_id.clone(),
                        org: join_org_dept(&me.organization_name, &me.department),
                        avatar_url: me.avatar_url.clone(),
                        role_label: None,
                    });
                } else if let Some(c) = state.contacts.iter().find(|c| c.account_id == aid) {
                    out.push(AssigneeCandidate {
                        account_id: aid,
                        name: c.name.clone(),
                        chatwork_id: c.chatwork_id.clone(),
                        org: join_org_dept(&c.organization_name, &c.department),
                        avatar_url: c.avatar_url.clone(),
                        role_label: None,
                    });
                } else {
                    out.push(AssigneeCandidate {
                        account_id: aid,
                        name: state.resolve_account_name(aid),
                        chatwork_id: String::new(),
                        org: String::new(),
                        avatar_url: String::new(),
                        role_label: None,
                    });
                }
            }
        }
    }

    // Final fallback: my_profile + contacts so the assignee picker is never empty
    if out.is_empty() {
        if let Some(me) = &state.my_profile {
            if seen.insert(me.account_id) {
                out.push(AssigneeCandidate {
                    account_id: me.account_id,
                    name: me.name.clone(),
                    chatwork_id: me.chatwork_id.clone(),
                    org: join_org_dept(&me.organization_name, &me.department),
                    avatar_url: me.avatar_url.clone(),
                    role_label: None,
                });
            }
        }
        for c in &state.contacts {
            if seen.insert(c.account_id) {
                out.push(AssigneeCandidate {
                    account_id: c.account_id,
                    name: c.name.clone(),
                    chatwork_id: c.chatwork_id.clone(),
                    org: join_org_dept(&c.organization_name, &c.department),
                    avatar_url: c.avatar_url.clone(),
                    role_label: None,
                });
            }
        }
    }

    out
}

fn filter_assignee_candidates<'a>(
    candidates: &'a [AssigneeCandidate],
    raw_query: &str,
    selected_ids: &HashSet<u64>,
) -> Vec<&'a AssigneeCandidate> {
    let norm_query = normalize_search(raw_query.trim().trim_start_matches('@'));
    let tokens: Vec<&str> = norm_query.split_whitespace().collect();

    let mut scored: Vec<(u8, bool, String, &'a AssigneeCandidate)> = Vec::new();
    for cand in candidates {
        let norm_name = normalize_search(&cand.name);
        if tokens.is_empty() {
            scored.push((
                0,
                !selected_ids.contains(&cand.account_id),
                norm_name,
                cand,
            ));
            continue;
        }

        let norm_cid = normalize_search(&cand.chatwork_id);
        let norm_org = normalize_search(&cand.org);
        let aid_str = cand.account_id.to_string();
        let haystack = format!("{norm_name} {norm_cid} {norm_org} {aid_str}");

        if !tokens.iter().all(|tok| haystack.contains(tok)) {
            continue;
        }

        let rank = if norm_name.starts_with(&norm_query) {
            0
        } else if tokens.iter().all(|tok| norm_name.contains(tok)) {
            1
        } else {
            2
        };

        scored.push((
            rank,
            !selected_ids.contains(&cand.account_id),
            norm_name,
            cand,
        ));
    }

    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    scored.into_iter().map(|(_, _, _, c)| c).collect()
}

fn join_org_dept(org: &str, dept: &str) -> String {
    match (org.trim(), dept.trim()) {
        ("", "") => String::new(),
        (o, "") => o.to_string(),
        ("", d) => d.to_string(),
        (o, d) => format!("{o} · {d}"),
    }
}

fn format_candidate_sub(chatwork_id: &str, org: &str) -> String {
    match (chatwork_id.trim(), org.trim()) {
        ("", "") => String::new(),
        (cid, "") => format!("@{cid}"),
        ("", o) => o.to_string(),
        (cid, o) => format!("@{cid} · {o}"),
    }
}

fn task_card<'a>(
    state: &'a NativeAppState,
    task: &'a TaskItem,
    now_ts: i64,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let is_done = task.status == TaskStatus::Done;
    let is_overdue = !is_done
        && task
            .limit_time
            .map(|ts| ts > 0 && ts < now_ts)
            .unwrap_or(false);

    let room_label = if !task.room_name.is_empty() {
        task.room_name.clone()
    } else {
        state
            .rooms
            .iter()
            .find(|r| r.room_id == task.room_id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| format!("Room #{}", task.room_id))
    };

    let assignee_name = if !task.assignee_name.is_empty() {
        task.assignee_name.clone()
    } else {
        state.resolve_account_name(task.assignee_account_id)
    };

    let assigner_name = if !task.assigned_by_name.is_empty() {
        task.assigned_by_name.clone()
    } else if task.assigned_by_account_id != 0 {
        state.resolve_account_name(task.assigned_by_account_id)
    } else {
        String::new()
    };

    let room_id = task.room_id;
    let task_id = task.task_id;
    let message_id = task.message_id.clone();

    let mut top_meta = row![
        button(
            text(truncate_chars(&room_label, 38))
                .size(11)
                .font(theme::font_semibold())
                .color(p.accent_primary)
                .shaping(text::Shaping::Advanced)
        )
        .padding([2, 6])
        .style(theme::ghost_button)
        .on_press(UiMessage::SelectRoom(room_id)),
        space::horizontal(),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if let Some(due_ts) = task.limit_time.filter(|&ts| ts > 0) {
        let formatted = format_deadline(due_ts, task.limit_type);
        let due_text = if is_overdue {
            format!("{} · {}", s.task_overdue, formatted)
        } else {
            formatted
        };
        let due_color = if is_overdue {
            p.task_overdue
        } else {
            p.text_secondary
        };
        let due_bg = if is_overdue {
            p.danger_soft
        } else {
            p.surface_subtle
        };
        let due_border = if is_overdue {
            p.task_overdue
        } else {
            p.border_subtle
        };
        top_meta = top_meta.push(
            container(text(due_text).size(11).font(theme::font_semibold()).color(due_color))
                .padding([2, 7])
                .style(move |_theme: &iced::Theme| container::Style {
                    background: Some(iced::Background::Color(due_bg)),
                    text_color: Some(due_color),
                    border: Border {
                        color: due_border,
                        width: 1.0,
                        radius: 10.0.into(),
                    },
                    ..Default::default()
                }),
        );
    }

    let body_color = if is_done {
        p.text_muted
    } else {
        p.text_primary
    };

    let assignee_avatar_url = if !task.assignee_avatar_url.is_empty() {
        task.assignee_avatar_url.clone()
    } else {
        state.resolve_account_avatar_url(task.assignee_account_id)
    };

    let mut bottom_meta = row![
        avatar_widget(
            state,
            task.assignee_account_id,
            &assignee_name,
            &assignee_avatar_url,
            20.0,
        ),
        text(truncate_chars(&assignee_name, 22))
            .size(11)
            .color(p.text_secondary)
            .shaping(text::Shaping::Advanced),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if !assigner_name.is_empty() && task.assigned_by_account_id != task.assignee_account_id {
        bottom_meta = bottom_meta.push(
            text(format!(
                "· {}: {}",
                assigned_by_label(lang),
                truncate_chars(&assigner_name, 18)
            ))
            .size(11)
            .color(p.text_muted)
            .shaping(text::Shaping::Advanced),
        );
    }

    bottom_meta = bottom_meta.push(space::horizontal());

    let jump_msg = if !message_id.is_empty() {
        UiMessage::JumpToMessage {
            room_id,
            message_id,
        }
    } else {
        UiMessage::SelectRoom(room_id)
    };

    let my_id = state.my_account_id();
    let can_edit = my_id == 0 || task.assigned_by_account_id == my_id;

    if can_edit {
        bottom_meta = bottom_meta.push(
            tooltip(
                button(icons::icon(icons::edit_pencil(), 12.5, p.text_secondary))
                    .padding([3, 6])
                    .style(theme::ghost_button)
                    .on_press(UiMessage::OpenEditTaskModal { room_id, task_id }),
                container(
                    text(edit_task_label(lang))
                        .size(11)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([4, 8])
                .style(theme::tooltip_box),
                tooltip::Position::Top,
            ),
        );
    }

    bottom_meta = bottom_meta
        .push(
            button(
                row![
                    icons::icon(icons::copy(), 12.0, p.text_secondary),
                    text(s.copy).size(11),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([3, 7])
            .style(theme::ghost_button)
            .on_press(UiMessage::CopyPlainText(task.body.clone())),
        )
        .push(
            button(
                row![
                    icons::icon(icons::external_link(), 12.0, p.accent_primary),
                    text(s.open).size(11).color(p.accent_primary),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([3, 8])
            .style(theme::ghost_button)
            .on_press(jump_msg),
        );

    let main_row = row![
        container(
            checkbox(is_done)
                .on_toggle(move |checked| UiMessage::ToggleTaskDone {
                    room_id,
                    task_id,
                    done: checked,
                })
                .size(17)
                .style(theme::chatwork_checkbox),
        )
        .padding(Padding {
            top: 2.0,
            ..Padding::ZERO
        }),
        column![
            top_meta,
            text(task.body.trim())
                .size(13)
                .color(body_color)
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced),
            bottom_meta,
        ]
        .spacing(6)
        .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Start);

    container(main_row)
        .padding([10, 12])
        .width(Length::Fill)
        .style(theme::card)
        .into()
}

fn bookmark_card<'a>(
    state: &'a NativeAppState,
    bm: &'a BookmarkItem,
    p: &ChatworkPalette,
    s: &'static Strings,
    _lang: Language,
) -> Element<'a, UiMessage> {
    let room_label = if !bm.room_name.is_empty() {
        bm.room_name.clone()
    } else {
        state
            .rooms
            .iter()
            .find(|r| r.room_id == bm.room_id)
            .map(|r| r.name.clone())
            .unwrap_or_else(|| format!("Room #{}", bm.room_id))
    };

    let sender_name = if !bm.sender_name.is_empty() {
        bm.sender_name.clone()
    } else {
        state.resolve_account_name(bm.account_id)
    };

    let ts_label = format_timestamp(bm.send_time);

    let sender_avatar = state.resolve_account_avatar_url(bm.account_id);

    let header_row = row![
        avatar_widget(state, bm.account_id, &sender_name, &sender_avatar, 24.0),
        text(truncate_chars(&sender_name, 24))
            .size(13)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
        container(
            text(truncate_chars(&room_label, 24))
                .size(11)
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced)
        )
        .padding([2, 7])
        .style(theme::muted_badge),
        space::horizontal(),
        text(ts_label).size(11).color(p.text_muted),
        tooltip(
            button(icons::icon(icons::bookmark_filled(), 14.0, p.warning))
                .padding(4)
                .style(theme::ghost_button)
                .on_press(UiMessage::ToggleBookmark {
                    room_id: bm.room_id,
                    message_id: bm.message_id.clone(),
                }),
            container(text(s.unbookmark).size(11))
                .padding([4, 8])
                .style(theme::tooltip_box),
            tooltip::Position::Top,
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let footer_row = row![
        space::horizontal(),
        button(
            row![
                icons::icon(icons::copy(), 12.0, p.text_secondary),
                text(s.copy).size(11),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([3, 7])
        .style(theme::ghost_button)
        .on_press(UiMessage::CopyPlainText(bm.body.clone())),
        button(
            row![
                icons::icon(icons::external_link(), 12.0, p.accent_primary),
                text(s.open).size(11).color(p.accent_primary),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([3, 8])
        .style(theme::ghost_button)
        .on_press(UiMessage::JumpToMessage {
            room_id: bm.room_id,
            message_id: bm.message_id.clone(),
        }),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let parsed_nodes = bbcode::parse_bbcode(bm.body.trim());
    let rendered_body: Element<'a, UiMessage> = if parsed_nodes.is_empty() {
        text(bm.body.trim())
            .size(13)
            .color(p.text_primary)
            .wrapping(text::Wrapping::WordOrGlyph)
            .shaping(text::Shaping::Advanced)
            .into()
    } else {
        message_card::render_bbcode_nodes(state, &parsed_nodes, bm.room_id)
    };

    container(
        column![header_row, rendered_body, footer_row]
            .spacing(8)
            .width(Length::Fill),
    )
    .padding([10, 12])
    .width(Length::Fill)
    .style(theme::card)
    .into()
}

// =============================================================================
// Interactive Monthly Calendar View (My Tasks)
// =============================================================================

/// Build a Monday-first calendar grid of `(date, in_target_month)` cells spanning 4–6 full weeks.
pub fn build_calendar_month_cells(year: i32, month: u32) -> Vec<(NaiveDate, bool)> {
    let clamped_month = month.clamp(1, 12);
    let first_of_month = NaiveDate::from_ymd_opt(year, clamped_month, 1).unwrap_or_else(|| {
        let today = Local::now().date_naive();
        NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap_or(today)
    });

    let (next_y, next_m) = if first_of_month.month() == 12 {
        (first_of_month.year() + 1, 1)
    } else {
        (first_of_month.year(), first_of_month.month() + 1)
    };
    let next_month_first =
        NaiveDate::from_ymd_opt(next_y, next_m, 1).unwrap_or(first_of_month + Duration::days(31));

    let days_in_month = next_month_first
        .signed_duration_since(first_of_month)
        .num_days()
        .max(28);
    let leading = first_of_month.weekday().num_days_from_monday() as i64;
    let total_cells = ((leading + days_in_month + 6) / 7) * 7;
    let start_date = first_of_month - Duration::days(leading);

    (0..total_cells)
        .map(|offset| {
            let d = start_date + Duration::days(offset);
            let in_month = d.year() == first_of_month.year() && d.month() == first_of_month.month();
            (d, in_month)
        })
        .collect()
}

fn render_tasks_calendar_view<'a>(
    state: &'a NativeAppState,
    modal: &'a TasksGlobalModalState,
    filtered_tasks: &[&'a TaskItem],
    default_room_id: Option<u64>,
    p: &ChatworkPalette,
    s: &'static Strings,
    lang: Language,
) -> Element<'a, UiMessage> {
    let now_dt = Local::now();
    let now_ts = now_dt.timestamp();
    let today = now_dt.date_naive();

    let cal_year = if modal.calendar_year > 0 {
        modal.calendar_year
    } else {
        today.year()
    };
    let cal_month = modal.calendar_month.clamp(1, 12);
    let selected_date = modal
        .calendar_selected_day
        .and_then(|(y, m, d)| NaiveDate::from_ymd_opt(y, m, d))
        .unwrap_or(today);

    // Bucket tasks by local due date + undated list
    let mut tasks_by_date: HashMap<NaiveDate, Vec<&'a TaskItem>> = HashMap::new();
    let mut undated_tasks: Vec<&'a TaskItem> = Vec::new();
    let mut dated_total: usize = 0;

    for &task in filtered_tasks {
        if let Some(ts) = task.limit_time.filter(|&v| v > 0) {
            if let Some(dt) = Local.timestamp_opt(ts, 0).single() {
                tasks_by_date.entry(dt.date_naive()).or_default().push(task);
                dated_total += 1;
            } else {
                undated_tasks.push(task);
            }
        } else {
            undated_tasks.push(task);
        }
    }

    // Month navigation header
    let month_title = format_calendar_month_title(cal_year, cal_month, lang);
    let dated_summary = match lang {
        Language::Vi => format!("{dated_total} có hạn · {} chưa có hạn", undated_tasks.len()),
        Language::Ja => format!("期限あり {dated_total} · 期限なし {}", undated_tasks.len()),
        Language::En => format!("{dated_total} dated · {} undated", undated_tasks.len()),
    };

    let nav_bar = container(
        row![
            button(icons::icon(icons::chevron_left(), 14.0, p.text_primary))
                .padding([5, 8])
                .style(theme::secondary_button)
                .on_press(UiMessage::TasksCalendarPrevMonth),
            text(month_title)
                .size(14.5)
                .font(theme::font_bold())
                .color(p.text_primary)
                .shaping(text::Shaping::Advanced),
            button(icons::icon(icons::chevron_right(), 14.0, p.text_primary))
                .padding([5, 8])
                .style(theme::secondary_button)
                .on_press(UiMessage::TasksCalendarNextMonth),
            button(
                text(s.today)
                    .size(11.5)
                    .font(theme::font_semibold())
                    .shaping(text::Shaping::Advanced),
            )
            .padding([5, 10])
            .style(theme::secondary_button)
            .on_press(UiMessage::TasksCalendarToday),
            space::horizontal(),
            container(
                text(dated_summary)
                    .size(11)
                    .color(p.text_secondary)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([3, 8])
            .style(theme::muted_badge),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .padding([8, 10])
    .width(Length::Fill)
    .style(theme::subtle_card);

    // 7-column Monday-first weekday headers
    let weekday_labels: [&str; 7] = match lang {
        Language::Vi => ["T2", "T3", "T4", "T5", "T6", "T7", "CN"],
        Language::Ja => ["月", "火", "水", "木", "金", "土", "日"],
        Language::En => ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
    };
    let mut weekday_row = row![].spacing(4).width(Length::Fill);
    for (idx, lbl) in weekday_labels.into_iter().enumerate() {
        let color = if idx >= 5 {
            p.danger
        } else {
            p.text_secondary
        };
        weekday_row = weekday_row.push(
            container(
                text(lbl)
                    .size(11)
                    .font(theme::font_semibold())
                    .color(color)
                    .shaping(text::Shaping::Advanced),
            )
            .width(Length::FillPortion(1))
            .center_x(Length::FillPortion(1))
            .padding([2, 0]),
        );
    }

    // 5-6 week grid
    let cells = build_calendar_month_cells(cal_year, cal_month);
    let mut grid_col = column![weekday_row].spacing(4).width(Length::Fill);

    for week in cells.chunks(7) {
        let mut week_row = row![].spacing(4).width(Length::Fill);
        for &(date, in_month) in week {
            let is_today = date == today;
            let is_selected = date == selected_date;
            let day_tasks = tasks_by_date
                .get(&date)
                .map(|v| v.as_slice())
                .unwrap_or(&[]);

            let day_num_el: Element<'a, UiMessage> = if is_today {
                let accent = p.accent_primary;
                let on_accent = p.text_on_accent;
                container(
                    text(date.day().to_string())
                        .size(10.5)
                        .font(theme::font_bold())
                        .color(on_accent),
                )
                .padding([1, 5])
                .style(move |_t: &iced::Theme| container::Style {
                    background: Some(Background::Color(accent)),
                    text_color: Some(on_accent),
                    border: Border {
                        color: accent,
                        width: 0.0,
                        radius: 8.0.into(),
                    },
                    shadow: Shadow::default(),
                    snap: true,
                })
                .into()
            } else {
                text(date.day().to_string())
                    .size(11.5)
                    .font(if is_selected {
                        theme::font_bold()
                    } else {
                        theme::font_semibold()
                    })
                    .color(if in_month {
                        p.text_primary
                    } else {
                        p.text_muted
                    })
                    .into()
            };

            let mut cell_top = row![day_num_el].align_y(Alignment::Center);
            if !day_tasks.is_empty() {
                cell_top = cell_top.push(space::horizontal()).push(
                    text(day_tasks.len().to_string())
                        .size(9.5)
                        .font(theme::font_semibold())
                        .color(p.text_muted),
                );
            }

            let mut cell_col = column![cell_top]
                .spacing(2)
                .width(Length::Fill)
                .height(Length::Fill);

            for &t in day_tasks.iter().take(2) {
                let is_done = t.status == TaskStatus::Done;
                let is_overdue = !is_done
                    && t.limit_time
                        .map(|ts| ts > 0 && ts < now_ts)
                        .unwrap_or(false);
                let is_due_today = !is_done && date == today;

                let (pill_bg, pill_fg) = if is_done {
                    (
                        theme::hex_alpha(0x16A34A, if p.is_dark { 0.22 } else { 0.12 }),
                        p.success,
                    )
                } else if is_overdue {
                    (p.danger_soft, p.danger)
                } else if is_due_today {
                    (
                        theme::hex_alpha(0xD97706, if p.is_dark { 0.24 } else { 0.15 }),
                        p.warning,
                    )
                } else {
                    (p.accent_soft, p.accent_primary)
                };

                let plain = bbcode::to_plain_text(&t.body);
                let one_line = plain
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or(t.body.trim());

                cell_col = cell_col.push(
                    container(
                        text(truncate_chars(one_line, 13))
                            .size(9.5)
                            .color(pill_fg)
                            .wrapping(text::Wrapping::None)
                            .shaping(text::Shaping::Advanced),
                    )
                    .padding([1, 4])
                    .width(Length::Fill)
                    .clip(true)
                    .style(move |_t: &iced::Theme| container::Style {
                        background: Some(Background::Color(pill_bg)),
                        text_color: Some(pill_fg),
                        border: Border {
                            color: iced::Color::TRANSPARENT,
                            width: 0.0,
                            radius: 3.0.into(),
                        },
                        shadow: Shadow::default(),
                        snap: true,
                    }),
                );
            }

            if day_tasks.len() > 2 {
                cell_col = cell_col.push(
                    text(format!("+{}", day_tasks.len() - 2))
                        .size(9.5)
                        .font(theme::font_semibold())
                        .color(p.text_muted),
                );
            }

            week_row = week_row.push(
                button(cell_col)
                    .width(Length::FillPortion(1))
                    .height(Length::Fixed(72.0))
                    .padding([4, 5])
                    .style(theme::calendar_day_button(is_today, is_selected, in_month))
                    .on_press(UiMessage::TasksCalendarSelectDay(
                        date.year(),
                        date.month(),
                        date.day(),
                    )),
            );
        }
        grid_col = grid_col.push(week_row);
    }

    // Selected Day Detail Panel
    let selected_tasks = tasks_by_date
        .get(&selected_date)
        .map(|v| v.as_slice())
        .unwrap_or(&[]);
    let selected_date_dmy = selected_date.format("%d/%m/%Y").to_string();
    let selected_date_ymd = format!(
        "{:04}-{:02}-{:02}",
        selected_date.year(),
        selected_date.month(),
        selected_date.day()
    );
    let selected_day_header_title = match lang {
        Language::Vi => format!("Công việc ngày {selected_date_dmy}"),
        Language::Ja => format!("{selected_date_dmy} のタスク"),
        Language::En => format!("Tasks on {selected_date_dmy}"),
    };

    let mut day_header = row![
        icons::icon(icons::calendar(), 15.0, p.accent_primary),
        text(selected_day_header_title)
            .size(13)
            .font(theme::font_semibold())
            .color(p.text_primary)
            .shaping(text::Shaping::Advanced),
        container(
            text(selected_tasks.len().to_string())
                .size(10.5)
                .font(theme::font_semibold())
                .color(p.text_secondary),
        )
        .padding([1, 7])
        .style(theme::muted_badge),
        space::horizontal(),
    ]
    .spacing(7)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if let Some(rid) = default_room_id {
        let create_on_day_label = match lang {
            Language::Vi => "+ Tạo task ngày này",
            Language::Ja => "+ この日にタスク作成",
            Language::En => "+ Create task for this day",
        };
        day_header = day_header.push(
            button(
                text(create_on_day_label)
                    .size(11.5)
                    .font(theme::font_semibold())
                    .shaping(text::Shaping::Advanced),
            )
            .padding([4, 10])
            .style(theme::primary_button)
            .on_press(UiMessage::OpenCreateTaskForDate {
                room_id: rid,
                date_ymd: selected_date_ymd,
            }),
        );
    }

    let mut day_detail_col = column![day_header].spacing(8).width(Length::Fill);
    if selected_tasks.is_empty() {
        let empty_day_msg = match lang {
            Language::Vi => "Không có công việc nào đến hạn trong ngày này.",
            Language::Ja => "この日に期限のあるタスクはありません。",
            Language::En => "No tasks due on this date.",
        };
        day_detail_col = day_detail_col.push(
            container(
                text(empty_day_msg)
                    .size(12)
                    .color(p.text_muted)
                    .shaping(text::Shaping::Advanced),
            )
            .padding([10, 8])
            .width(Length::Fill),
        );
    } else {
        for &task in selected_tasks {
            day_detail_col = day_detail_col.push(task_card(state, task, now_ts, p, s, lang));
        }
    }

    let day_detail_card = container(day_detail_col)
        .padding([10, 12])
        .width(Length::Fill)
        .style(theme::subtle_card);

    let mut calendar_col = column![nav_bar, grid_col, day_detail_card]
        .spacing(10)
        .width(Length::Fill);

    // Collapsible undated tasks section
    let undated_count = undated_tasks.len();
    let undated_label = match lang {
        Language::Vi => format!("Task chưa đặt hạn chót ({undated_count})"),
        Language::Ja => format!("期限なしのタスク ({undated_count})"),
        Language::En => format!("Tasks without due date ({undated_count})"),
    };
    let chevron = if modal.show_undated_in_calendar {
        icons::chevron_down()
    } else {
        icons::chevron_right()
    };

    let undated_toggle = button(
        row![
            icons::icon(chevron, 13.0, p.text_secondary),
            text(undated_label)
                .size(12)
                .font(theme::font_semibold())
                .color(p.text_secondary)
                .shaping(text::Shaping::Advanced),
            space::horizontal(),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([7, 10])
    .style(theme::secondary_button)
    .on_press(UiMessage::TasksCalendarToggleUndated);

    calendar_col = calendar_col.push(undated_toggle);

    if modal.show_undated_in_calendar {
        if undated_tasks.is_empty() {
            let none_msg = match lang {
                Language::Vi => "Tất cả task hiện tại đều đã có hạn chót.",
                Language::Ja => "期限なしのタスクはありません。",
                Language::En => "All matching tasks have a due date.",
            };
            calendar_col = calendar_col.push(
                container(
                    text(none_msg)
                        .size(12)
                        .color(p.text_muted)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([8, 12])
                .width(Length::Fill)
                .style(theme::subtle_card),
            );
        } else {
            let mut undated_col = column![].spacing(8).width(Length::Fill);
            for task in undated_tasks {
                undated_col = undated_col.push(task_card(state, task, now_ts, p, s, lang));
            }
            calendar_col = calendar_col.push(undated_col);
        }
    }

    calendar_col.into()
}

fn view_mode_segment<'a>(
    icon_handle: iced::widget::svg::Handle,
    label: &'static str,
    active: bool,
    mode: TasksGlobalViewMode,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    let fg = if active {
        p.text_on_accent
    } else {
        p.text_secondary
    };
    button(
        row![
            icons::icon(icon_handle, 13.0, fg),
            text(label)
                .size(11.5)
                .font(if active {
                    theme::font_semibold()
                } else {
                    theme::active_ui_font()
                })
                .color(fg)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([4, 9])
    .style(theme::filter_pill_button(active))
    .on_press(UiMessage::TasksGlobalViewModeChanged(mode))
    .into()
}

fn format_calendar_month_title(year: i32, month: u32, lang: Language) -> String {
    match lang {
        Language::Vi => format!("Tháng {month:02} / {year}"),
        Language::Ja => format!("{year}年 {month:02}月"),
        Language::En => {
            let m_name = match month {
                1 => "January",
                2 => "February",
                3 => "March",
                4 => "April",
                5 => "May",
                6 => "June",
                7 => "July",
                8 => "August",
                9 => "September",
                10 => "October",
                11 => "November",
                12 => "December",
                _ => "Month",
            };
            format!("{m_name} {year}")
        }
    }
}

fn bookmarks_modal_title(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tin nhắn đã đánh dấu",
        Language::Ja => "ブックマーク",
        Language::En => "Bookmarks",
    }
}

fn edit_task_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Sửa Task",
        Language::Ja => "タスクを編集",
        Language::En => "Edit Task",
    }
}

fn list_view_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Danh sách",
        Language::Ja => "リスト",
        Language::En => "List",
    }
}

fn calendar_view_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Lịch",
        Language::Ja => "カレンダー",
        Language::En => "Calendar",
    }
}

fn tab_pill<'a>(
    label: &'static str,
    count: usize,
    active: bool,
    tab: TasksGlobalTab,
) -> Element<'a, UiMessage> {
    let text_str = if count > 0 {
        format!("{label} ({count})")
    } else {
        label.to_string()
    };
    button(text(text_str).size(12).font(if active {
        theme::font_semibold()
    } else {
        theme::active_ui_font()
    }))
    .padding([6, 12])
    .style(theme::filter_pill_button(active))
    .on_press(UiMessage::TasksGlobalTabChanged(tab))
    .into()
}

fn limit_type_pill<'a>(
    label: &'static str,
    kind: TaskLimitType,
    active: bool,
) -> Element<'a, UiMessage> {
    button(text(label).size(12).font(if active {
        theme::font_semibold()
    } else {
        theme::active_ui_font()
    }))
    .padding([5, 11])
    .style(theme::filter_pill_button(active))
    .on_press(UiMessage::TaskEditorLimitTypeChanged(kind))
    .into()
}

fn quick_chip<'a>(label: &'static str, active: bool, msg: UiMessage) -> Element<'a, UiMessage> {
    button(text(label).size(11))
        .padding([4, 9])
        .style(theme::filter_pill_button(active))
        .on_press(msg)
        .into()
}

fn close_icon_button<'a>(p: &ChatworkPalette, close_label: &'static str) -> Element<'a, UiMessage> {
    tooltip(
        button(icons::icon(icons::close(), 16.0, p.text_secondary))
            .padding(6)
            .style(theme::ghost_button)
            .on_press(UiMessage::CloseModal),
        container(text(close_label).size(11))
            .padding([4, 8])
            .style(theme::tooltip_box),
        tooltip::Position::Bottom,
    )
    .into()
}

fn error_banner<'a>(msg: &'a str, p: &ChatworkPalette) -> Element<'a, UiMessage> {
    container(
        row![
            icons::icon(icons::alert(), 15.0, p.danger),
            text(msg).size(12).color(p.danger),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([8, 12])
    .width(Length::Fill)
    .style(theme::danger_banner)
    .into()
}

fn loading_box<'a>(label: &'static str, p: &ChatworkPalette) -> Element<'a, UiMessage> {
    container(
        row![
            icons::icon(icons::refresh(), 16.0, p.text_muted),
            text(label).size(13).color(p.text_secondary),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .center_x(Length::Fill)
    .padding(36)
    .into()
}

fn empty_box<'a>(
    icon_handle: iced::widget::svg::Handle,
    label: &'static str,
    p: &ChatworkPalette,
) -> Element<'a, UiMessage> {
    container(
        column![
            icons::icon(icon_handle, 28.0, p.text_muted),
            text(label).size(13).color(p.text_muted),
        ]
        .spacing(8)
        .align_x(Alignment::Center),
    )
    .center_x(Length::Fill)
    .padding(40)
    .into()
}

fn avatar_widget<'a>(
    state: &'a NativeAppState,
    id: u64,
    name: &str,
    avatar_url: &str,
    size: f32,
) -> Element<'a, UiMessage> {
    if let Some(handle) = state.avatar_handle(avatar_url) {
        image(handle.clone())
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .content_fit(ContentFit::Cover)
            .filter_method(image::FilterMethod::Linear)
            .into()
    } else {
        let bg = theme::avatar_color(id);
        container(
            text(theme::initials(name))
                .size((size * 0.42).max(9.0))
                .font(theme::font_bold())
                .color(theme::contrast_text_for(bg)),
        )
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .style(theme::avatar_circle(bg))
        .into()
    }
}

fn format_deadline(ts: i64, kind: TaskLimitType) -> String {
    match Local.timestamp_opt(ts, 0).single() {
        Some(dt) => match kind {
            TaskLimitType::Time => dt.format("%Y/%m/%d %H:%M").to_string(),
            _ => dt.format("%Y/%m/%d").to_string(),
        },
        None => String::new(),
    }
}

fn format_timestamp(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    match Local.timestamp_opt(ts, 0).single() {
        Some(dt) => dt.format("%Y/%m/%d %H:%M").to_string(),
        None => String::new(),
    }
}

fn normalize_search(s: &str) -> String {
    mention::normalize_search(s).trim().to_string()
}

fn assignee_search_placeholder(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Tìm thành viên giao việc…",
        Language::Ja => "担当者を検索…",
        Language::En => "Search assignees…",
    }
}

fn selected_assignees_badge(lang: Language, count: usize) -> String {
    match lang {
        Language::Vi => format!("Đã chọn {count} người"),
        Language::Ja => format!("{count}人を選択中"),
        Language::En => format!("{count} selected"),
    }
}

fn assignee_no_match_label(lang: Language, query: &str) -> String {
    match lang {
        Language::Vi => format!("Không tìm thấy thành viên khớp với \"{query}\"."),
        Language::Ja => format!("「{query}」に一致するメンバーが見つかりません。"),
        Language::En => format!("No members match \"{query}\"."),
    }
}

fn clear_search_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Xóa tìm kiếm",
        Language::Ja => "検索をクリア",
        Language::En => "Clear search",
    }
}

fn task_content_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Nội dung Task",
        Language::Ja => "タスク内容",
        Language::En => "Task content",
    }
}

fn assigned_by_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Giao bởi",
        Language::Ja => "依頼者",
        Language::En => "Assigned by",
    }
}

fn limit_date_only_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chỉ ngày",
        Language::Ja => "日付のみ",
        Language::En => "Date only",
    }
}

fn limit_date_time_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Ngày & Giờ",
        Language::Ja => "日時指定",
        Language::En => "Date & Time",
    }
}

fn tomorrow_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Ngày mai",
        Language::Ja => "明日",
        Language::En => "Tomorrow",
    }
}

fn clamp_modal_bounds(state: &NativeAppState, target_w: f32, target_h: f32) -> (f32, f32) {
    let zoom = (state.config.zoom_factor as f32).clamp(0.5, 1.5);
    let avail_w = (state.window_size.width / zoom - 48.0).max(320.0);
    let avail_h = (state.window_size.height / zoom - 48.0).max(260.0);
    (target_w.min(avail_w), target_h.min(avail_h))
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn task_editor_need_assignee_hint(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chọn ít nhất 1 người thực hiện.",
        Language::Ja => "担当者を1人以上選択してください。",
        Language::En => "Select at least 1 assignee.",
    }
}

fn empty_bookmarks_label(lang: Language) -> &'static str {
    match lang {
        Language::Vi => "Chưa có tin nhắn nào được đánh dấu.",
        Language::Ja => "ブックマークされたメッセージはありません。",
        Language::En => "No bookmarked messages yet.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_normalization_folds_vietnamese_accents() {
        assert_eq!(normalize_search("  Đánh dấu Công Việc  "), "danh dau cong viec");
        assert_eq!(normalize_search("Nguyễn Văn Anh"), "nguyen van anh");
    }

    #[test]
    fn filters_assignees_accent_insensitively_with_multi_word_tokens() {
        let candidates = vec![
            AssigneeCandidate {
                account_id: 101,
                name: "Nguyễn Văn Đạt".to_string(),
                chatwork_id: "dat_nv".to_string(),
                org: "THK Hanoi · Dev".to_string(),
                avatar_url: String::new(),
                role_label: Some("Member"),
            },
            AssigneeCandidate {
                account_id: 202,
                name: "Trần Thị Bình".to_string(),
                chatwork_id: "binh_tt".to_string(),
                org: "THK Hanoi · QA".to_string(),
                avatar_url: String::new(),
                role_label: Some("Admin"),
            },
            AssigneeCandidate {
                account_id: 303,
                name: "山田 太郎".to_string(),
                chatwork_id: "yamada_t".to_string(),
                org: "Tokyo HQ".to_string(),
                avatar_url: String::new(),
                role_label: Some("Member"),
            },
        ];

        let selected = HashSet::from([202u64]);

        // Vietnamese accent-insensitive multi-word match
        let res = filter_assignee_candidates(&candidates, "nguyen dat", &selected);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].account_id, 101);

        // Chatwork ID with leading '@'
        let res = filter_assignee_candidates(&candidates, "@binh_tt", &selected);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].account_id, 202);

        // Japanese kanji search
        let res = filter_assignee_candidates(&candidates, "山田", &selected);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].account_id, 303);

        // Numeric account_id search
        let res = filter_assignee_candidates(&candidates, "101", &selected);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].account_id, 101);

        // Empty query puts selected assignees first
        let res = filter_assignee_candidates(&candidates, "", &selected);
        assert_eq!(res.len(), 3);
        assert_eq!(res[0].account_id, 202);

        // Non-matching query returns empty without altering selected set
        let res = filter_assignee_candidates(&candidates, "khong ton tai", &selected);
        assert!(res.is_empty());
        assert!(selected.contains(&202));
    }

    #[test]
    fn collect_tasks_excludes_other_teammates_room_tasks() {
        let mut state = NativeAppState::new(crate::config::AppConfig::default());
        state.my_profile = Some(crate::ui::state::UserProfile {
            account_id: 100,
            name: "Me".into(),
            ..Default::default()
        });

        let teammate_done = TaskItem {
            task_id: 1,
            room_id: 50,
            assigned_by_account_id: 200,
            assignee_account_id: 300,
            body: "Teammate completed task".into(),
            status: TaskStatus::Done,
            ..Default::default()
        };
        let assigned_to_me = TaskItem {
            task_id: 2,
            room_id: 50,
            assigned_by_account_id: 200,
            assignee_account_id: 100,
            body: "My assigned task".into(),
            status: TaskStatus::Open,
            ..Default::default()
        };
        let created_by_me_done = TaskItem {
            task_id: 3,
            room_id: 50,
            assigned_by_account_id: 100,
            assignee_account_id: 300,
            body: "Task I created".into(),
            status: TaskStatus::Done,
            ..Default::default()
        };

        state.tasks_by_room.insert(
            50,
            vec![
                teammate_done.clone(),
                assigned_to_me.clone(),
                created_by_me_done.clone(),
            ],
        );

        let modal = TasksGlobalModalState {
            my_tasks: vec![assigned_to_me],
            ..TasksGlobalModalState::default()
        };

        let collected = collect_tasks(&state, &modal);
        let ids: Vec<u64> = collected.iter().map(|t| t.task_id).collect();
        assert!(ids.contains(&2));
        assert!(ids.contains(&3));
        assert!(!ids.contains(&1), "teammate task must never leak into My Tasks");
    }

    #[test]
    fn calendar_month_grid_is_monday_first_and_aligned_to_full_weeks() {
        // Dec 2026 starts on Tuesday (1 leading day: Mon Nov 30) and has 31 days -> 35 cells (5 weeks)
        let dec = build_calendar_month_cells(2026, 12);
        assert_eq!(dec.len() % 7, 0);
        assert_eq!(dec.len(), 35);
        assert_eq!(dec[0].0.weekday(), chrono::Weekday::Mon);
        assert!(!dec[0].1);
        assert_eq!(dec[1], (NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), true));
        assert_eq!(
            dec.iter().filter(|(_, in_m)| *in_m).count(),
            31
        );

        // Leap year Feb 2024 has 29 in-month days
        let feb_leap = build_calendar_month_cells(2024, 2);
        assert_eq!(feb_leap.len() % 7, 0);
        assert_eq!(feb_leap[0].0.weekday(), chrono::Weekday::Mon);
        assert_eq!(feb_leap.iter().filter(|(_, in_m)| *in_m).count(), 29);
    }
}
